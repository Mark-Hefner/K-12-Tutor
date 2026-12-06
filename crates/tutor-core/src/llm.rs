//! Client for the local llama.cpp server (OpenAI-compatible chat API).
//!
//! The client refuses any address that is not on this computer, so a
//! misconfiguration can never send student text over the network.

use serde::{Deserialize, Serialize};
use url::{Host, Url};

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("the model server address must be on this computer (127.0.0.1 or localhost), got {0}")]
    NotLocal(String),
    #[error("invalid model server address: {0}")]
    BadUrl(#[from] url::ParseError),
    #[error("could not reach the local model: {0}")]
    Http(#[from] reqwest::Error),
    #[error("the local model returned no reply")]
    Empty,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

impl ChatMessage {
    pub fn system(c: impl Into<String>) -> Self {
        Self { role: "system".into(), content: c.into() }
    }
    pub fn user(c: impl Into<String>) -> Self {
        Self { role: "user".into(), content: c.into() }
    }
    pub fn assistant(c: impl Into<String>) -> Self {
        Self { role: "assistant".into(), content: c.into() }
    }
}

/// Anything that can produce a chat reply. The real implementation talks to
/// llama.cpp; tests use a scripted fake.
#[allow(async_fn_in_trait)]
pub trait ChatModel {
    async fn chat(&self, messages: &[ChatMessage], max_tokens: u32, temperature: f32) -> Result<String, LlmError>;
}

/// Check that a URL points at this computer.
pub fn ensure_local(url: &Url) -> Result<(), LlmError> {
    let local = match url.host() {
        Some(Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    if local {
        Ok(())
    } else {
        Err(LlmError::NotLocal(url.to_string()))
    }
}

pub struct LlamaServer {
    base: Url,
    http: reqwest::Client,
}

impl LlamaServer {
    /// `base` is e.g. `http://127.0.0.1:8080/`.
    pub fn new(base: &str) -> Result<Self, LlmError> {
        let base = Url::parse(base)?;
        ensure_local(&base)?;
        let http = reqwest::Client::builder()
            .no_proxy() // never route local traffic through a system proxy
            .build()?;
        Ok(Self { base, http })
    }

    pub async fn healthy(&self) -> bool {
        match self.base.join("health") {
            Ok(u) => self.http.get(u).send().await.map(|r| r.status().is_success()).unwrap_or(false),
            Err(_) => false,
        }
    }
}

#[derive(Serialize)]
struct ChatRequest<'a> {
    messages: &'a [ChatMessage],
    max_tokens: u32,
    temperature: f32,
    stream: bool,
}

#[derive(Deserialize)]
struct ChatResponse {
    choices: Vec<Choice>,
}

#[derive(Deserialize)]
struct Choice {
    message: ChatMessage,
}

impl ChatModel for LlamaServer {
    async fn chat(&self, messages: &[ChatMessage], max_tokens: u32, temperature: f32) -> Result<String, LlmError> {
        let url = self.base.join("v1/chat/completions")?;
        let resp: ChatResponse = self
            .http
            .post(url)
            .json(&ChatRequest { messages, max_tokens, temperature, stream: false })
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let text = resp.choices.into_iter().next().map(|c| c.message.content).unwrap_or_default();
        let text = strip_thinking(&text);
        if text.is_empty() {
            Err(LlmError::Empty)
        } else {
            Ok(text)
        }
    }
}

/// Qwen-style models may emit a `<think>...</think>` block; students never see it.
pub fn strip_thinking(s: &str) -> String {
    let mut out = s.to_string();
    while let (Some(a), Some(b)) = (out.find("<think>"), out.find("</think>")) {
        if b < a {
            break;
        }
        out.replace_range(a..b + "</think>".len(), "");
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_local_addresses_allowed() {
        assert!(LlamaServer::new("http://127.0.0.1:8080/").is_ok());
        assert!(LlamaServer::new("http://localhost:8080/").is_ok());
        assert!(LlamaServer::new("http://[::1]:8080/").is_ok());
        assert!(matches!(LlamaServer::new("http://10.0.0.5:8080/"), Err(LlmError::NotLocal(_))));
        assert!(matches!(LlamaServer::new("https://api.example.com/"), Err(LlmError::NotLocal(_))));
    }

    /// A one-shot fake of llama-server's OpenAI-compatible endpoint.
    async fn fake_server(body: &'static str) -> (String, tokio::task::JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 16384];
            let mut req = String::new();
            loop {
                let n = sock.read(&mut buf).await.unwrap();
                req.push_str(&String::from_utf8_lossy(&buf[..n]));
                if let Some(i) = req.find("\r\n\r\n") {
                    let len = req[..i]
                        .lines()
                        .find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                        .unwrap_or(0);
                    if req.len() >= i + 4 + len {
                        break;
                    }
                }
            }
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
            req
        });
        (format!("http://127.0.0.1:{}/", addr.port()), handle)
    }

    #[tokio::test]
    async fn talks_to_llama_server_chat_api() {
        let (url, handle) = fake_server(
            r#"{"choices":[{"index":0,"message":{"role":"assistant","content":"<think>hm</think>What do you notice?"},"finish_reason":"stop"}]}"#,
        )
        .await;
        let server = LlamaServer::new(&url).unwrap();
        let reply = server.chat(&[ChatMessage::user("hi")], 50, 0.3).await.unwrap();
        assert_eq!(reply, "What do you notice?");
        let req = handle.await.unwrap();
        assert!(req.starts_with("POST /v1/chat/completions"));
        assert!(req.contains(r#""stream":false"#));
    }

    #[test]
    fn thinking_blocks_are_removed() {
        assert_eq!(strip_thinking("<think>plan</think>\nWhat do you notice?"), "What do you notice?");
        assert_eq!(strip_thinking("Hello"), "Hello");
    }
}
