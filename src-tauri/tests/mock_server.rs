//! 极简 mock HTTP 服务（集成测试用）：记录每个请求，并按 handler 决定响应。
//! 只够验证客户端对约定接口的调用（方法/路径/鉴权头/JSON 体）。
//!
//! 注意：本文件自身也会被 cargo 编译为一个测试目标（0 个测试），属正常现象。

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone)]
#[allow(dead_code)] // body 随请求一并记录，供调试时取用
pub struct RecordedRequest {
    pub method: String,
    pub path: String,
    pub auth: String,
    pub body: String,
}

pub struct MockServer {
    addr: std::net::SocketAddr,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    shutdown: Arc<AtomicUsize>,
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

impl MockServer {
    pub fn start<F>(handler: F) -> Self
    where
        F: Fn(&str, &str, &str) -> (u16, String) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let requests_clone = Arc::clone(&requests);
        let handler = Arc::new(handler);
        let shutdown = Arc::new(AtomicUsize::new(0));
        let shutdown_clone = Arc::clone(&shutdown);
        listener.set_nonblocking(true).unwrap();
        std::thread::spawn(move || loop {
            if shutdown_clone.load(Ordering::SeqCst) == 1 {
                break;
            }
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let mut header_end = None;
                    while header_end.is_none() {
                        match stream.read(&mut chunk) {
                            Ok(0) => break,
                            Ok(n) => {
                                buf.extend_from_slice(&chunk[..n]);
                                if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
                                    header_end = Some(pos + 4);
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    let header_end = match header_end {
                        Some(p) => p,
                        None => continue,
                    };
                    let header = String::from_utf8_lossy(&buf[..header_end]).to_string();
                    let content_len = header
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .and_then(|v| v.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    while buf.len() < header_end + content_len {
                        match stream.read(&mut chunk) {
                            Ok(0) => break,
                            Ok(n) => buf.extend_from_slice(&chunk[..n]),
                            Err(_) => break,
                        }
                    }
                    let body = String::from_utf8_lossy(&buf[header_end..]).to_string();
                    let mut lines = header.lines();
                    let request_line = lines.next().unwrap_or("");
                    let mut parts = request_line.split_whitespace();
                    let method = parts.next().unwrap_or("").to_string();
                    let path = parts.next().unwrap_or("").to_string();
                    let auth = header
                        .lines()
                        .find_map(|l| {
                            if l.to_ascii_lowercase().starts_with("authorization:") {
                                Some(l["authorization:".len()..].trim().to_string())
                            } else {
                                None
                            }
                        })
                        .unwrap_or_default();
                    requests_clone.lock().unwrap().push(RecordedRequest {
                        method: method.clone(),
                        path: path.clone(),
                        auth,
                        body: body.clone(),
                    });
                    let (code, resp_body) = handler(&method, &path, &body);
                    let reason = match code {
                        200 => "OK",
                        201 => "Created",
                        204 => "No Content",
                        400 => "Bad Request",
                        401 => "Unauthorized",
                        403 => "Forbidden",
                        429 => "Too Many Requests",
                        _ => "Error",
                    };
                    let response = format!(
                        "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp_body.len(),
                        resp_body
                    );
                    let _ = stream.write_all(response.as_bytes());
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        });
        Self {
            addr,
            requests,
            shutdown,
        }
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn requests(&self) -> Vec<RecordedRequest> {
        self.requests.lock().unwrap().clone()
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.shutdown.store(1, Ordering::SeqCst);
    }
}
