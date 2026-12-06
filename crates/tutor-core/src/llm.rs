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
    #[error("the local model answered with HTTP status {0}")]
    Status(u16),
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
            // A redirect could point anywhere; never follow one, so student
            // text cannot leave this computer.
            .redirect(reqwest::redirect::Policy::none())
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
    /// Asks llama.cpp to render the chat template with thinking turned off
    /// (Qwen3.5); templates that do not use the flag ignore it.
    chat_template_kwargs: TemplateKwargs,
}

#[derive(Serialize)]
struct TemplateKwargs {
    enable_thinking: bool,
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
        let resp = self
            .http
            .post(url)
            .json(&ChatRequest {
                messages,
                max_tokens,
                temperature,
                stream: false,
                chat_template_kwargs: TemplateKwargs { enable_thinking: false },
            })
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(LlmError::Status(resp.status().as_u16()));
        }
        let resp: ChatResponse = resp.json().await?;
        let text = resp.choices.into_iter().next().map(|c| c.message.content).unwrap_or_default();
        let text = strip_thinking(&text);
        if text.is_empty() {
            Err(LlmError::Empty)
        } else {
            Ok(text)
        }
    }
}

/// Qwen-style models may emit a `<think>...</think>` block; students never see
/// it. A block left open (the reply hit its length limit mid-thought) hides
/// everything after it, which can leave an empty reply; the caller treats
/// that as an error rather than showing raw reasoning.
pub fn strip_thinking(s: &str) -> String {
    let mut out = s.to_string();
    while let Some(a) = out.find("<think>") {
        match out[a..].find("</think>") {
            Some(rel) => out.replace_range(a..a + rel + "</think>".len(), ""),
            None => out.truncate(a),
        }
    }
    // A stray closing tag (template already opened the block): keep what follows.
    if let Some(b) = out.rfind("</think>") {
        out = out[b + "</think>".len()..].to_string();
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
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        fake_server_raw(Box::leak(resp.into_boxed_str())).await
    }

    /// A one-shot server that sends `raw` as the whole HTTP response.
    async fn fake_server_raw(raw: &'static str) -> (String, tokio::task::JoinHandle<String>) {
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
            sock.write_all(raw.as_bytes()).await.unwrap();
            req
        });
        (format!("http://127.0.0.1:{}/", addr.port()), handle)
    }

    #[tokio::test]
    async fn redirects_are_not_followed() {
        let (url, _h) = fake_server_raw(
            "HTTP/1.1 307 Temporary Redirect\r\nLocation: https://example.com/steal\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )
        .await;
        let server = LlamaServer::new(&url).unwrap();
        let err = server.chat(&[ChatMessage::user("secret")], 10, 0.0).await.unwrap_err();
        assert!(matches!(err, LlmError::Status(307)), "got {err:?}");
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
        assert!(req.contains(r#""enable_thinking":false"#));
    }

    #[test]
    fn thinking_blocks_are_removed() {
        assert_eq!(strip_thinking("<think>plan</think>\nWhat do you notice?"), "What do you notice?");
        assert_eq!(strip_thinking("Hello"), "Hello");
        assert_eq!(strip_thinking("<think>the answer is 6 so"), "");
        assert_eq!(strip_thinking("Hi <think>unfinished"), "Hi");
        assert_eq!(strip_thinking("reasoning</think>What do you notice?"), "What do you notice?");
    }
}
