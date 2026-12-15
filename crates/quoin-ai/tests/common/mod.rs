#![allow(dead_code)]
//! Local mock HTTP server: scripted replies, records every request. No real API, no real key.
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Debug, Clone)]
pub struct Recorded {
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}
impl Recorded {
    pub fn header(&self, n: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)).map(|(_, v)| v.as_str())
    }
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body).expect("json body")
    }
}

#[derive(Clone)]
pub enum Reply {
    /// status, extra headers, body
    Json(u16, Vec<(&'static str, String)>, String),
    /// SSE chunks (text, delay before it); after the last one the connection closes unless `hang`.
    Sse { chunks: Vec<(String, Duration)>, hang: bool },
    /// Accept, then say nothing.
    Silence,
}

pub struct Mock {
    pub url: String,
    pub requests: Arc<Mutex<Vec<Recorded>>>,
}
impl Mock {
    pub fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
    pub fn last(&self) -> Recorded {
        self.requests.lock().unwrap().last().cloned().expect("a request")
    }
}

/// Replies are served in order; the last one repeats.
pub async fn start(replies: Vec<Reply>) -> Mock {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(vec![]));
    let reqs = requests.clone();
    tokio::spawn(async move {
        let mut i = 0;
        loop {
            let (mut sock, _) = match l.accept().await {
                Ok(x) => x,
                Err(_) => return,
            };
            let reply = replies[i.min(replies.len() - 1)].clone();
            i += 1;
            let reqs = reqs.clone();
            tokio::spawn(async move {
                let mut buf = vec![];
                let mut tmp = [0u8; 4096];
                let (head_end, clen) = loop {
                    let n = match sock.read(&mut tmp).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => n,
                    };
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..p]).to_lowercase();
                        let clen = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                            .unwrap_or(0);
                        break (p + 4, clen);
                    }
                };
                while buf.len() < head_end + clen {
                    let n = match sock.read(&mut tmp).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => n,
                    };
                    buf.extend_from_slice(&tmp[..n]);
                }
                let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
                let mut lines = head.lines();
                let path = lines.next().unwrap_or("").split(' ').nth(1).unwrap_or("").to_string();
                let headers = lines
                    .filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_string(), v.trim().to_string())))
                    .collect();
                let body = String::from_utf8_lossy(&buf[head_end..head_end + clen]).to_string();
                reqs.lock().unwrap().push(Recorded { path, headers, body });
                match reply {
                    Reply::Json(status, hs, body) => {
                        let mut r = format!(
                            "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n",
                            body.len()
                        );
                        for (k, v) in hs {
                            r.push_str(&format!("{k}: {v}\r\n"));
                        }
                        r.push_str("\r\n");
                        r.push_str(&body);
                        let _ = sock.write_all(r.as_bytes()).await;
                    }
                    Reply::Sse { chunks, hang } => {
                        let _ = sock
                            .write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n")
                            .await;
                        for (c, d) in chunks {
                            tokio::time::sleep(d).await;
                            if sock.write_all(c.as_bytes()).await.is_err() {
                                return;
                            }
                            let _ = sock.flush().await;
                        }
                        if hang {
                            tokio::time::sleep(Duration::from_secs(30)).await;
                        }
                    }
                    Reply::Silence => tokio::time::sleep(Duration::from_secs(30)).await,
                }
            });
        }
    });
    Mock { url, requests }
}

pub fn anthropic_sse(parts: &[&str], stop: &str) -> String {
    anthropic_sse_model(parts, stop, "claude-sonnet-5-5")
}

pub fn anthropic_sse_model(parts: &[&str], stop: &str, model: &str) -> String {
    let mut s = format!("event: message_start\ndata: {{\"type\":\"message_start\",\"message\":{{\"id\":\"msg_1\",\"model\":\"{model}\",\"usage\":{{\"input_tokens\":123,\"output_tokens\":1}}}}}}\n\n");
    s.push_str("event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n");
    for p in parts {
        let d = serde_json::json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":p}});
        s.push_str(&format!("event: content_block_delta\ndata: {d}\n\n"));
    }
    s.push_str("event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n");
    s.push_str(&format!("event: message_delta\ndata: {{\"type\":\"message_delta\",\"delta\":{{\"stop_reason\":\"{stop}\"}},\"usage\":{{\"output_tokens\":45}}}}\n\n"));
    s.push_str("event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n");
    s
}

pub fn one(s: String) -> Reply {
    Reply::Sse { chunks: vec![(s, Duration::ZERO)], hang: false }
}
