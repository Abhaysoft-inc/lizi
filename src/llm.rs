//! AI engine client: Ollama's own API, or any OpenAI-compatible local server
//! (LM Studio, llama.cpp server, vLLM, …). Plain HTTP only: reqwest is built
//! without TLS, so Lizi cannot reach cloud APIs even by mistake.

use crate::config;
use anyhow::{anyhow, Context, Result};
use serde_json::{json, Value};
use std::time::Duration;

pub struct Llm {
    client: reqwest::blocking::Client,
}

fn client(timeout: Duration) -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder().timeout(timeout).no_proxy().build().expect("http client")
}

/// Only Qwen3 text models take Ollama's `think` flag; sending it to others errors.
fn supports_think(model: &str) -> bool {
    model.starts_with("qwen3:")
}

/// Short text for an error shown on the island: the "not running" message on its
/// own, without the raw network error chain under it.
pub fn friendly(e: &anyhow::Error) -> String {
    let top = e.to_string();
    if top.contains("isn't running at") {
        top
    } else {
        format!("{e:#}")
    }
}

fn unreachable(url: &str) -> String {
    format!("{} isn't running at {}. Start it and try again.", config::engine_name(&crate::settings::get().engine), url.trim_start_matches("http://"))
}

impl Llm {
    pub fn new() -> Self {
        Self { client: client(Duration::from_secs(config::LLM_TIMEOUT_SECS)) }
    }

    /// Loads the model into memory so the first real request is fast.
    pub fn warm_up(&self, model: &str) -> Result<()> {
        let url = config::llm_url();
        if config::is_ollama() {
            let mut body = json!({
                "model": model, "prompt": "hi", "stream": false, "keep_alive": -1,
                "options": { "num_predict": 1, "num_ctx": config::NUM_CTX }
            });
            if supports_think(model) {
                body["think"] = json!(false);
            }
            self.client
                .post(format!("{url}/api/generate"))
                .timeout(Duration::from_secs(120))
                .json(&body)
                .send()?
                .error_for_status()?;
        } else {
            self.client
                .post(format!("{url}/chat/completions"))
                .timeout(Duration::from_secs(120))
                .json(&json!({ "model": model, "max_tokens": 1, "messages": [{ "role": "user", "content": "hi" }] }))
                .send()?
                .error_for_status()?;
        }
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
        let url = config::llm_url();
        let content = if config::is_ollama() {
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
                "options": { "num_ctx": config::NUM_CTX, "num_predict": max_tokens, "temperature": 0.2 }
            });
            if supports_think(model) {
                body["think"] = json!(false);
            }
            let resp: Value = self
                .client
                .post(format!("{url}/api/chat"))
                .json(&body)
                .send()
                .with_context(|| unreachable(&url))?
                .error_for_status()?
                .json()?;
            resp["message"]["content"].as_str().ok_or_else(|| anyhow!("unexpected response: {resp}"))?.to_string()
        } else {
            // OpenAI-compatible. Qwen3 on these servers: "/no_think" turns reasoning off.
            let user_text = if model.to_lowercase().contains("qwen3") { format!("{user}\n/no_think") } else { user.to_string() };
            let user_content = match image_b64 {
                Some(img) => json!([
                    { "type": "text", "text": user_text },
                    { "type": "image_url", "image_url": { "url": format!("data:image/jpeg;base64,{img}") } }
                ]),
                None => json!(user_text),
            };
            let mut body = json!({
                "model": model,
                "stream": false,
                "temperature": 0.2,
                "max_tokens": max_tokens,
                "messages": [ { "role": "system", "content": system }, { "role": "user", "content": user_content } ],
                "response_format": { "type": "json_object" }
            });
            let send = |b: &Value| self.client.post(format!("{url}/chat/completions")).json(b).send();
            let mut resp = send(&body).with_context(|| unreachable(&url))?;
            if resp.status().as_u16() == 400 {
                // Some servers (e.g. LM Studio) reject json_object: retry without it.
                body.as_object_mut().unwrap().remove("response_format");
                resp = send(&body).with_context(|| unreachable(&url))?;
            }
            let v: Value = resp.error_for_status()?.json()?;
            v["choices"][0]["message"]["content"].as_str().ok_or_else(|| anyhow!("unexpected response: {v}"))?.to_string()
        };
        parse_json_loose(&content)
    }
}

/// Models available on an engine (sorted). `engine`/`url` are passed so setup can test
/// an address before saving it.
pub fn list_models(engine: &str, url: &str, timeout_ms: u64) -> Result<Vec<String>> {
    let url = url.trim_end_matches('/');
    let c = client(Duration::from_millis(timeout_ms));
    let mut names: Vec<String> = if engine == "ollama" {
        let v: Value = c.get(format!("{url}/api/tags")).send()?.error_for_status()?.json()?;
        v["models"].as_array().cloned().unwrap_or_default().iter().filter_map(|m| m["name"].as_str().map(String::from)).collect()
    } else {
        let v: Value = c.get(format!("{url}/models")).send()?.error_for_status()?.json()?;
        v["data"].as_array().cloned().unwrap_or_default().iter().filter_map(|m| m["id"].as_str().map(String::from)).collect()
    };
    names.sort();
    Ok(names)
}

/// Text embedding for memory search (None on any failure: memory falls back to keywords).
#[allow(dead_code)]
pub fn embed(model: &str, text: &str, timeout_ms: u64) -> Option<Vec<f32>> {
    let url = config::llm_url();
    let c = client(Duration::from_millis(timeout_ms));
    let v: Value = if config::is_ollama() {
        c.post(format!("{url}/api/embed")).json(&json!({ "model": model, "input": text, "keep_alive": -1 })).send().ok()?.json().ok()?
    } else {
        c.post(format!("{url}/embeddings")).json(&json!({ "model": model, "input": text })).send().ok()?.json().ok()?
    };
    let arr = if config::is_ollama() { &v["embeddings"][0] } else { &v["data"][0]["embedding"] };
    let e: Vec<f32> = arr.as_array()?.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect();
    (!e.is_empty()).then_some(e)
}

/// Downloads a model into Ollama (blocking; can take minutes).
pub fn pull_model(url: &str, model: &str) -> Result<()> {
    let c = client(Duration::from_secs(60 * 60));
    let v: Value = c
        .post(format!("{}/api/pull", url.trim_end_matches('/')))
        .json(&json!({ "model": model, "stream": false }))
        .send()?
        .error_for_status()?
        .json()?;
    match v["status"].as_str() {
        Some("success") => Ok(()),
        _ => Err(anyhow!("{}", v["error"].as_str().unwrap_or("pull failed"))),
    }
}

/// Accepts raw JSON, JSON in ``` fences, or JSON with text around it.
pub fn parse_json_loose(s: &str) -> Result<Value> {
    if let Ok(v) = serde_json::from_str::<Value>(s.trim()) {
        return Ok(v);
    }
    let (a, b) = (s.find('{'), s.rfind('}'));
    match (a, b) {
        (Some(a), Some(b)) if b > a => serde_json::from_str(&s[a..=b]).context("model returned invalid JSON"),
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

    #[test]
    fn urls() {
        use crate::config::{host_port, is_local, url_problem};
        assert!(is_local("http://127.0.0.1:1234/v1"));
        assert!(is_local("http://localhost:11434"));
        assert!(!is_local("http://192.168.1.5:11434"));
        assert_eq!(host_port("http://127.0.0.1:8178", 1), ("127.0.0.1".into(), 8178));
        assert_eq!(host_port("http://localhost/v1", 80), ("localhost".into(), 80));
        assert!(url_problem("https://api.openai.com/v1").is_some());
        assert!(url_problem("http://127.0.0.1:11434").is_none());
    }
}
