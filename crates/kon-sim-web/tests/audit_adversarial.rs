//! Adversarial offline tests added by the userspace audit
//! (branch `audit/userspace-final-v2`, candidate `2ad525e`).
//!
//! `#[ignore]` tests encode the *secure* expectation for defects confirmed
//! against the candidate; they FAIL when run explicitly:
//!
//! ```sh
//! cargo test -p kon-sim-web --test audit_adversarial -- --ignored --nocapture
//! ```

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use kon_sdk::{App, AppContext, AppEvent, Framebuffer, RefreshRequest};
use kon_sim_web::{start, WebConfig};

struct NullApp;

impl App for NullApp {
    fn draw(&mut self, _ctx: &AppContext<'_>, fb: &mut Framebuffer) {
        fb.clear(255);
    }
    fn on_event(&mut self, _ctx: &mut AppContext<'_>, _event: AppEvent) -> RefreshRequest {
        RefreshRequest::None
    }
}

fn get(addr: SocketAddr, target: &str) -> String {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    write!(s, "GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
    let mut buf = String::new();
    let _ = s.read_to_string(&mut buf);
    buf
}

/// WEB-03 (LOW): `--token ""` is accepted as a configured token, and
/// `?token=` (empty) then matches it (server.rs:302-307, kon-cli passes the
/// value through unchecked). An accidentally empty token is a known trivial
/// bypass instead of "token required but never satisfiable / rejected".
#[test]
#[ignore = "WEB-03: empty token matches ?token= and opens the interface"]
fn empty_token_must_not_open_the_interface() {
    let server = start(
        NullApp,
        WebConfig {
            bind: "127.0.0.1".into(),
            port: 0,
            token: Some(String::new()),
        },
    )
    .unwrap();
    let addr = server.local_addr();
    let response = get(addr, "/?token=");
    server.join();
    assert!(
        response.starts_with("HTTP/1.1 401"),
        "empty configured token must not authenticate, got: {}",
        &response[..response.len().min(60)]
    );
}

/// WEB-01 (HIGH off-loopback / MEDIUM on loopback): connection handlers have
/// no read deadline anywhere (server.rs:245 sets only `set_nodelay`), so a
/// client that sends a partial request head and then nothing (slow-loris)
/// holds its thread/FD forever. The server must close incomplete heads
/// after a deadline.
#[test]
#[ignore = "WEB-01: partial request head is held forever (no read deadline)"]
fn partial_head_must_be_closed_after_deadline() {
    let server = start(
        NullApp,
        WebConfig {
            bind: "127.0.0.1".into(),
            port: 0,
            token: None,
        },
    )
    .unwrap();
    let addr = server.local_addr();

    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    write!(s, "GET / HTTP/1.1\r\nHost: 127.0.0.1").unwrap(); // no head terminator
    let mut byte = [0u8; 1];
    // Secure expectation: server closes the connection (read returns 0)
    // well within the client timeout. Currently the read times out
    // because the handler thread blocks in read_request forever.
    let closed = matches!(s.read(&mut byte), Ok(0));
    drop(s);
    server.join();
    assert!(closed, "server must close a stalled partial head");
}

/// WEB-02 (MEDIUM; HIGH combined with WEB-01 on a LAN): binding a
/// non-loopback address without a token is allowed — only a console warning
/// is printed (kon-sim-web server.rs:195-198; docs say "use 0.0.0.0 only
/// with a token", server.rs:24). `start()` must refuse
/// unspecified/non-loopback binds when no token is configured.
#[test]
#[ignore = "WEB-02: 0.0.0.0 bind without token is accepted (warning only)"]
fn non_loopback_bind_without_token_must_be_refused() {
    let res = start(
        NullApp,
        WebConfig {
            bind: "0.0.0.0".into(),
            port: 0,
            token: None,
        },
    );
    if let Ok(server) = res {
        server.join();
        panic!("non-loopback bind without token must be refused at start()");
    }
}
