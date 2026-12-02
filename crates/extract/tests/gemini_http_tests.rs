use domain::QuantityMode;
use regscan_extract::*;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;

/// Serves exactly one HTTP request with a canned response and returns the raw request it saw.
fn serve_once(status: &str, body: &str) -> (String, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let status = status.to_string();
    let body = body.to_string();
    let h = thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        loop {
            let n = s.read(&mut tmp).unwrap();
            buf.extend_from_slice(&tmp[..n]);
            let text = String::from_utf8_lossy(&buf).to_string();
            if let Some(pos) = text.find("\r\n\r\n") {
                let head = text[..pos].to_lowercase();
                let len: usize = head.lines().find_map(|l| l.strip_prefix("content-length:")).map(|v| v.trim().parse().unwrap()).unwrap_or(0);
                if buf.len() >= pos + 4 + len {
                    break;
                }
            }
            if n == 0 {
                break;
            }
        }
        let resp = format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        s.write_all(resp.as_bytes()).unwrap();
        String::from_utf8_lossy(&buf).to_string()
    });
    (format!("http://{addr}"), h)
}

fn request() -> Request {
    Request {
        model: "gemini-test".into(),
        system: "system rules".into(),
        image: vec![0xff, 0xd8, 0xff],
        mime: "image/jpeg".into(),
        schema: response_schema(QuantityMode::Whole),
    }
}

#[tokio::test]
async fn request_shape_and_answer_text() {
    let answer = json!({"candidates":[{"content":{"parts":[{"text":"[]"}]}}]}).to_string();
    let (base, h) = serve_once("200 OK", &answer);
    let t = GeminiTransport::with_base_url(&base);
    let out = t.generate("SECRET-KEY", &request()).await.unwrap();
    assert_eq!(out, "[]");
    let raw = h.join().unwrap();
    assert!(raw.starts_with("POST /v1beta/models/gemini-test:generateContent HTTP/1.1"), "{raw}");
    assert!(raw.to_lowercase().contains("x-goog-api-key: secret-key"));
    let body: Value = serde_json::from_str(&raw[raw.find("\r\n\r\n").unwrap() + 4..]).unwrap();
    assert_eq!(body["systemInstruction"]["parts"][0]["text"], "system rules");
    assert_eq!(body["contents"][0]["parts"][0]["inlineData"]["mimeType"], "image/jpeg");
    assert_eq!(body["contents"][0]["parts"][0]["inlineData"]["data"], "/9j/"); // base64 of ff d8 ff
    assert_eq!(body["generationConfig"]["responseMimeType"], "application/json");
    assert_eq!(body["generationConfig"]["temperature"], 0);
    assert_eq!(body["generationConfig"]["responseSchema"]["items"]["properties"]["consumption_quantity"]["type"], "INTEGER");
}

#[tokio::test]
async fn http_errors_keep_their_status_and_body() {
    let (base, h) = serve_once("429 Too Many Requests", r#"{"error":{"message":"Quota exceeded: requests per day"}}"#);
    let t = GeminiTransport::with_base_url(&base);
    let err = t.generate("k", &request()).await.unwrap_err();
    h.join().unwrap();
    match &err {
        HttpError::Status { code, body } => {
            assert_eq!(*code, 429);
            assert!(body.contains("per day"));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(classify(&err), Failure::DailyLimit);
}

#[tokio::test]
async fn an_empty_answer_is_returned_as_empty_text() {
    let (base, h) = serve_once("200 OK", r#"{"promptFeedback":{"blockReason":"OTHER"}}"#);
    let t = GeminiTransport::with_base_url(&base);
    assert_eq!(t.generate("k", &request()).await.unwrap(), "");
    h.join().unwrap();
}

#[tokio::test]
async fn online_check() {
    let (base, h) = serve_once("404 Not Found", "{}");
    let t = GeminiTransport::with_base_url(&base);
    assert!(t.online().await); // an error page still proves the network is up
    h.join().unwrap();
    // nothing listens on this port any more
    let dead = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", l.local_addr().unwrap())
    };
    let t = GeminiTransport::with_base_url(&dead);
    assert!(!t.online().await);
    assert!(matches!(t.generate("k", &request()).await, Err(HttpError::Network(_))));
}
