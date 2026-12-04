// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the integration tests share.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::time::Duration;

/// Sends one request to the server on 127.0.0.1:`port` (`head`: its request line and headers, ending in the blank line; then
/// `body`) and reads the answer until the server closes, waiting at most `wait` for each read. Send every request through this,
/// unless a test means to leave one half sent.
///
/// It closes its sending side once the request is sent, so a closed connection's TIME_WAIT stays here, not on the server. On
/// Windows a later connect can be handed a local port the server still holds in TIME_WAIT, and it times out after 21 s.
pub fn exchange(port: u16, head: &str, body: &[u8], wait: Duration) -> Vec<u8> {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(wait)).unwrap();
    s.write_all(head.as_bytes()).unwrap();
    s.write_all(body).unwrap();
    s.shutdown(Shutdown::Write).unwrap();
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out);
    out
}
