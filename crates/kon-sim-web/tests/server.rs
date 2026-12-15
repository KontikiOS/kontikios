//! End-to-end tests for the HTTP and WebSocket simulator backend.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use kon_sdk::{
    App, AppContext, AppEvent, DisplayInfo, Framebuffer, Point, Rect, RefreshRequest, TextStyle,
    TouchEvent, TouchPhase,
};
use kon_sim_web::{start, WebConfig};

const BUTTON: Rect = Rect::new(100, 100, 200, 100);
const BACKGROUND: u8 = 210;
const BUTTON_OFF: u8 = 120;
const BUTTON_ON: u8 = 30;

struct TestApp {
    lit: bool,
    first: bool,
}

impl TestApp {
    fn new() -> Self {
        Self {
            lit: false,
            first: true,
        }
    }
}

impl App for TestApp {
    fn draw(&mut self, _ctx: &AppContext<'_>, fb: &mut Framebuffer) {
        if self.first {
            fb.clear(BACKGROUND);
            self.first = false;
        }
        fb.fill_rect(BUTTON, if self.lit { BUTTON_ON } else { BUTTON_OFF });
        fb.draw_text(
            100,
            240,
            if self.lit { "on" } else { "off" },
            TextStyle::sans(32),
            0,
        );
    }

    fn on_event(&mut self, _ctx: &mut AppContext<'_>, event: AppEvent) -> RefreshRequest {
        if let AppEvent::Touch(TouchEvent {
            phase: TouchPhase::Down,
            x,
            y,
            ..
        }) = event
        {
            if BUTTON.contains(Point::new(x, y)) {
                self.lit = !self.lit;
                return RefreshRequest::Partial;
            }
        }
        RefreshRequest::None
    }
}

struct WsClient {
    stream: TcpStream,
}

impl WsClient {
    fn connect(addr: SocketAddr, path: &str, origin: Option<&str>) -> io::Result<Self> {
        let mut stream = TcpStream::connect(addr)?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let origin = origin
            .map(|value| format!("Origin: {value}\r\n"))
            .unwrap_or_default();
        let request = format!(
            "GET {path} HTTP/1.1\r\n\
             Host: {addr}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             Sec-WebSocket-Version: 13\r\n\
             {origin}\r\n"
        );
        stream.write_all(request.as_bytes())?;
        let status = read_head(&mut stream)?;
        assert!(
            status.starts_with("HTTP/1.1 101"),
            "handshake failed: {status:?}"
        );
        Ok(Self { stream })
    }

    fn send_text(&mut self, text: &str) -> io::Result<()> {
        let payload = text.as_bytes();
        assert!(payload.len() < 126);
        let mask = [0x11u8, 0x22, 0x33, 0x44];
        let mut frame = vec![0x81, 0x80 | payload.len() as u8];
        frame.extend_from_slice(&mask);
        frame.extend(
            payload
                .iter()
                .enumerate()
                .map(|(index, byte)| byte ^ mask[index % 4]),
        );
        self.stream.write_all(&frame)
    }

    fn recv(&mut self) -> io::Result<Frame> {
        let mut head = [0u8; 2];
        self.stream.read_exact(&mut head)?;
        let opcode = head[0] & 0x0f;
        let mut length = (head[1] & 0x7f) as usize;
        if length == 126 {
            let mut bytes = [0u8; 2];
            self.stream.read_exact(&mut bytes)?;
            length = u16::from_be_bytes(bytes) as usize;
        } else if length == 127 {
            let mut bytes = [0u8; 8];
            self.stream.read_exact(&mut bytes)?;
            length = u64::from_be_bytes(bytes) as usize;
        }
        let mut payload = vec![0u8; length];
        self.stream.read_exact(&mut payload)?;
        Ok(match opcode {
            0x1 => Frame::Text(String::from_utf8(payload).unwrap()),
            0x2 => Frame::Binary(payload),
            0x8 => Frame::Close,
            _ => Frame::Other,
        })
    }

    fn recv_text(&mut self) -> String {
        match self.recv().unwrap() {
            Frame::Text(text) => text,
            other => panic!("expected text, got {other:?}"),
        }
    }

    fn recv_binary(&mut self) -> Vec<u8> {
        match self.recv().unwrap() {
            Frame::Binary(data) => data,
            other => panic!("expected binary, got {other:?}"),
        }
    }

    fn recv_until(&mut self, prefix: &str) -> String {
        loop {
            let text = self.recv_text();
            if text.starts_with(prefix) {
                return text;
            }
        }
    }
}

#[derive(Debug)]
enum Frame {
    Text(String),
    Binary(Vec<u8>),
    Close,
    Other,
}

fn read_head(stream: &mut TcpStream) -> io::Result<String> {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte)?;
        head.push(byte[0]);
        if head.len() > 8192 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "head too long"));
        }
    }
    Ok(String::from_utf8_lossy(&head).into_owned())
}

fn http_get(addr: SocketAddr, path: &str) -> io::Result<(String, Vec<u8>)> {
    let mut stream = TcpStream::connect(addr)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let request = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes())?;
    let mut response = Vec::new();
    stream.read_to_end(&mut response)?;
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("response head");
    let head = String::from_utf8_lossy(&response[..split]).into_owned();
    let body = response[split + 4..].to_vec();
    Ok((head, body))
}

fn decode_patch(patch: &[u8]) -> (Vec<Rect>, Vec<u8>) {
    use std::io::Cursor;
    let mut cursor = Cursor::new(patch);
    let mut byte = [0u8; 1];
    cursor.read_exact(&mut byte).unwrap();
    assert_eq!(byte[0], 1, "patch kind");
    let mut count = [0u8; 4];
    cursor.read_exact(&mut count).unwrap();
    let count = u32::from_be_bytes(count) as usize;
    let mut rects = Vec::with_capacity(count);
    for _ in 0..count {
        let mut buffer = [0u8; 4];
        cursor.read_exact(&mut buffer).unwrap();
        let x = i32::from_be_bytes(buffer);
        cursor.read_exact(&mut buffer).unwrap();
        let y = i32::from_be_bytes(buffer);
        cursor.read_exact(&mut buffer).unwrap();
        let width = u32::from_be_bytes(buffer);
        cursor.read_exact(&mut buffer).unwrap();
        let height = u32::from_be_bytes(buffer);
        rects.push(Rect::new(x, y, width as i32, height as i32));
    }
    let start = cursor.position() as usize;
    (rects, patch[start..].to_vec())
}

#[test]
fn serves_the_interface_screenshot_and_404() {
    let server = start(
        TestApp::new(),
        WebConfig {
            port: 0,
            ..Default::default()
        },
    )
    .unwrap();
    let addr = server.local_addr();

    let (head, body) = http_get(addr, "/").unwrap();
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(head.contains("Content-Security-Policy"));
    let html = String::from_utf8(body).unwrap();
    assert!(html.contains("KontikiOS"));
    assert!(html.contains("id=\"panel\""));
    assert!(html.contains("id=\"stBattery\""));

    let (head, png) = http_get(addr, "/screenshot.png").unwrap();
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(head.contains("Content-Type: image/png"));
    assert!(head.contains("Content-Disposition: attachment"));
    assert_eq!(&png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    assert_eq!(
        u32::from_be_bytes(png[16..20].try_into().unwrap()),
        DisplayInfo::KONTIKI2.size.width
    );
    assert_eq!(
        u32::from_be_bytes(png[20..24].try_into().unwrap()),
        DisplayInfo::KONTIKI2.size.height
    );

    let (head, _) = http_get(addr, "/nope").unwrap();
    assert!(head.starts_with("HTTP/1.1 404"), "{head}");
    server.join();
}

#[test]
fn websocket_sends_one_full_frame_then_only_damage() {
    let server = start(
        TestApp::new(),
        WebConfig {
            port: 0,
            ..Default::default()
        },
    )
    .unwrap();
    let addr = server.local_addr();
    let mut ws = WsClient::connect(addr, "/ws", Some(&format!("http://{addr}"))).unwrap();

    assert_eq!(ws.recv_text(), "hello 1872 1404");
    let (rects, pixels) = decode_patch(&ws.recv_binary());
    assert_eq!(rects, vec![Rect::from_size(DisplayInfo::KONTIKI2.size)]);
    assert_eq!(pixels.len(), DisplayInfo::KONTIKI2.size.area());
    assert_eq!(pixels[0], BACKGROUND);
    let button_offset = 100 * 1872 + 100;
    assert_eq!(pixels[button_offset], BUTTON_OFF);
    assert!(ws.recv_text().starts_with("state "));
    assert!(ws.recv_text().starts_with("stats 1 1 0 1 "));

    ws.send_text("pointer 150 150 1").unwrap();
    let (rects, pixels) = decode_patch(&ws.recv_binary());
    assert!(!rects.is_empty() && rects.len() <= 8);
    let bounds = rects
        .iter()
        .fold(Rect::default(), |bounds, rect| bounds.union(*rect));
    assert!(bounds.x >= 90 && bounds.right() <= 320, "{bounds:?}");
    assert_eq!(pixels[0], BUTTON_ON);
    let stats = ws.recv_until("stats ");
    assert!(stats.contains(" partial"), "{stats}");
    assert!(ws.recv_text().starts_with("state "));

    ws.send_text("light 10 20").unwrap();
    assert_eq!(ws.recv_text(), "state active 10 20 78 discharging");

    ws.send_text("full").unwrap();
    let (rects, _) = decode_patch(&ws.recv_binary());
    assert_eq!(rects, vec![Rect::from_size(DisplayInfo::KONTIKI2.size)]);
    let stats = ws.recv_until("stats ");
    assert!(stats.contains(" full"), "{stats}");
    assert!(ws.recv_text().starts_with("state "));

    server.join();
}

#[test]
fn idle_connection_receives_no_traffic() {
    let server = start(
        TestApp::new(),
        WebConfig {
            port: 0,
            ..Default::default()
        },
    )
    .unwrap();
    let addr = server.local_addr();
    let mut ws = WsClient::connect(addr, "/ws", Some(&format!("http://{addr}"))).unwrap();

    assert!(ws.recv_text().starts_with("hello "));
    assert!(matches!(ws.recv(), Ok(Frame::Binary(_))));
    assert!(ws.recv_text().starts_with("state "));
    assert!(ws.recv_text().starts_with("stats "));

    ws.stream
        .set_read_timeout(Some(Duration::from_millis(300)))
        .unwrap();
    match ws.recv() {
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ) => {}
        other => panic!("idle connection received {other:?}"),
    }

    server.join();
}

#[test]
fn wildcard_bind_can_shut_down() {
    // Wildcard bind now requires a token (WEB-02); shutdown semantics are
    // what this test actually exercises.
    let config = WebConfig {
        bind: String::from("0.0.0.0"),
        port: 0,
        token: Some(String::from("shutdown-test")),
    };
    let server = start(TestApp::new(), config).unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        server.join();
        let _ = sender.send(());
    });
    receiver
        .recv_timeout(Duration::from_secs(3))
        .expect("server shutdown hung on a wildcard bind");
}

#[test]
fn cross_origin_websocket_is_rejected() {
    let server = start(
        TestApp::new(),
        WebConfig {
            port: 0,
            ..Default::default()
        },
    )
    .unwrap();
    let addr = server.local_addr();
    let mut stream = TcpStream::connect(addr).unwrap();
    let request = format!(
        "GET /ws HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\
         Origin: http://evil.example\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).unwrap();
    let head = read_head(&mut stream).unwrap();
    assert!(head.starts_with("HTTP/1.1 403"), "{head}");

    server.join();
}

#[test]
fn token_is_required_on_every_route_when_configured() {
    let config = WebConfig {
        port: 0,
        token: Some(String::from("s3cret")),
        ..Default::default()
    };
    let server = start(TestApp::new(), config).unwrap();
    let addr = server.local_addr();

    let (head, _) = http_get(addr, "/").unwrap();
    assert!(head.starts_with("HTTP/1.1 401"), "{head}");
    let (head, _) = http_get(addr, "/screenshot.png").unwrap();
    assert!(head.starts_with("HTTP/1.1 401"), "{head}");

    let (head, _) = http_get(addr, "/?token=s3cret").unwrap();
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");

    let mut stream = TcpStream::connect(addr).unwrap();
    let request = format!(
        "GET /ws HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).unwrap();
    let head = read_head(&mut stream).unwrap();
    assert!(head.starts_with("HTTP/1.1 401"), "{head}");

    let mut ws = WsClient::connect(addr, "/ws?token=s3cret", None).unwrap();
    assert!(ws.recv_text().starts_with("hello "));

    server.join();
}
