//! HTTP/WebSocket server and application worker.
//!
//! One worker thread owns the application and framebuffer, so applications do
//! not need to be `Sync`. Per-connection threads decode HTTP/WebSocket and
//! forward commands through a channel. Nothing renders on a timer: a patch is
//! produced only when the application answers an event with a refresh request.

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use kon_host::{Host, MemoryBattery, MemoryFrontlight, MemoryPower, Update};
use kon_render::encode_png;
use kon_sdk::{App, Battery, DisplayInfo, Frontlight, Power, Rect, RefreshMode, Size, Theme};

use crate::http::{self, Request};
use crate::protocol::{self, Command};
use crate::ws::{self, Frame};

const INDEX: &str = include_str!("../assets/index.html");

/// Address and access policy for the browser simulator.
#[derive(Debug, Clone)]
pub struct WebConfig {
    /// Interface to bind. Defaults to loopback. A non-loopback bind
    /// requires a non-empty token (enforced by [`start`]); without one the
    /// control interface would be unauthenticated on the network.
    pub bind: String,
    /// TCP port. `0` asks the operating system for a free port.
    pub port: u16,
    /// Optional shared token required as `?token=...` on every route.
    pub token: Option<String>,
}

/// True when `bind` names only the loopback interface.
fn is_loopback_bind(bind: &str) -> bool {
    match bind.parse::<IpAddr>() {
        Ok(ip) => ip.is_loopback(),
        Err(_) => bind.eq_ignore_ascii_case("localhost"),
    }
}

/// Refuses configurations that would expose the control interface
/// unauthenticated: non-loopback bind without a non-empty token.
fn validate_config(config: &WebConfig) -> io::Result<()> {
    let has_token = config.token.as_ref().is_some_and(|t| !t.is_empty());
    if !is_loopback_bind(&config.bind) && !has_token {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "non-loopback bind requires a non-empty token (or bind 127.0.0.1 and use SSH forwarding)",
        ));
    }
    Ok(())
}

impl Default for WebConfig {
    fn default() -> Self {
        Self {
            bind: String::from("127.0.0.1"),
            port: 7800,
            token: None,
        }
    }
}

type Snapshot = Arc<Mutex<Vec<u8>>>;

type Client = (u64, mpsc::SyncSender<Outbound>);

/// Concurrency bound for connection threads; beyond it new connections are
/// refused by dropping the stream.
const MAX_CONNECTIONS: usize = 64;
/// Deadline for a client to send a complete request head (slow-loris guard).
const HEAD_TIMEOUT: Duration = Duration::from_secs(2);
/// Deadline for any single socket write (slow-consumer guard; also bounds
/// how long a writer thread can block a shutdown join).
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

struct ConnGuard(Arc<std::sync::atomic::AtomicUsize>);

impl Drop for ConnGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Clone)]
enum Outbound {
    Text(String),
    Binary(Vec<u8>),
    Pong(Vec<u8>),
    Close,
}

enum Event {
    Connect {
        id: u64,
        out: mpsc::SyncSender<Outbound>,
    },
    Client {
        text: String,
    },
    Disconnect {
        id: u64,
    },
    Shutdown,
}

/// A running simulator server.
pub struct SimServer {
    addr: SocketAddr,
    wake_addr: SocketAddr,
    shutdown: Arc<AtomicBool>,
    accept: Option<JoinHandle<()>>,
    worker: Option<JoinHandle<()>>,
    events: mpsc::SyncSender<Event>,
}

impl SimServer {
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// Asks the accept and application threads to stop.
    pub fn shutdown(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
        let _ = self.events.send(Event::Shutdown);
        // Unblocks `accept` so the listener thread can observe the flag.
        let _ = TcpStream::connect_timeout(&self.wake_addr, Duration::from_millis(250));
    }

    /// Blocks until the server is shut down from another thread.
    pub fn wait(mut self) {
        if let Some(handle) = self.accept.take() {
            let _ = handle.join();
        }
    }

    /// Shuts the server down and waits for its server threads.
    pub fn join(mut self) {
        self.shutdown();
        if let Some(handle) = self.accept.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for SimServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Binds a port, starts the application worker and returns immediately.
pub fn start<A: App + Send + 'static>(app: A, config: WebConfig) -> io::Result<SimServer> {
    validate_config(&config)?;
    let screen = DisplayInfo::KONTIKI2.size;
    let listener = bind(&config)?;
    let addr = listener.local_addr()?;
    let wake_addr = wake_address(addr);
    let shutdown = Arc::new(AtomicBool::new(false));
    let snapshot: Snapshot = Arc::new(Mutex::new(vec![255u8; screen.area()]));

    // Bounded: a stalled consumer must never grow host memory without limit.
    let (events, receiver) = mpsc::sync_channel(1024);
    let worker = {
        let snapshot = snapshot.clone();
        thread::Builder::new()
            .name(String::from("kon-web-host"))
            .spawn(move || run_host(app, receiver, snapshot))?
    };

    let accept = {
        let events = events.clone();
        let config = Arc::new(config);
        let shutdown = shutdown.clone();
        let snapshot = snapshot.clone();
        thread::Builder::new()
            .name(String::from("kon-web-http"))
            .spawn(move || {
                let next_id = AtomicU64::new(1);
                let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
                for incoming in listener.incoming() {
                    if shutdown.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(stream) = incoming else {
                        // Transient accept errors (e.g. FD exhaustion) must
                        // not spin the loop at 100% CPU.
                        thread::sleep(Duration::from_millis(10));
                        continue;
                    };
                    if active.load(Ordering::SeqCst) >= MAX_CONNECTIONS {
                        continue; // drop the stream: refusing the connection
                    }
                    active.fetch_add(1, Ordering::SeqCst);
                    let guard = ConnGuard(Arc::clone(&active));
                    let id = next_id.fetch_add(1, Ordering::Relaxed);
                    let events = events.clone();
                    let config = config.clone();
                    let snapshot = snapshot.clone();
                    thread::spawn(move || {
                        let _guard = guard;
                        if let Err(error) =
                            handle_connection(stream, &config, &events, &snapshot, id)
                        {
                            if !is_disconnect(&error) {
                                eprintln!("kon-sim-web: connection error: {error}");
                            }
                        }
                    });
                }
            })?
    };

    Ok(SimServer {
        addr,
        wake_addr,
        shutdown,
        accept: Some(accept),
        worker: Some(worker),
        events,
    })
}

/// Runs the browser simulator until the process is stopped.
pub fn run<A: App + Send + 'static>(app: A, config: WebConfig) -> io::Result<()> {
    let server = start(app, config)?;
    let addr = server.local_addr();
    if addr.ip().is_unspecified() {
        println!(
            "KontikiOS web simulator: http://127.0.0.1:{}/ (and this host's LAN address)",
            addr.port()
        );
    } else {
        println!("KontikiOS web simulator: http://{addr}/");
    }
    if addr.ip().is_loopback() {
        println!(
            "remote access: ssh -L {port}:127.0.0.1:{port} <user>@<this-host>",
            port = addr.port()
        );
    } else {
        println!("warning: the control interface is reachable from the network");
        println!("use --token and/or SSH forwarding if the network is not trusted");
    }
    println!("press Ctrl-C to stop");
    server.wait();
    Ok(())
}

/// A wildcard bind address cannot be dialed; use loopback to wake `accept`.
fn wake_address(addr: SocketAddr) -> SocketAddr {
    if !addr.ip().is_unspecified() {
        return addr;
    }
    let ip = match addr {
        SocketAddr::V4(_) => IpAddr::V4(Ipv4Addr::LOCALHOST),
        SocketAddr::V6(_) => IpAddr::V6(std::net::Ipv6Addr::LOCALHOST),
    };
    SocketAddr::new(ip, addr.port())
}

fn bind(config: &WebConfig) -> io::Result<TcpListener> {
    let mut last_error = None;
    for addr in (config.bind.as_str(), config.port).to_socket_addrs()? {
        match TcpListener::bind(addr) {
            Ok(listener) => return Ok(listener),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error
        .unwrap_or_else(|| io::Error::new(io::ErrorKind::AddrNotAvailable, "no address to bind")))
}

fn is_disconnect(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::BrokenPipe
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::UnexpectedEof
            | io::ErrorKind::ConnectionAborted
    )
}

fn handle_connection(
    stream: TcpStream,
    config: &WebConfig,
    events: &mpsc::SyncSender<Event>,
    snapshot: &Snapshot,
    id: u64,
) -> io::Result<()> {
    stream.set_nodelay(true)?;
    // Slow-loris guard for the request head; cleared for WebSocket below
    // (idle WS connections must be allowed to stay open indefinitely).
    stream.set_read_timeout(Some(HEAD_TIMEOUT))?;
    stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
    let mut stream = stream;
    let Some(request) = http::read_request(&mut stream)? else {
        return Ok(());
    };
    if request.method != "GET" {
        return http::respond(
            &mut stream,
            "405 Method Not Allowed",
            "text/plain; charset=utf-8",
            b"method not allowed\n",
            &[],
        );
    }

    let (path, query) = http::split_target(&request.target);
    if !token_ok(config, query) {
        return http::respond(
            &mut stream,
            "401 Unauthorized",
            "text/plain; charset=utf-8",
            b"missing or invalid token\n",
            &[],
        );
    }

    match path {
        "/" | "/index.html" => http::respond(
            &mut stream,
            "200 OK",
            "text/html; charset=utf-8",
            INDEX.as_bytes(),
            &[],
        ),
        "/screenshot.png" => screenshot(&mut stream, snapshot),
        "/ws" => {
            stream.set_read_timeout(None)?;
            if !origin_ok(&request, config) {
                return http::respond(
                    &mut stream,
                    "403 Forbidden",
                    "text/plain; charset=utf-8",
                    b"cross-origin websocket denied\n",
                    &[],
                );
            }
            websocket(stream, &request, events, id)
        }
        _ => http::respond(
            &mut stream,
            "404 Not Found",
            "text/plain; charset=utf-8",
            b"not found\n",
            &[],
        ),
    }
}

fn token_ok(config: &WebConfig, query: &str) -> bool {
    match &config.token {
        None => true,
        // An empty configured token must never authenticate (fail closed):
        // `?token=` matching `""` would be a known trivial bypass.
        Some(expected) if expected.is_empty() => false,
        Some(expected) => http::query_token(query).is_some_and(|given| {
            given.len() == expected.len()
                && given
                    .bytes()
                    .zip(expected.bytes())
                    .fold(0u8, |acc, (a, b)| acc | (a ^ b))
                    == 0
        }),
    }
}

/// Rejects cross-site WebSocket upgrades: the `Origin` authority must match the
/// `Host` header the request was sent to. Non-browser clients without an
/// `Origin` header are allowed and are still subject to the token.
///
/// On a loopback bind the `Host` itself must additionally name a loopback
/// authority: otherwise a DNS-rebinding origin becomes "same-origin" to the
/// server by construction (its Host matches its own Origin).
fn origin_ok(request: &Request, config: &WebConfig) -> bool {
    let Some(origin) = request.header("origin") else {
        return true;
    };
    let Some(host) = request.header("host") else {
        return false;
    };
    if is_loopback_bind(&config.bind) && !is_loopback_authority(host) {
        return false;
    }
    let authority = origin
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(origin);
    let authority = authority.split('/').next().unwrap_or(authority);
    authority.eq_ignore_ascii_case(host)
}

/// True when a `Host` header authority names a loopback host (any port).
fn is_loopback_authority(host: &str) -> bool {
    let name = if let Some(rest) = host.strip_prefix('[') {
        // IPv6 literal: [::1]:port
        match rest.split(']').next() {
            Some(inner) => inner,
            None => return false,
        }
    } else {
        host.split(':').next().unwrap_or(host)
    };
    name.eq_ignore_ascii_case("localhost") || name == "127.0.0.1" || name == "::1"
}

fn screenshot(stream: &mut TcpStream, snapshot: &Snapshot) -> io::Result<()> {
    let screen = DisplayInfo::KONTIKI2.size;
    let pixels = snapshot
        .lock()
        .map_err(|_| io::Error::other("snapshot lock poisoned"))?
        .clone();
    if pixels.len() != screen.area() {
        return http::respond(
            stream,
            "503 Service Unavailable",
            "text/plain; charset=utf-8",
            b"panel not ready\n",
            &[],
        );
    }
    let png = encode_png(screen.width, screen.height, &pixels)?;
    http::respond(
        stream,
        "200 OK",
        "image/png",
        &png,
        &[(
            "Content-Disposition",
            "attachment; filename=\"kon-panel.png\"",
        )],
    )
}

fn websocket(
    mut stream: TcpStream,
    request: &Request,
    events: &mpsc::SyncSender<Event>,
    id: u64,
) -> io::Result<()> {
    ws::accept(&mut stream, request)?;

    // Bounded outbound queue: a client that stops reading is dropped by
    // the host worker (try_send fails) instead of growing memory forever.
    let (out, out_rx) = mpsc::sync_channel(8);
    if events
        .send(Event::Connect {
            id,
            out: out.clone(),
        })
        .is_err()
    {
        return Ok(());
    }

    let mut writer_stream = stream.try_clone()?;
    let writer = thread::spawn(move || {
        while let Ok(message) = out_rx.recv() {
            let closing = matches!(message, Outbound::Close);
            let result = match message {
                Outbound::Text(text) => ws::write_text(&mut writer_stream, &text),
                Outbound::Binary(data) => ws::write_binary(&mut writer_stream, &data),
                Outbound::Pong(data) => ws::write_pong(&mut writer_stream, &data),
                Outbound::Close => ws::write_close(&mut writer_stream),
            };
            if result.is_err() || closing {
                break;
            }
        }
    });

    loop {
        match ws::read_frame(&mut stream) {
            Ok(Some(Frame::Text(text))) => {
                if events.send(Event::Client { text }).is_err() {
                    break;
                }
            }
            Ok(Some(Frame::Ping(payload))) => {
                let _ = out.try_send(Outbound::Pong(payload));
            }
            Ok(Some(Frame::Close)) | Ok(None) => break,
            Ok(Some(_)) => {}
            Err(_) => break,
        }
    }

    let _ = events.send(Event::Disconnect { id });
    let _ = out.try_send(Outbound::Close);
    drop(out);
    // Force any writer blocked in write_all to fail fast instead of
    // hanging this join (write timeout also bounds it).
    let _ = stream.shutdown(std::net::Shutdown::Both);
    let _ = writer.join();
    Ok(())
}

fn run_host<A: App>(app: A, events: mpsc::Receiver<Event>, snapshot: Snapshot) {
    let screen = DisplayInfo::KONTIKI2.size;
    let mut host = Host::new(
        app,
        screen,
        Theme::default(),
        MemoryFrontlight::default(),
        MemoryPower::default(),
        MemoryBattery::default(),
    );
    host.start();
    store_snapshot(&snapshot, host.framebuffer().pixels());
    host.present_succeeded();

    let mut clients: Vec<Client> = Vec::new();
    let mut last_mode = Some(RefreshMode::Full);

    while let Ok(event) = events.recv() {
        match event {
            Event::Connect { id, out } => {
                let _ = out.send(Outbound::Text(protocol::hello(screen.width, screen.height)));
                let full = [Rect::from_size(screen)];
                let patch = protocol::encode_patch(host.framebuffer().pixels(), screen, &full);
                let _ = out.send(Outbound::Binary(patch));
                let _ = out.send(Outbound::Text(state_line(&host)));
                let _ = out.send(Outbound::Text(protocol::stats_line(
                    host.stats(),
                    last_mode,
                )));
                clients.push((id, out));
            }
            Event::Client { text } => {
                let Some(command) = protocol::parse_command(&text, screen) else {
                    continue;
                };
                let announce_state = matches!(command, Command::Light(_) | Command::Power);
                let update = apply(&mut host, command);
                if let Some(mode) = update.mode {
                    last_mode = Some(mode);
                    publish(&mut clients, &host, &update, screen, &snapshot);
                    // Patches are queued to per-client writers; a client
                    // that misses one resyncs from the full frame sent on
                    // (re)connect, so the update counts as presented.
                    host.present_succeeded();
                }
                if announce_state || update.mode.is_some() {
                    send_all(&mut clients, Outbound::Text(state_line(&host)));
                }
            }
            Event::Disconnect { id } => clients.retain(|(client, _)| *client != id),
            Event::Shutdown => break,
        }
    }

    for (_, out) in &clients {
        let _ = out.try_send(Outbound::Close);
    }
}

fn apply<A: App, F: Frontlight, P: Power, B: Battery>(
    host: &mut Host<A, F, P, B>,
    command: Command,
) -> Update {
    match command {
        Command::Pointer { point, down } => host.pointer(point, down),
        Command::Power => host.press_power(),
        Command::Back => host.back(),
        Command::Full => host.force_full(),
        Command::Light(level) => host.set_frontlight(level),
    }
}

fn state_line<A: App, F: Frontlight, P: Power, B: Battery>(host: &Host<A, F, P, B>) -> String {
    protocol::state_line(
        host.power().state(),
        host.frontlight().level(),
        host.battery().info(),
    )
}

fn publish<A: App, F: Frontlight, P: Power, B: Battery>(
    clients: &mut Vec<Client>,
    host: &Host<A, F, P, B>,
    update: &Update,
    screen: Size,
    snapshot: &Snapshot,
) {
    let rects: Vec<Rect> = if update.mode == Some(RefreshMode::Full) {
        vec![Rect::from_size(screen)]
    } else {
        update.damage.rects().to_vec()
    };
    if rects.is_empty() {
        return;
    }

    let patch = protocol::encode_patch(host.framebuffer().pixels(), screen, &rects);
    send_all(clients, Outbound::Binary(patch));
    store_snapshot(snapshot, host.framebuffer().pixels());
    send_all(
        clients,
        Outbound::Text(protocol::stats_line(host.stats(), update.mode)),
    );
}

fn send_all(clients: &mut Vec<Client>, message: Outbound) {
    // try_send: a client whose queue is full is not reading — drop it; it
    // resyncs from the full frame on reconnect.
    clients.retain(|(_, out)| out.try_send(message.clone()).is_ok());
}

fn store_snapshot(snapshot: &Snapshot, pixels: &[u8]) {
    if let Ok(mut stored) = snapshot.lock() {
        stored.clear();
        stored.extend_from_slice(pixels);
    }
}
