//! The real transport: Gemini `generateContent` over HTTPS.

use crate::classify::HttpError;
use crate::engine::{Request, Transport};
use base64::Engine as _;
use serde_json::{json, Value};
use std::future::Future;
use std::time::Duration;

pub struct GeminiTransport {
    client: reqwest::Client,
    base_url: String,
    prompt: String,
}

impl GeminiTransport {
    pub fn new() -> GeminiTransport {
        Self::with_base_url("https://generativelanguage.googleapis.com")
    }

    /// A different base URL is used by tests (a local fake server).
    pub fn with_base_url(base: &str) -> GeminiTransport {
        GeminiTransport {
            client: reqwest::Client::builder().timeout(Duration::from_secs(120)).build().expect("http client"),
            base_url: base.trim_end_matches('/').to_string(),
            prompt: "Extract the transactions from this stock register image.".to_string(),
        }
    }

    pub fn body(&self, req: &Request) -> Value {
        json!({
            "systemInstruction": {"parts": [{"text": req.system}]},
            "contents": [{
                "role": "user",
                "parts": [
                    {"inlineData": {"mimeType": req.mime, "data": base64::engine::general_purpose::STANDARD.encode(&req.image)}},
                    {"text": self.prompt}
                ]
            }],
            "generationConfig": {
                "temperature": 0,
                "responseMimeType": "application/json",
                "responseSchema": req.schema
            }
        })
    }
}

impl Default for GeminiTransport {
    fn default() -> Self {
        Self::new()
    }
}

fn map_err(e: reqwest::Error) -> HttpError {
    if e.is_timeout() {
        HttpError::Timeout
    } else {
        HttpError::Network(e.to_string())
    }
}

impl Transport for GeminiTransport {
    fn generate(&self, api_key: &str, req: &Request) -> impl Future<Output = Result<String, HttpError>> + Send {
        let url = format!("{}/v1beta/models/{}:generateContent", self.base_url, req.model);
        let body = self.body(req);
        let key = api_key.to_string();
        let client = self.client.clone();
        async move {
            let resp = client.post(url).header("x-goog-api-key", key).json(&body).send().await.map_err(map_err)?;
            let code = resp.status().as_u16();
            let text = resp.text().await.map_err(map_err)?;
            if !(200..300).contains(&code) {
                return Err(HttpError::Status { code, body: text });
            }
            let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            let mut out = String::new();
            if let Some(parts) = v.pointer("/candidates/0/content/parts").and_then(|p| p.as_array()) {
                for p in parts {
                    if let Some(t) = p.get("text").and_then(|t| t.as_str()) {
                        out.push_str(t);
                    }
                }
            }
            // An empty answer (for example a blocked response) goes through the "unreadable answer" path.
            Ok(out)
        }
    }

    fn online(&self) -> impl Future<Output = bool> + Send {
        let client = self.client.clone();
        let url = self.base_url.clone();
        async move {
            // Any HTTP response, even an error page, proves the network is up.
            client.head(url).timeout(Duration::from_secs(5)).send().await.is_ok()
        }
    }
}
