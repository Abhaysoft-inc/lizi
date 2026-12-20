//! Local-first, in-process memory subsystem for Lizi.
//!
//! - `store`: SQLite (`raw_events`, `memories`, `memories_fts`, `memories_vec`) + `core_memory.yaml`.
//! - `embedder`: CPU-only `fastembed` (`BGESmallENV15`, 384 dims) — zero VRAM contention with Ollama.
//! - `retriever`: Heuristic gate + FTS5 BM25 + `sqlite-vec` KNN merged via RRF (<30 ms hot path).
//! - `prompt_builder`: Keeps static system prompt + `core_memory.yaml` untouched at top (KV cache)
//!   and injects `<relevant_memory>` right before the latest user message.
//! - `consolidator`: Background Tokio idle worker (60s debounce) extracting atomic memories via Ollama JSON.

pub mod consolidator;
pub mod embedder;
pub mod prompt_builder;
pub mod retriever;
pub mod store;

use crate::settings;
use anyhow::Result;
use regex::Regex;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::SystemTime;

pub use store::{CoreMemory, MemoryKind, MemoryRecord, MemoryStatus, MemoryStore};

const MAX_REDACT_CHARS: usize = 700;

/// Legacy kind constants retained so callers (`pipeline.rs`, `ui.rs`, `dashboard.rs`)
/// map cleanly onto `MemoryKind`.
pub mod kind {
    pub const FIX: &str = "fix";
    pub const TASK: &str = "task";
    pub const FACT: &str = "fact";
    pub const PREFERENCE: &str = "preference";

    pub const FOR_REPLY: &[&str] = &[FACT, PREFERENCE];
    pub const FOR_TERMINAL: &[&str] = &[FIX, FACT, PREFERENCE];
    pub const FOR_OTHER: &[&str] = &[FACT, PREFERENCE, FIX];
}

pub fn path() -> PathBuf {
    settings::path().with_file_name("memory.db")
}

pub fn core_memory_path() -> PathBuf {
    settings::path().with_file_name("core_memory.yaml")
}

pub fn fastembed_cache_dir() -> PathBuf {
    settings::path().with_file_name("fastembed_cache")
}

fn enabled() -> bool {
    settings::get().memory_enabled
}

fn store() -> Option<&'static Mutex<MemoryStore>> {
    static STORE: OnceLock<Option<Mutex<MemoryStore>>> = OnceLock::new();
    STORE
        .get_or_init(|| match MemoryStore::open(&path()) {
            Ok(s) => Some(Mutex::new(s)),
            Err(e) => {
                eprintln!("memory disabled: {e:#}");
                None
            }
        })
        .as_ref()
}

struct CachedCore {
    core: CoreMemory,
    mtime: Option<SystemTime>,
    loaded_path: PathBuf,
}

fn core_cache() -> &'static RwLock<Option<CachedCore>> {
    static CORE: OnceLock<RwLock<Option<CachedCore>>> = OnceLock::new();
    CORE.get_or_init(|| RwLock::new(None))
}

/// Returns the cached `core_memory.yaml` (reloading only if the file mtime or path changed).
pub fn core_memory() -> CoreMemory {
    let p = core_memory_path();
    let mtime = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
    if let Ok(guard) = core_cache().read() {
        if let Some(c) = guard.as_ref() {
            if c.loaded_path == p && c.mtime == mtime {
                return c.core.clone();
            }
        }
    }
    let loaded = store::load_core_memory(&p).unwrap_or_default();
    let new_mtime = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
    if let Ok(mut guard) = core_cache().write() {
        *guard = Some(CachedCore {
            core: loaded.clone(),
            mtime: new_mtime,
            loaded_path: p,
        });
    }
    loaded
}

/// Renders `static_system` + `core_memory.yaml` at the top to preserve Ollama's KV cache.
pub fn system_prompt(static_system: &str) -> String {
    if !enabled() {
        return static_system.to_string();
    }
    let core = core_memory();
    prompt_builder::build_system_prompt(static_system, &core)
}

/// Initializes SQLite (`memory.db`), `core_memory.yaml`, the CPU `fastembed` model,
/// and the background Tokio idle consolidator.
pub fn warm_up() {
    if !enabled() {
        return;
    }
    let _ = core_memory();
    if let Some(st) = store() {
        consolidator::start(st, fastembed_cache_dir(), enabled);
    }
    let _ = embedder::init(&fastembed_cache_dir());
}

// ---------- privacy ----------

fn number_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"\d[\d \-]{4,}\d").unwrap())
}

/// Windows/text containing credentials, banking, or OTPs that must never be remembered.
pub fn is_sensitive(app: &str, title: &str) -> bool {
    let s = format!("{app} {title}").to_lowercase();
    [
        "password",
        "bitwarden",
        "1password",
        "keepass",
        "lastpass",
        "dashlane",
        "bank",
        "netbanking",
        "paytm",
        "phonepe",
        "gpay",
        "google pay",
        "upi",
        "incognito",
        "inprivate",
        "private browsing",
        "otp",
        "login",
        "sign in",
    ]
    .iter()
    .any(|k| s.contains(k))
}

pub fn redact(text: &str) -> String {
    let t = number_re().replace_all(text, "[number]");
    let t: String = t.split_whitespace().collect::<Vec<_>>().join(" ");
    t.chars().take(MAX_REDACT_CHARS).collect()
}

// ---------- hot-path retrieval & raw turn logging ----------

#[derive(Clone, Debug)]
pub struct Recall {
    pub records: Vec<MemoryRecord>,
    pub items: Vec<String>,
    pub ms: f64,
}

impl Recall {
    /// Formats retrieved memories in `<relevant_memory>` tags, or `None` if empty.
    pub fn prompt_block(&self) -> Option<String> {
        prompt_builder::format_relevant_memory(&self.records)
    }
}

/// Hot-path hybrid retrieval (<30 ms, zero LLM calls):
/// heuristic gate -> CPU query embedding (if warm) -> FTS5 + sqlite-vec RRF -> active top hits.
pub fn recall(query: &str, _title: &str, k: usize, kinds: &[&str]) -> Recall {
    let t0 = std::time::Instant::now();
    let empty = |t0: std::time::Instant| Recall {
        records: vec![],
        items: vec![],
        ms: t0.elapsed().as_secs_f64() * 1000.0,
    };
    if !enabled() || retriever::should_skip_retrieval(query) {
        return empty(t0);
    }
    let Some(st) = store() else {
        return empty(t0);
    };

    let parsed_kinds: Vec<MemoryKind> = kinds.iter().filter_map(|s| MemoryKind::parse(s)).collect();
    if parsed_kinds.is_empty() {
        return empty(t0);
    }

    let q_emb = embedder::try_embed_query(query);
    let opts = retriever::RetrieveOptions {
        max_items: k.clamp(1, 5),
        max_tokens: retriever::DEFAULT_MAX_TOKENS,
        kinds: Some(parsed_kinds),
        ..Default::default()
    };

    let records = {
        let s = st.lock().unwrap();
        retriever::retrieve(&s, query, q_emb.as_deref(), &opts).unwrap_or_default()
    };

    let items = records
        .iter()
        .map(|r| {
            if r.error_signature.is_empty() {
                format!("[{}] {}", r.kind.as_str(), r.content)
            } else {
                format!("[{}] ({}) {}", r.kind.as_str(), r.error_signature, r.content)
            }
        })
        .collect();

    Recall {
        records,
        items,
        ms: t0.elapsed().as_secs_f64() * 1000.0,
    }
}

/// Logs one user/assistant turn into `raw_events` (`processed = 0`) and resets the
/// background Tokio consolidator's 60s idle countdown. Zero LLM calls, <1 ms.
pub fn log_turn(app: &str, title: &str, user_input: &str, assistant_output: &str) {
    if !enabled() || is_sensitive(app, title) {
        return;
    }
    let u = redact(user_input);
    let a = redact(assistant_output);
    if u.is_empty() && a.is_empty() {
        return;
    }
    let Some(st) = store() else { return };
    {
        let s = st.lock().unwrap();
        let _ = s.insert_raw_event(&u, &a);
    }
    consolidator::start(st, fastembed_cache_dir(), enabled);
    consolidator::notify_activity();
}

/// Records an explicit user-approved memory (`fix`, `preference`, or `fact`) or logs raw turns.
pub fn remember(kind_str: &'static str, app: &str, title: &str, text: &str, _unique_per_title: bool) {
    if !enabled() || is_sensitive(app, title) {
        return;
    }
    let cleaned = redact(text);
    if cleaned.split_whitespace().count() < 3 {
        return;
    }

    let Some(st) = store() else { return };
    match MemoryKind::parse(kind_str) {
        Some(mk) => {
            let sig = if mk == MemoryKind::Fix {
                redact(title).chars().take(80).collect::<String>()
            } else {
                String::new()
            };
            let emb = embedder::try_embed_query(&cleaned);
            let s = st.lock().unwrap();
            if let Ok(Some(dup_id)) = s.find_near_duplicate(
                mk,
                &cleaned,
                emb.as_deref(),
                consolidator::NEAR_DUP_MAX_COSINE_DIST,
            ) {
                let _ = s.bump_success(dup_id, 1);
            } else {
                // User-approved fixes/facts start directly as Active.
                let _ = s.insert_memory(mk, &cleaned, &sig, MemoryStatus::Active, emb.as_deref());
            }
        }
        None => {
            // Non-atomic captures (screen/chat/reply/task) go into raw_events for idle triage.
            log_turn(app, title, title, &cleaned);
        }
    }
}

/// Queues a chat exchange for idle consolidation instead of spawning an extra LLM call on the hot path.
pub fn learn_facts(app: &str, title: &str, exchange: &str) {
    log_turn(app, title, title, exchange);
}

// ---------- dashboard helpers ----------

#[derive(Clone, Debug)]
pub struct Item {
    pub id: i64,
    pub ts: i64,
    pub kind: String,
    pub app: String,
    pub title: String,
    pub text: String,
}

pub fn list(filter: &str, kind_filter: Option<&str>, limit: usize) -> Vec<Item> {
    let Some(st) = store() else { return vec![] };
    let parsed_kind = kind_filter.and_then(MemoryKind::parse);
    if kind_filter.is_some() && parsed_kind.is_none() {
        return vec![];
    }
    let s = st.lock().unwrap();
    s.list_memories(filter, parsed_kind, limit)
        .unwrap_or_default()
        .into_iter()
        .map(|r| Item {
            id: r.id,
            ts: r.created_at,
            kind: r.kind.as_str().to_string(),
            app: r.status.as_str().to_string(),
            title: r.error_signature,
            text: r.content,
        })
        .collect()
}

pub fn delete(id: i64) -> Result<()> {
    if let Some(st) = store() {
        let s = st.lock().unwrap();
        s.delete_memory(id)?;
    }
    Ok(())
}

pub fn count() -> i64 {
    store().map(|s| s.lock().unwrap().count_memories()).unwrap_or(0)
}

pub fn pending_count() -> i64 {
    store()
        .map(|s| s.lock().unwrap().count_unprocessed_raw_events())
        .unwrap_or(0)
}

pub fn promote(id: i64) -> Result<()> {
    if let Some(st) = store() {
        let s = st.lock().unwrap();
        s.set_status(id, MemoryStatus::Active)?;
    }
    Ok(())
}

/// Runs one immediate consolidation pass over pending `raw_events` (blocking; call off UI thread).
pub fn consolidate_now() -> Result<consolidator::ConsolidationStats> {
    if !enabled() {
        return Ok(Default::default());
    }
    let Some(st) = store() else {
        return Ok(Default::default());
    };
    let llm = crate::llm::Llm::new();
    let model = crate::config::text_model();
    consolidator::consolidate_batch_with_llm(st, &llm, &model, &fastembed_cache_dir())
}

pub fn clear() -> Result<()> {
    if let Some(st) = store() {
        let s = st.lock().unwrap();
        s.clear_all()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy_redaction_works() {
        assert_eq!(
            redact("Your OTP is 482913, call 98765 43210"),
            "Your OTP is [number], call [number]"
        );
        assert!(is_sensitive("chrome.exe", "HDFC NetBanking - Chrome"));
        assert!(!is_sensitive("whatsapp.root.exe", "hakathon"));
    }
}
