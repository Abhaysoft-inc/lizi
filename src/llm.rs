//! AI engine client: Ollama's own API, any OpenAI-compatible server (LM Studio,
//! llama.cpp server, vLLM, … on this computer; OpenAI, Gemini, Groq, OpenRouter in
//! the cloud), or Claude through Anthropic's SDK (claude.rs). Cloud engines are
//! used only when picked in setup or the Dashboard, with the user's own key.

use crate::config;
use anyhow::{anyhow, bail, Context, Result};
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
    if top.contains("isn't running at") || top.contains("Can't reach") {
        top
    } else {
        format!("{e:#}")
    }
}

fn unreachable_for(engine: &str, url: &str) -> String {
    if config::is_cloud(engine) {
        format!("Can't reach {}. Check your internet connection.", config::engine_name(engine))
    } else {
        format!("{} isn't running at {}. Start it and try again.", config::engine_name(engine), url.trim_start_matches("http://"))
    }
}

fn unreachable(url: &str) -> String {
    unreachable_for(&crate::settings::get().engine, url)
}

/// `Authorization: Bearer <key>` when there is a key (local servers usually need none).
fn with_key(rb: reqwest::blocking::RequestBuilder, key: &str) -> reqwest::blocking::RequestBuilder {
    if key.is_empty() { rb } else { rb.bearer_auth(key) }
}

/// The provider's own error text, from `{"error": {"message": …}}` or similar.
fn error_detail(body: &str) -> String {
    let v: Option<Value> = serde_json::from_str(body).ok();
    let v = v.as_ref().map(|v| if v.is_array() { &v[0] } else { v });
    v.and_then(|v| v["error"]["message"].as_str().or(v["error"].as_str()).or(v["message"].as_str()))
        .map(String::from)
        .unwrap_or_else(|| body.chars().take(200).collect())
}

/// A short message for an HTTP error from the engine.
fn http_error(engine: &str, status: u16, body: &str, model: &str) -> anyhow::Error {
    let name = config::engine_name(engine);
    // Gemini answers a bad key with 400 "API key not valid".
    let bad_key = status == 400 && error_detail(body).to_lowercase().contains("api key");
    match status {
        _ if bad_key => anyhow!("{name} rejected the API key. Check it in Dashboard → Models."),
        401 | 403 => anyhow!("{name} rejected the API key. Check it in Dashboard → Models."),
        404 if !model.is_empty() => anyhow!("{name} has no model '{model}'. Pick one in Dashboard → Models."),
        402 => anyhow!("{name}: no credits left on this account."),
        429 => anyhow!("{name} rate limit or quota reached. Wait a moment, or check your plan."),
        _ => anyhow!("{name} error {status}: {}", error_detail(body)),
    }
}

impl Llm {
    pub fn new() -> Self {
        Self { client: client(Duration::from_secs(config::LLM_TIMEOUT_SECS)) }
    }

    /// Loads the model into memory so the first real request is fast.
    /// Cloud engines have nothing to load (and a warm-up call would cost money).
    pub fn warm_up(&self, model: &str) -> Result<()> {
        let url = config::llm_url();
        let engine = crate::settings::get().engine;
        if config::is_cloud(&engine) {
            return Ok(());
        }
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
            with_key(self.client.post(format!("{url}/chat/completions")), &config::api_key())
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
        let engine = crate::settings::get().engine;
        let content = if engine == "anthropic" {
            crate::claude::chat(&url, &config::api_key(), model, system, user, image_b64, max_tokens)?
        } else if config::is_ollama() {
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
            let resp = self.client.post(format!("{url}/api/chat")).json(&body).send().with_context(|| unreachable(&url))?;
            let status = resp.status();
            if !status.is_success() {
                return Err(http_error(&engine, status.as_u16(), &resp.text().unwrap_or_default(), model));
            }
            let resp: Value = resp.json()?;
            resp["message"]["content"].as_str().ok_or_else(|| anyhow!("unexpected response: {resp}"))?.to_string()
        } else {
            self.openai_chat(&engine, &url, model, system, user, image_b64, max_tokens)?
        };
        parse_json_loose(&content)
    }

    /// OpenAI-compatible `/chat/completions`, local or cloud.
    #[allow(clippy::too_many_arguments)]
    fn openai_chat(&self, engine: &str, url: &str, model: &str, system: &str, user: &str, image_b64: Option<String>, max_tokens: u32) -> Result<String> {
        self.openai_chat_with_key(engine, url, &config::api_key(), model, system, user, image_b64, max_tokens)
    }

    #[allow(clippy::too_many_arguments)]
    fn openai_chat_with_key(&self, engine: &str, url: &str, key: &str, model: &str, system: &str, user: &str, image_b64: Option<String>, max_tokens: u32) -> Result<String> {
        let cloud = config::is_cloud(engine);
        // Qwen3 on these servers: "/no_think" turns reasoning off.
        let user_text = if model.to_lowercase().contains("qwen3") { format!("{user}\n/no_think") } else { user.to_string() };
        let user_content = match image_b64 {
            Some(img) => json!([
                { "type": "text", "text": user_text },
                { "type": "image_url", "image_url": { "url": format!("data:image/jpeg;base64,{img}") } }
            ]),
            None => json!(user_text),
        };
        // Cloud models may spend tokens on hidden reasoning first, so give them room.
        // Replies stay short because the prompts ask for short JSON.
        let max_tokens = if cloud { max_tokens.max(1024) } else { max_tokens };
        let mut body = json!({
            "model": model,
            "stream": false,
            "temperature": 0.2,
            "max_tokens": max_tokens,
            "messages": [ { "role": "system", "content": system }, { "role": "user", "content": user_content } ],
            "response_format": { "type": "json_object" }
        });
        if cloud && key.is_empty() {
            bail!("Add your {} API key in Dashboard → Models (get one at {}).", config::engine_name(engine), config::api_key_help(engine));
        }
        let timeout = Duration::from_secs(if cloud { config::CLOUD_TIMEOUT_SECS } else { config::LLM_TIMEOUT_SECS });
        let mut tries = 0;
        let v: Value = loop {
            tries += 1;
            let resp = with_key(self.client.post(format!("{url}/chat/completions")), key)
                .timeout(timeout)
                .json(&body)
                .send()
                .with_context(|| unreachable_for(engine, url))?;
            let status = resp.status().as_u16();
            if (200..300).contains(&status) {
                break resp.json()?;
            }
            let text = resp.text().unwrap_or_default();
            // Providers differ in what they accept: drop or rename the setting the
            // error names, then retry (a few times at most).
            if matches!(status, 400 | 422) && tries < 4 {
                let low = error_detail(&text).to_lowercase();
                if low.contains("api key") {
                    return Err(http_error(engine, status, &text, model));
                }
                let o = body.as_object_mut().unwrap();
                if low.contains("max_tokens") && o.contains_key("max_tokens") {
                    // Newer OpenAI models: "use 'max_completion_tokens' instead".
                    let n = o.remove("max_tokens").unwrap();
                    o.insert("max_completion_tokens".into(), n);
                    continue;
                }
                if low.contains("temperature") && o.remove("temperature").is_some() {
                    continue;
                }
                // Some servers (e.g. LM Studio) reject json_object.
                if o.remove("response_format").is_some() {
                    continue;
                }
            }
            return Err(http_error(engine, status, &text, model));
        };
        match v["choices"][0]["message"]["content"].as_str() {
            Some(c) if !c.trim().is_empty() => Ok(c.to_string()),
            _ if v["choices"][0]["finish_reason"] == "length" => {
                Err(anyhow!("'{model}' used up its token limit before answering (a reasoning model?). Try a faster model."))
            }
            _ => Err(anyhow!("unexpected response: {}", v.to_string().chars().take(300).collect::<String>())),
        }
    }
}

/// Models available on an engine (sorted). `engine`/`url`/`key` are passed so setup can
/// test an address or key before saving it.
pub fn list_models(engine: &str, url: &str, key: &str, timeout_ms: u64) -> Result<Vec<String>> {
    let url = url.trim_end_matches('/');
    let key = key.trim();
    if engine == "anthropic" {
        return crate::claude::list_models(url, key, timeout_ms);
    }
    if config::is_cloud(engine) && key.is_empty() {
        bail!("Add your API key (get one at {}).", config::api_key_help(engine));
    }
    let c = client(Duration::from_millis(if config::is_cloud(engine) { timeout_ms.max(5000) } else { timeout_ms }));
    let get = |path: &str| -> Result<Value> {
        let resp = with_key(c.get(format!("{url}/{path}")), key).send().with_context(|| unreachable_for(engine, url))?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(http_error(engine, status, &resp.text().unwrap_or_default(), ""));
        }
        Ok(resp.json()?)
    };
    let mut names: Vec<String> = if engine == "ollama" {
        let v = get("api/tags")?;
        v["models"].as_array().cloned().unwrap_or_default().iter().filter_map(|m| m["name"].as_str().map(String::from)).collect()
    } else {
        let v = get("models")?;
        v["data"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter_map(|m| m["id"].as_str())
            // Gemini lists ids as "models/gemini-…" but takes them without the prefix.
            .map(|id| id.trim_start_matches("models/").to_string())
            .filter(|id| !config::is_cloud(engine) || is_chat_model(id))
            .collect()
    };
    names.sort();
    names.dedup();
    Ok(names)
}

/// Cloud model lists include speech, image and embedding models that can't chat.
fn is_chat_model(id: &str) -> bool {
    let l = id.to_lowercase();
    !["embed", "whisper", "tts", "dall-e", "moderation", "transcribe", "realtime", "audio", "image-", "imagen", "veo", "guard", "aqa"]
        .iter()
        .any(|k| l.contains(k))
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

    #[test]
    fn cloud_engines() {
        use crate::config::{engine_url, engine_url_problem, is_cloud, ENGINES};
        for (id, _, url) in ENGINES {
            // Every built-in address passes its own check: https for cloud, local http otherwise.
            assert!(engine_url_problem(id, url).is_none(), "{id}");
            assert_eq!(is_cloud(id), url.starts_with("https://"), "{id}");
        }
        assert!(engine_url_problem("groq", "http://api.groq.com/openai/v1").is_some());
        assert!(engine_url_problem("ollama", engine_url("groq")).is_some());
    }

    #[test]
    fn provider_errors() {
        assert_eq!(error_detail(r#"{"error":{"message":"Invalid model"}}"#), "Invalid model");
        assert_eq!(error_detail(r#"[{"error":{"code":400,"message":"bad key"}}]"#), "bad key"); // Gemini
        assert_eq!(error_detail(r#"{"error":"nope"}"#), "nope");
        assert!(http_error("openai_api", 401, "", "m").to_string().contains("rejected the API key"));
        assert!(http_error("groq", 404, "", "llama-x").to_string().contains("no model 'llama-x'"));
        assert!(is_chat_model("gpt-4.1-mini") && is_chat_model("gemini-2.5-flash"));
        assert!(!is_chat_model("text-embedding-3-small") && !is_chat_model("whisper-large-v3"));
    }

    /// Live checks against the real APIs with a fake key: each must come back as the
    /// friendly "rejected the API key" message. `cargo test -- --ignored cloud_bad_keys`
    #[test]
    #[ignore]
    fn cloud_bad_keys() {
        for e in ["openai_api", "gemini", "groq", "openrouter", "anthropic"] {
            let url = crate::config::engine_url(e);
            let r = if e == "anthropic" {
                crate::claude::chat(url, "sk-ant-fake", "claude-haiku-5-5", "Reply with JSON.", "hi", None, 50)
            } else {
                Llm::new().openai_chat_with_key(e, url, "sk-fake", "gpt-4.1-mini", "Reply with JSON.", "hi", None, 50)
            };
            let msg = format!("{:#}", r.unwrap_err());
            println!("{e}: {msg}");
            assert!(msg.contains("rejected the API key"), "{e}: {msg}");
        }
    }
}
