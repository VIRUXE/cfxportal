//! A tiny hand-rolled HTTP/1.1 server for integration tests, so the
//! api/download logic gets exercised against a *real* socket and *real*
//! reqwest client instead of anything mocked at the library level.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;

pub type Responder = Arc<dyn Fn(&str) -> (u16, Vec<(String, String)>, Vec<u8>) + Send + Sync>;

pub struct MockServer {
    pub base_url: String,
}

pub fn start_mock_server(responder: Responder) -> MockServer {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
    let port = listener.local_addr().unwrap().port();

    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let responder = responder.clone();
            handle_conn(&mut stream, &responder);
        }
    });

    MockServer {
        base_url: format!("http://127.0.0.1:{port}"),
    }
}

fn handle_conn(stream: &mut TcpStream, responder: &Responder) {
    let mut buf = [0u8; 8192];
    let mut req = Vec::new();
    loop {
        let n = match stream.read(&mut buf) {
            Ok(n) => n,
            Err(_) => return,
        };
        if n == 0 {
            break;
        }
        req.extend_from_slice(&buf[..n]);
        if req.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    let req_str = String::from_utf8_lossy(&req);
    let first_line = req_str.lines().next().unwrap_or("");
    let path = first_line.split_whitespace().nth(1).unwrap_or("/");

    let (status, headers, body) = responder(path);
    let status_text = match status {
        200 => "OK",
        204 => "No Content",
        403 => "Forbidden",
        405 => "Method Not Allowed",
        _ => "OK",
    };

    let mut resp = format!("HTTP/1.1 {status} {status_text}\r\n");
    for (k, v) in &headers {
        resp.push_str(&format!("{k}: {v}\r\n"));
    }
    resp.push_str(&format!("Content-Length: {}\r\n", body.len()));
    resp.push_str("Connection: close\r\n\r\n");

    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.write_all(&body);
    let _ = stream.flush();
}
