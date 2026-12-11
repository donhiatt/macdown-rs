//! Single-instance handling: a second launch forwards its open requests to
//! the running app over a per-user local socket and exits.
//!
//! Wire format: one JSON-encoded [`OpenRequest`] per line.

use interprocess::local_socket::{GenericNamespaced, ListenerOptions, Stream, prelude::*};
use macdown_core::openreq::OpenRequest;
use std::io::{BufRead, BufReader, Write};
use std::sync::mpsc::Sender;

/// Setting this (to anything) skips instance handling, so a window that is
/// busy can be given its own process.
pub const NEW_INSTANCE_ENV: &str = "MACDOWN_NEW_INSTANCE";

/// Cap on a forwarded line; a request is a path plus two numbers.
const MAX_LINE: u64 = 64 * 1024;

fn socket_name() -> std::io::Result<interprocess::local_socket::Name<'static>> {
    // Per user, so two accounts on one machine don't talk to each other.
    let user = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default();
    let user: String = user.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    format!("macdown-rs-{user}").to_ns_name::<GenericNamespaced>()
}

/// Tries to hand `reqs` to a running instance. `true` means one took them.
pub fn forward(reqs: &[OpenRequest]) -> bool {
    let Ok(name) = socket_name() else { return false };
    let Ok(mut stream) = Stream::connect(name) else { return false };
    for r in reqs {
        let Ok(line) = serde_json::to_string(r) else { continue };
        if writeln!(stream, "{line}").is_err() {
            return false;
        }
    }
    stream.flush().is_ok()
}

/// Starts listening for forwarded requests. `on_request` runs on the
/// listener thread for each one (use it to wake the UI). Returns false if
/// the socket couldn't be created; the app still works, just not as a
/// single instance.
pub fn listen(tx: Sender<OpenRequest>, on_request: impl Fn() + Send + 'static) -> bool {
    let Ok(name) = socket_name() else { return false };
    // `try_overwrite` clears a stale socket file left by a crashed run.
    let Ok(listener) = ListenerOptions::new().name(name).try_overwrite(true).create_sync() else {
        return false;
    };
    std::thread::spawn(move || {
        for conn in listener.incoming().flatten() {
            let tx = tx.clone();
            let wake = &on_request;
            let reader = BufReader::new(std::io::Read::take(conn, MAX_LINE * 16));
            for line in reader.split(b'\n').map_while(Result::ok) {
                if line.len() as u64 > MAX_LINE {
                    break;
                }
                if let Ok(req) = serde_json::from_slice::<OpenRequest>(&line) {
                    if tx.send(req).is_err() {
                        return;
                    }
                    wake();
                }
            }
        }
    });
    true
}
