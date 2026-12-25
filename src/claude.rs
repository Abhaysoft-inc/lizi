//! Claude through Anthropic's official Rust SDK. The SDK is async and the rest of Lizi is
//! blocking, so calls run on one small shared Tokio runtime and the caller waits on a channel.
//! That works from any thread, including the memory worker's `spawn_blocking` threads.

use anthropic::types::beta::messages::{
    BetaBase64ImageSourceMediaType, BetaContentBlock, BetaContentBlockParam, BetaEffortLevel, BetaFallbacksParam,
    BetaImageBlockParam, BetaImageBlockParamSource, BetaMessageParam, BetaOutputConfig, BetaStopReason,
    MessageCreateParams,
};
use anthropic::types::models::ModelListParams;
use anthropic::{ApiErrorKind, CallError, Client, ClientBuilder};
use anyhow::{anyhow, bail, Result};
use std::future::Future;
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::Duration;

/// Models that take the server-side refusal fallback: if Claude declines, the API
/// retries the request on a suitable model instead of returning nothing.
const FALLBACK_MODELS: &[&str] = &["claude-fable-5-2", "claude-fable-5-1", "claude-opus-5-5", "claude-opus-5", "claude-sonnet-5-5"];

/// Room for Claude's thinking plus the short JSON answer. Thinking counts toward
/// `max_tokens`, so Lizi's small local-model limits would cut answers off.
const MIN_MAX_TOKENS: u32 = 4096;

fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("lizi-claude")
            .enable_all()
            .build()
            .expect("tokio runtime for Claude")
    })
}

/// Runs `fut` on the shared runtime and waits for its result.
fn run<T: Send + 'static>(fut: impl Future<Output = T> + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    runtime().spawn(async move {
        let _ = tx.send(fut.await);
    });
    rx.recv().expect("Claude request task ended without a result")
}

/// An empty key falls back to the SDK's own sign-in: `ANTHROPIC_API_KEY` or an `ant auth login` profile.
fn build(url: &str, key: &str, timeout: Duration) -> Result<Client> {
    let b = ClientBuilder::from_env().base_url(url).timeout(timeout).max_retries(1);
    let b = if key.is_empty() { b } else { b.api_key(key) };
    b.build().map_err(|e| anyhow!("Claude client setup failed: {e}"))
}

/// One client per (address, key), reused so connections stay warm.
fn cached(url: &str, key: &str, timeout: Duration) -> Result<Client> {
    static CACHE: OnceLock<Mutex<Option<(String, String, Client)>>> = OnceLock::new();
    let mut c = CACHE.get_or_init(|| Mutex::new(None)).lock().unwrap();
    if let Some((u, k, client)) = c.as_ref() {
        if u == url && k == key {
            return Ok(client.clone());
        }
    }
    let client = build(url, key, timeout)?;
    *c = Some((url.to_string(), key.to_string(), client.clone()));
    Ok(client)
}

fn friendly(e: CallError, model: &str) -> anyhow::Error {
    match &e {
        CallError::Api(api) => match api.kind() {
            ApiErrorKind::Authentication | ApiErrorKind::PermissionDenied => {
                anyhow!("Claude rejected the API key. Check it in Dashboard → Models.")
            }
            ApiErrorKind::NotFound => anyhow!("Claude has no model '{model}'. Pick one in Dashboard → Models."),
            ApiErrorKind::RateLimit => anyhow!("Claude rate limit reached. Wait a moment and try again."),
            _ => anyhow!("Claude error: {api}"),
        },
        CallError::Timeout(_) => anyhow!("Claude took too long to answer. Try again."),
        _ => anyhow!("Can't reach Claude ({e}). Check your internet connection."),
    }
}

fn is_bad_request(e: &CallError) -> bool {
    matches!(e, CallError::Api(api) if api.kind() == ApiErrorKind::BadRequest)
}

/// One request; returns the reply text.
pub fn chat(url: &str, key: &str, model: &str, system: &str, user: &str, image_b64: Option<String>, max_tokens: u32) -> Result<String> {
    let client = cached(url, key, Duration::from_secs(crate::config::CLOUD_TIMEOUT_SECS))?;
    let mut content: Vec<BetaContentBlockParam> = Vec::new();
    if let Some(img) = image_b64 {
        content.push(BetaImageBlockParam::new(BetaImageBlockParamSource::base64(img, BetaBase64ImageSourceMediaType::Jpeg)).into());
    }
    content.push(BetaContentBlockParam::text(user));

    // No temperature: current Claude models reject sampling settings.
    let mut base = MessageCreateParams::new(model, [BetaMessageParam::user(content)], i64::from(max_tokens.max(MIN_MAX_TOKENS))).system(system);
    if FALLBACK_MODELS.contains(&model) {
        base = base.add_beta("server-side-fallback-2026-07-01").fallbacks(BetaFallbacksParam::Default);
    }
    // Low effort: Lizi's tasks are short, and the island should answer fast.
    let fast = base.clone().output_config(BetaOutputConfig::new().effort(BetaEffortLevel::Low));

    let model_name = model.to_string();
    let msg = run(async move {
        match client.beta().messages().create(fast).await {
            // Older models (e.g. Haiku 4.5) don't take an effort level: retry without it.
            Err(e) if is_bad_request(&e) => client.beta().messages().create(base).await,
            other => other,
        }
    })
    .map_err(|e| friendly(e, &model_name))?;

    if matches!(msg.stop_reason, Some(BetaStopReason::Refusal)) {
        bail!("Claude declined this request.");
    }
    // After a refusal fallback, only the blocks after the `fallback` block are the answer.
    let start = msg.content.iter().rposition(|b| b.kind() == "fallback").map_or(0, |i| i + 1);
    let text: String = msg.content[start..]
        .iter()
        .filter_map(|b| match b {
            BetaContentBlock::Text(t) => Some(t.text.as_str()),
            _ => None,
        })
        .collect();
    if text.trim().is_empty() {
        if matches!(msg.stop_reason, Some(BetaStopReason::MaxTokens)) {
            bail!("Claude ran out of room before answering. Try again.");
        }
        bail!("Claude returned no text.");
    }
    Ok(text)
}

/// Model ids this key can use, newest first as the API lists them.
pub fn list_models(url: &str, key: &str, timeout_ms: u64) -> Result<Vec<String>> {
    let client = build(url, key, Duration::from_millis(timeout_ms.max(4000)))?;
    let page = run(async move { client.models().list(ModelListParams::new().limit(100)).await }).map_err(|e| friendly(e, ""))?;
    Ok(page.data.into_iter().map(|m| m.id).collect())
}
