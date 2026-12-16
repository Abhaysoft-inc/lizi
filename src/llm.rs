//! Minimal Ollama client. Plain HTTP to 127.0.0.1 only (reqwest is built without TLS).

use crate::config;
use anyhow::{anyhow, Context, Result};
use serde_json::{json, Value};
use std::time::Duration;

pub struct Llm {
    client: reqwest::blocking::Client,
}

/// Only Qwen3 text models take the `think` flag; sending it to others errors.
fn supports_think(model: &str) -> bool {
    model.starts_with("qwen3:")
}

impl Llm {
    pub fn new() -> Self {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(config::LLM_TIMEOUT_SECS))
            .no_proxy()
            .build()
            .expect("http client");
        Self { client }
    }

    /// Loads the model into VRAM and keeps it there (keep_alive = -1).
    pub fn warm_up(&self, model: &str) -> Result<()> {
        let mut body = json!({
            "model": model, "prompt": "hi", "stream": false, "keep_alive": -1,
            "options": { "num_predict": 1, "num_ctx": config::NUM_CTX }
        });
        if supports_think(model) {
            body["think"] = json!(false);
        }
        self.client
            .post(format!("{}/api/generate", config::OLLAMA_URL))
            .timeout(Duration::from_secs(120)) // first load can be slow
            .json(&body)
            .send()?
            .error_for_status()?;
        Ok(())
    }

    /// One chat turn that must return a JSON object.
    pub fn chat_json(
        &self,
        model: &str,
        system: &str,
        user: &str,
        image_b64: Option<String>,
        max_tokens: u32,
    ) -> Result<Value> {
        let mut user_msg = json!({ "role": "user", "content": user });
        if let Some(img) = image_b64 {
            user_msg["images"] = json!([img]);
        }
        let mut body = json!({
            "model": model,
            "stream": false,
            "format": "json",
            "keep_alive": -1,
            "messages": [ { "role": "system", "content": system }, user_msg ],
            "options": {
                "num_ctx": config::NUM_CTX,
                "num_predict": max_tokens,
                "temperature": 0.2
            }
        });
        if supports_think(model) {
            body["think"] = json!(false);
        }
        let resp: Value = self
            .client
            .post(format!("{}/api/chat", config::OLLAMA_URL))
            .json(&body)
            .send()
            .context("Ollama not reachable on 127.0.0.1:11434. Is it running?")?
            .error_for_status()?
            .json()?;
        let content = resp["message"]["content"]
            .as_str()
            .ok_or_else(|| anyhow!("unexpected Ollama response: {resp}"))?;
        parse_json_loose(content)
    }
}

/// Accepts raw JSON, JSON in ``` fences, or JSON with text around it.
pub fn parse_json_loose(s: &str) -> Result<Value> {
    if let Ok(v) = serde_json::from_str::<Value>(s.trim()) {
        return Ok(v);
    }
    let (a, b) = (s.find('{'), s.rfind('}'));
    match (a, b) {
        (Some(a), Some(b)) if b > a => {
            serde_json::from_str(&s[a..=b]).context("model returned invalid JSON")
        }
        _ => Err(anyhow!("model returned no JSON: {s}")),
    }
}

/// Reads a string field, empty if missing.
pub fn field(v: &Value, key: &str) -> String {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loose_json() {
        let v = parse_json_loose("```json\n{\"command\": \"pip install x\"}\n```").unwrap();
        assert_eq!(field(&v, "command"), "pip install x");
        assert!(parse_json_loose("no json here").is_err());
    }
}
