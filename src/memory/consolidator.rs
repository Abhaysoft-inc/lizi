//! Background Tokio idle consolidator.
//!
//! Waits until the assistant has been idle for `IDLE_DEBOUNCE` (60s after the last turn),
//! triages unprocessed `raw_events` with a zero-LLM heuristic filter, extracts atomic
//! `fix | preference | fact` memories via the existing Ollama client (`format: "json"`),
//! deduplicates with CPU embeddings, and persists new items in `quarantine` status
//! (or bumps `success_count` on near-duplicates).

use crate::llm::Llm;
use crate::memory::store::{MemoryKind, MemoryStatus, MemoryStore, RawEvent};
use crate::memory::{embedder, is_sensitive, redact};
use anyhow::Result;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::Notify;

pub const IDLE_DEBOUNCE: Duration = Duration::from_secs(60);
pub const BATCH_LIMIT: usize = 16;
/// Cosine distance <= 0.12 corresponds to cosine similarity >= 0.88.
pub const NEAR_DUP_MAX_COSINE_DIST: f32 = 0.12;
/// Number of confirmations needed to auto-promote a `quarantine` memory to `active`.
pub const PROMOTE_SUCCESS_THRESHOLD: i64 = 2;

const CONSOLIDATION_SYSTEM: &str = r#"You extract lasting, atomic memories from one user/assistant turn.
Extract ONLY genuinely reusable items:
- "fix": a concrete command, workaround, or root cause that resolved an error (include short error_signature if any).
- "preference": user's formatting, shell, language, tool, or reply preference.
- "fact": a lasting fact about the user, project, environment, or schedule.
Skip greetings, transient screen noise, and one-off filler.
Reply ONLY with JSON:
{"items":[{"kind":"fix"|"preference"|"fact","content":"<one short standalone sentence>","error_signature":"<optional error code or empty>"}]}
Return {"items":[]} if nothing lasting should be saved."#;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractedMemory {
    pub kind: MemoryKind,
    pub content: String,
    pub error_signature: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConsolidationStats {
    pub fetched: usize,
    pub skipped_low_signal: usize,
    pub extracted: usize,
    pub deduplicated: usize,
    pub marked_processed: usize,
}

struct ConsolidatorHandle {
    _rt: tokio::runtime::Runtime,
    notify: Arc<Notify>,
}

static HANDLE: OnceLock<ConsolidatorHandle> = OnceLock::new();

/// Starts the background Tokio idle consolidator once per process.
pub fn start(
    store: &'static Mutex<MemoryStore>,
    cache_dir: PathBuf,
    enabled_fn: fn() -> bool,
) {
    HANDLE.get_or_init(|| {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("lizi-memory-consolidator")
            .enable_time()
            .build()
            .expect("tokio runtime for memory consolidator");
        let notify = Arc::new(Notify::new());
        let notify_bg = notify.clone();

        rt.spawn(async move {
            // Also check any unprocessed events left from an earlier session after initial idle.
            let mut has_pending = true;
            loop {
                if !has_pending {
                    notify_bg.notified().await;
                }
                // Idle debounce: reset the 60s timer whenever a new turn arrives.
                loop {
                    tokio::select! {
                        _ = notify_bg.notified() => continue,
                        _ = tokio::time::sleep(IDLE_DEBOUNCE) => break,
                    }
                }
                has_pending = false;

                if !enabled_fn() {
                    continue;
                }

                let cache = cache_dir.clone();
                let res = tokio::task::spawn_blocking(move || {
                    let llm = Llm::new();
                    let model = crate::config::text_model();
                    consolidate_batch_with_llm(store, &llm, &model, &cache)
                })
                .await;

                if let Ok(Ok(stats)) = res {
                    // If we hit a full batch, drain remaining unprocessed events on the next idle window.
                    has_pending = stats.fetched == BATCH_LIMIT && stats.marked_processed > 0;
                }
            }
        });

        ConsolidatorHandle { _rt: rt, notify }
    });
}

/// Resets the 60-second idle countdown after an active user turn.
pub fn notify_activity() {
    if let Some(h) = HANDLE.get() {
        h.notify.notify_one();
    }
}

/// Zero-LLM heuristic triage: returns `true` only when a turn carries likely signal.
pub fn is_high_signal_event(ev: &RawEvent) -> bool {
    let u = ev.user_input.trim();
    let a = ev.assistant_output.trim();
    if u.is_empty() && a.is_empty() {
        return false;
    }
    if is_sensitive("", u) || is_sensitive("", a) {
        return false;
    }

    let u_words = u.split_whitespace().count();
    let a_words = a.split_whitespace().count();
    if u_words + a_words < 5 {
        return false;
    }

    let combined = format!("{u} {a}").to_ascii_lowercase();
    let low_signal_only = [
        "ok", "okay", "thanks", "thank you", "hi", "hello", "hey", "cool", "nice", "got it",
        "bye", "haan", "theek hai", "accha",
    ];
    if low_signal_only.contains(&u.to_ascii_lowercase().as_str()) && a_words < 6 {
        return false;
    }

    let signal_markers = [
        "error", "failed", "fix", "fixed", "command", "cargo", "pip", "npm", "git", "python",
        "powershell", "prefer", "always", "never", "remember", "installed", "path", "port",
        "deadline", "meeting", "tomorrow", "address", "email", "project", "use ", "instead",
        "err_", "e0", "lnk", "exception", "traceback", "warning",
    ];
    if signal_markers.iter().any(|m| combined.contains(m)) {
        return true;
    }

    // Longer substantive exchanges are worth inspecting.
    u_words >= 6 || a_words >= 8
}

/// Parses Ollama JSON extraction output into validated atomic items.
pub fn parse_extracted_memories(v: &Value) -> Vec<ExtractedMemory> {
    let mut out = Vec::new();
    if let Some(arr) = v.get("items").and_then(|x| x.as_array()) {
        for item in arr {
            let kind_str = item.get("kind").and_then(|x| x.as_str()).unwrap_or("fact");
            let Some(kind) = MemoryKind::parse(kind_str) else {
                continue;
            };
            let content = item
                .get("content")
                .and_then(|x| x.as_str())
                .map(redact)
                .unwrap_or_default();
            if content.split_whitespace().count() < 3 || content.chars().count() > 280 {
                continue;
            }
            let error_signature = item
                .get("error_signature")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .chars()
                .take(80)
                .collect();
            out.push(ExtractedMemory {
                kind,
                content,
                error_signature,
            });
            if out.len() >= 4 {
                break;
            }
        }
    } else if let Some(arr) = v.get("facts").and_then(|x| x.as_array()) {
        for f in arr {
            if let Some(s) = f.as_str() {
                let content = redact(s);
                if content.split_whitespace().count() >= 3 && content.chars().count() <= 280 {
                    out.push(ExtractedMemory {
                        kind: MemoryKind::Fact,
                        content,
                        error_signature: String::new(),
                    });
                    if out.len() >= 4 {
                        break;
                    }
                }
            }
        }
    }
    out
}

pub fn consolidate_batch_with_llm(
    store: &Mutex<MemoryStore>,
    llm: &Llm,
    model: &str,
    cache_dir: &std::path::Path,
) -> Result<ConsolidationStats> {
    consolidate_batch_with(
        store,
        |ev| {
            let prompt = format!(
                "User input:\n{}\n\nAssistant output:\n{}",
                redact(&ev.user_input),
                redact(&ev.assistant_output)
            );
            let json = llm.chat_json(model, CONSOLIDATION_SYSTEM, &prompt, None, 220)?;
            Ok(parse_extracted_memories(&json))
        },
        |text| embedder::embed_passage(text, cache_dir),
    )
}

/// Core consolidation pipeline parameterized over extractor & embedder for deterministic testing.
pub fn consolidate_batch_with<E, F>(
    store: &Mutex<MemoryStore>,
    mut extract: E,
    mut embed: F,
) -> Result<ConsolidationStats>
where
    E: FnMut(&RawEvent) -> Result<Vec<ExtractedMemory>>,
    F: FnMut(&str) -> Option<Vec<f32>>,
{
    let pending = {
        let s = store.lock().unwrap();
        s.fetch_unprocessed_events(BATCH_LIMIT)?
    };
    let mut stats = ConsolidationStats {
        fetched: pending.len(),
        ..Default::default()
    };
    if pending.is_empty() {
        return Ok(stats);
    }

    let mut to_mark = Vec::new();
    for ev in &pending {
        if !is_high_signal_event(ev) {
            stats.skipped_low_signal += 1;
            to_mark.push(ev.id);
            continue;
        }

        let items = match extract(ev) {
            Ok(items) => items,
            Err(e) => {
                // Transient Ollama error (e.g. engine stopped): stop early instead of timing out on every event.
                let msg = format!("{e:#}");
                if msg.contains("isn't running at") || msg.contains("Connect") || msg.contains("timed out") {
                    break;
                }
                continue;
            }
        };

        for item in items {
            let emb = embed(&item.content);
            let s = store.lock().unwrap();
            if let Some(dup_id) = s.find_near_duplicate(
                item.kind,
                &item.content,
                emb.as_deref(),
                NEAR_DUP_MAX_COSINE_DIST,
            )? {
                s.bump_success(dup_id, PROMOTE_SUCCESS_THRESHOLD)?;
                stats.deduplicated += 1;
            } else {
                s.insert_memory(
                    item.kind,
                    &item.content,
                    &item.error_signature,
                    MemoryStatus::Quarantine,
                    emb.as_deref(),
                )?;
                stats.extracted += 1;
            }
        }
        // Mark each processed event immediately so partial batch progress isn't lost.
        {
            let s = store.lock().unwrap();
            s.mark_events_processed(&[ev.id])?;
            stats.marked_processed += 1;
        }
    }

    if !to_mark.is_empty() {
        let s = store.lock().unwrap();
        s.mark_events_processed(&to_mark)?;
        stats.marked_processed += to_mark.len();
    }

    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::store::EMBEDDING_DIMS;

    fn unit_vec(axis: usize) -> Vec<f32> {
        let mut v = vec![0.0f32; EMBEDDING_DIMS];
        v[axis % EMBEDDING_DIMS] = 1.0;
        v
    }

    #[test]
    fn heuristic_triage_skips_low_signal_and_sensitive() {
        let trivial = RawEvent {
            id: 1,
            created_at: 0,
            user_input: "ok".into(),
            assistant_output: "done".into(),
            processed: false,
        };
        assert!(!is_high_signal_event(&trivial));

        let sensitive = RawEvent {
            id: 2,
            created_at: 0,
            user_input: "HDFC NetBanking login password OTP 482913".into(),
            assistant_output: "Cannot help with OTP".into(),
            processed: false,
        };
        assert!(!is_high_signal_event(&sensitive));

        let useful = RawEvent {
            id: 3,
            created_at: 0,
            user_input: "cargo build failed with error[E0433]".into(),
            assistant_output: "Run cargo check after adding the dependency".into(),
            processed: false,
        };
        assert!(is_high_signal_event(&useful));
    }

    #[test]
    fn consolidator_quarantines_new_and_promotes_near_duplicates() {
        let store = Mutex::new(MemoryStore::open_in_memory().unwrap());
        {
            let s = store.lock().unwrap();
            s.insert_raw_event("ok", "sure").unwrap(); // skipped low-signal
            s.insert_raw_event(
                "cargo build failed with error LNK1181",
                "Install MSVC build tools to fix LNK1181",
            )
            .unwrap();
            s.insert_raw_event(
                "another LNK1181 build failure in cargo",
                "Install MSVC build tools",
            )
            .unwrap();
        }

        let stats = consolidate_batch_with(
            &store,
            |_ev| {
                Ok(vec![ExtractedMemory {
                    kind: MemoryKind::Fix,
                    content: "Install MSVC build tools to fix LNK1181".into(),
                    error_signature: "LNK1181".into(),
                }])
            },
            |_| Some(unit_vec(0)),
        )
        .unwrap();

        assert_eq!(stats.fetched, 3);
        assert_eq!(stats.skipped_low_signal, 1);
        assert_eq!(stats.extracted, 1);
        assert_eq!(stats.deduplicated, 1);
        assert_eq!(stats.marked_processed, 3);

        let s = store.lock().unwrap();
        assert_eq!(s.count_unprocessed_raw_events(), 0);
        let mems = s.list_memories("", None, 10).unwrap();
        assert_eq!(mems.len(), 1);
        assert_eq!(mems[0].success_count, 2);
        assert_eq!(mems[0].status, MemoryStatus::Active);
    }

    #[test]
    fn parse_json_extracts_valid_items() {
        let v = serde_json::json!({
            "items": [
                {"kind": "fix", "content": "Run cargo clean when linker cache breaks", "error_signature": "LNK1181"},
                {"kind": "preference", "content": "User prefers concise PowerShell one-liners", "error_signature": ""},
                {"kind": "fact", "content": "ok", "error_signature": ""}
            ]
        });
        let items = parse_extracted_memories(&v);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].kind, MemoryKind::Fix);
        assert_eq!(items[0].error_signature, "LNK1181");
        assert_eq!(items[1].kind, MemoryKind::Preference);
    }
}
