//! Browser simulator backend for KontikiOS native applications.
//!
//! The crate serves a single HTML page over HTTP and streams framebuffer
//! damage over WebSocket. It reuses the same [`kon_host::Host`] and SDK contract
//! as the desktop simulator, so an application binary runs unchanged on either
//! backend. No application or renderer logic exists in JavaScript: the browser
//! only blits `Gray8` regions and forwards pointer input.

#![forbid(unsafe_code)]

mod http;
mod protocol;
mod server;
mod ws;

pub use server::{run, start, SimServer, WebConfig};
