//! A tiny hand-rolled HTTP/1.1 server for integration tests, so the
//! api/download logic gets exercised against a *real* socket and *real*
//! reqwest client instead of anything mocked at the library level.
#![allow(dead_code)] // shared across test binaries with different usage

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;

pub type Responder = Arc<dyn Fn(&str) -> (u16, Vec<(String, String)>, Vec<u8>) + Send + Sync>;

/// A parsed incoming request, for tests that need to assert on more than
/// the path (e.g. the method and JSON body of mutating endpoints).
pub struct CapturedRequest {
    pub method: String,
    pub path: String,
    pub body: String,
}

pub type FullResponder =
    Arc<dyn Fn(&CapturedRequest) -> (u16, Vec<(String, String)>, Vec<u8>) + Send + Sync>;

pub struct MockServer {
    pub base_url: String,
}

pub fn start_mock_server(responder: Responder) -> MockServer {
    start_mock_server_full(Arc::new(move |req: &CapturedRequest| responder(&req.path)))
}

pub fn start_mock_server_full(responder: FullResponder) -> MockServer {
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

fn handle_conn(stream: &mut TcpStream, responder: &FullResponder) {
    let mut buf = [0u8; 8192];
    let mut req = Vec::new();
    let header_end = loop {
        let n = match stream.read(&mut buf) {
            Ok(0) | Err(_) => match req.windows(4).position(|w| w == b"\r\n\r\n") {
                Some(p) => break p + 4,
                None => return,
            },
            Ok(n) => n,
        };
        req.extend_from_slice(&buf[..n]);
        if let Some(p) = req.windows(4).position(|w| w == b"\r\n\r\n") {
            break p + 4;
        }
    };

    let head = String::from_utf8_lossy(&req[..header_end]).to_string();
    let first_line = head.lines().next().unwrap_or("");
    let method = first_line.split_whitespace().next().unwrap_or("GET").to_string();
    let path = first_line.split_whitespace().nth(1).unwrap_or("/").to_string();
    let content_length: usize = head
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("content-length:"))
        .and_then(|l| l.split(':').nth(1))
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0);

    while req.len() < header_end + content_length {
        let n = match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        req.extend_from_slice(&buf[..n]);
    }
    let body = String::from_utf8_lossy(&req[header_end..]).to_string();

    let captured = CapturedRequest { method, path, body };
    let (status, headers, resp_body) = responder(&captured);
    let status_text = match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "OK",
    };

    let mut resp = format!("HTTP/1.1 {status} {status_text}\r\n");
    for (k, v) in &headers {
        resp.push_str(&format!("{k}: {v}\r\n"));
    }
    resp.push_str(&format!("Content-Length: {}\r\n", resp_body.len()));
    resp.push_str("Connection: close\r\n\r\n");

    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.write_all(&resp_body);
    let _ = stream.flush();
}
