//! Hybrid memory retriever: fast heuristic gate + FTS5 BM25 + sqlite-vec KNN + RRF fusion.

use crate::memory::store::{MemoryKind, MemoryRecord, MemoryStatus, MemoryStore};
use anyhow::Result;
use std::collections::HashMap;

pub const DEFAULT_MAX_ITEMS: usize = 5;
pub const DEFAULT_MAX_TOKENS: usize = 300;
pub const DEFAULT_RRF_K: f32 = 60.0;
/// `sqlite-vec` cosine distance is `1.0 - cosine_similarity`.
pub const DEFAULT_MAX_VEC_DISTANCE: f32 = 0.75;

#[derive(Clone, Debug)]
pub struct RetrieveOptions {
    pub max_items: usize,
    pub max_tokens: usize,
    pub candidate_limit: usize,
    pub rrf_k: f32,
    pub max_vec_distance: f32,
    pub kinds: Option<Vec<MemoryKind>>,
}

impl Default for RetrieveOptions {
    fn default() -> Self {
        Self {
            max_items: DEFAULT_MAX_ITEMS,
            max_tokens: DEFAULT_MAX_TOKENS,
            candidate_limit: 20,
            rrf_k: DEFAULT_RRF_K,
            max_vec_distance: DEFAULT_MAX_VEC_DISTANCE,
            kinds: None,
        }
    }
}

/// Fast zero-allocation heuristic gate: skips retrieval on trivial messages
/// (< 4 words with no error codes, flags, or file paths).
pub fn should_skip_retrieval(query: &str) -> bool {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return true;
    }
    if has_error_code_or_path(trimmed) {
        return false;
    }
    let word_count = trimmed.split_whitespace().count();
    word_count < 4
}

fn has_error_code_or_path(s: &str) -> bool {
    // Path / namespace / flag / extension markers.
    if s.contains('\\')
        || s.contains('/')
        || s.contains("::")
        || s.contains("0x")
        || s.contains("--")
    {
        return true;
    }
    for token in s.split_whitespace() {
        let clean = token.trim_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '.' && c != ':');
        if clean.is_empty() {
            continue;
        }
        // File extensions like main.rs, Cargo.toml, app.py, foo.ts
        if let Some((stem, ext)) = clean.rsplit_once('.') {
            if !stem.is_empty()
                && (1..=5).contains(&ext.len())
                && ext.chars().all(|c| c.is_ascii_alphanumeric())
            {
                return true;
            }
        }
        // Error prefixes / codes: ERR_..., E0433, HTTP_500, Status404, etc.
        let has_alpha = clean.chars().any(|c| c.is_ascii_alphabetic());
        let has_digit = clean.chars().any(|c| c.is_ascii_digit());
        if (has_alpha && has_digit && clean.len() >= 3) || clean.starts_with("ERR_") {
            return true;
        }
        let low = clean.to_ascii_lowercase();
        if matches!(
            low.as_str(),
            "error" | "panic" | "exception" | "traceback" | "failed" | "stderr" | "exit"
        ) {
            return true;
        }
    }
    false
}

/// Builds an FTS5 `MATCH` query from raw text using sanitized OR-joined terms.
pub fn build_fts5_query(query: &str) -> Option<String> {
    let mut terms: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .map(|w| w.trim().to_ascii_lowercase())
        .filter(|w| w.chars().count() >= 2 && !w.chars().all(|c| c.is_ascii_digit()))
        .collect();
    terms.sort();
    terms.dedup();
    terms.truncate(16);
    if terms.is_empty() {
        None
    } else {
        Some(
            terms
                .into_iter()
                .map(|t| format!("\"{t}\""))
                .collect::<Vec<_>>()
                .join(" OR "),
        )
    }
}

/// Reciprocal Rank Fusion over two ranked ID lists.
/// Returns `(id, rrf_score)` sorted descending by score (and ascending by ID on ties).
pub fn merge_rrf(fts_ids: &[i64], vec_ids: &[i64], rrf_k: f32) -> Vec<(i64, f32)> {
    let k = rrf_k.max(1.0);
    let mut scores: HashMap<i64, f32> = HashMap::new();
    for (rank, &id) in fts_ids.iter().enumerate() {
        *scores.entry(id).or_default() += 1.0 / (k + (rank as f32) + 1.0);
    }
    for (rank, &id) in vec_ids.iter().enumerate() {
        *scores.entry(id).or_default() += 1.0 / (k + (rank as f32) + 1.0);
    }
    let mut merged: Vec<(i64, f32)> = scores.into_iter().collect();
    merged.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.cmp(&b.0))
    });
    merged
}

/// Estimates tokens conservatively (~4 characters per token).
pub fn estimate_tokens(text: &str) -> usize {
    (text.chars().count() + 3) / 4
}

/// Runs hybrid FTS5 BM25 + `sqlite-vec` KNN retrieval with RRF fusion,
/// enforcing `status = 'active'`, `max_items`, and `max_tokens`, and updates `last_used_at`.
pub fn retrieve(
    store: &MemoryStore,
    query: &str,
    query_embedding: Option<&[f32]>,
    opts: &RetrieveOptions,
) -> Result<Vec<MemoryRecord>> {
    if should_skip_retrieval(query) || opts.max_items == 0 || opts.max_tokens == 0 {
        return Ok(Vec::new());
    }

    let kinds_slice = opts.kinds.as_deref();

    let fts_ids: Vec<i64> = match build_fts5_query(query) {
        Some(fq) => store
            .fts_search_active(&fq, kinds_slice, opts.candidate_limit)?
            .into_iter()
            .map(|(id, _)| id)
            .collect(),
        None => Vec::new(),
    };

    let vec_ids: Vec<i64> = match query_embedding {
        Some(emb) => store
            .vec_search_active(emb, kinds_slice, opts.candidate_limit)?
            .into_iter()
            .filter(|(_, dist)| *dist <= opts.max_vec_distance)
            .map(|(id, _)| id)
            .collect(),
        None => Vec::new(),
    };

    let fused = merge_rrf(&fts_ids, &vec_ids, opts.rrf_k);
    if fused.is_empty() {
        return Ok(Vec::new());
    }

    let candidate_ids: Vec<i64> = fused
        .into_iter()
        .take(opts.max_items.saturating_mul(2).max(opts.max_items))
        .map(|(id, _)| id)
        .collect();
    let records = store.get_memories_by_ids(&candidate_ids)?;

    let mut selected = Vec::new();
    let mut used_tokens = 0usize;
    for rec in records {
        if rec.status != MemoryStatus::Active {
            continue;
        }
        let cost = estimate_tokens(&rec.content)
            + if rec.error_signature.is_empty() {
                0
            } else {
                estimate_tokens(&rec.error_signature)
            }
            + 4;
        if !selected.is_empty() && used_tokens + cost > opts.max_tokens {
            continue;
        }
        if selected.is_empty() && cost > opts.max_tokens {
            // Still skip if a single giant record would blow past budget by >2x.
            if cost > opts.max_tokens * 2 {
                continue;
            }
        }
        used_tokens += cost;
        selected.push(rec);
        if selected.len() >= opts.max_items {
            break;
        }
    }

    if !selected.is_empty() {
        let hit_ids: Vec<i64> = selected.iter().map(|r| r.id).collect();
        store.touch_used(&hit_ids)?;
    }

    Ok(selected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::store::EMBEDDING_DIMS;

    fn make_vec(weights: &[(usize, f32)]) -> Vec<f32> {
        let mut v = vec![0.0f32; EMBEDDING_DIMS];
        for &(idx, w) in weights {
            v[idx % EMBEDDING_DIMS] = w;
        }
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
        for x in &mut v {
            *x /= norm;
        }
        v
    }

    #[test]
    fn heuristic_gate_skips_trivial_but_keeps_errors_and_paths() {
        assert!(should_skip_retrieval(""));
        assert!(should_skip_retrieval("ok"));
        assert!(should_skip_retrieval("sounds good bro"));
        assert!(!should_skip_retrieval("fix E0433"));
        assert!(!should_skip_retrieval("check src/main.rs"));
        assert!(!should_skip_retrieval("cargo build failed on windows"));
    }

    #[test]
    fn fts5_and_sqlite_vec_rrf_fusion() {
        let store = MemoryStore::open_in_memory().unwrap();

        // Memory 1: matches BOTH FTS5 ("sqlite", "linker") and vector (axis 0 strong) -> should rank #1 via RRF!
        let m1 = store
            .insert_memory(
                MemoryKind::Fix,
                "Install MSVC C++ build tools to resolve sqlite linker failure",
                "LNK1181",
                MemoryStatus::Active,
                Some(&make_vec(&[(0, 0.95), (1, 0.30)])),
            )
            .unwrap();

        // Memory 2: matches vector strongly (axis 0) but does NOT contain keyword "LNK1181" or "sqlite".
        let m2 = store
            .insert_memory(
                MemoryKind::Fix,
                "Ensure Visual Studio Desktop development workload is enabled",
                "MSVC_MISSING",
                MemoryStatus::Active,
                Some(&make_vec(&[(0, 0.99), (1, 0.10)])),
            )
            .unwrap();

        // Memory 3: matches FTS5 ("sqlite") but orthogonal vector (axis 10) -> lower RRF than m1.
        let m3 = store
            .insert_memory(
                MemoryKind::Fact,
                "App stores sqlite database inside AppData Lizi directory",
                "",
                MemoryStatus::Active,
                Some(&make_vec(&[(10, 1.0)])),
            )
            .unwrap();

        // Memory 4: exact match on both, BUT status = quarantine -> MUST NEVER be returned!
        let m4_quarantine = store
            .insert_memory(
                MemoryKind::Fix,
                "sqlite LNK1181 quarantined hypothesis",
                "LNK1181",
                MemoryStatus::Quarantine,
                Some(&make_vec(&[(0, 1.0)])),
            )
            .unwrap();

        let query = "sqlite LNK1181 linker error";
        let q_vec = make_vec(&[(0, 0.96), (1, 0.28)]);
        let hits = retrieve(&store, query, Some(&q_vec), &RetrieveOptions::default()).unwrap();

        let ids: Vec<i64> = hits.iter().map(|h| h.id).collect();
        assert_eq!(ids[0], m1, "hybrid FTS5+vec match must rank first via RRF, got {ids:?}");
        assert!(ids.contains(&m2), "semantic hit m2 should be fused in: {ids:?}");
        assert!(ids.contains(&m3), "keyword hit m3 should be fused in: {ids:?}");
        assert!(!ids.contains(&m4_quarantine), "quarantine memory leaked into retrieval");

        // Verify last_used_at was updated for retrieved hits and untouched for quarantine.
        let refreshed = store.get_memories_by_ids(&[m1, m2, m3, m4_quarantine]).unwrap();
        assert!(refreshed[0].last_used_at.is_some());
        assert!(refreshed[1].last_used_at.is_some());
        assert!(refreshed[2].last_used_at.is_some());
        assert!(refreshed[3].last_used_at.is_none());
    }

    #[test]
    fn rrf_respects_token_cap_and_max_items() {
        let store = MemoryStore::open_in_memory().unwrap();
        let v = make_vec(&[(2, 1.0)]);
        for i in 0..8 {
            let content = format!("fix number {i}: {}", "word ".repeat(35)); // ~190 chars (~48 tokens) each
            store
                .insert_memory(MemoryKind::Fix, &content, "ERR_TEST", MemoryStatus::Active, Some(&v))
                .unwrap();
        }
        let opts = RetrieveOptions {
            max_items: 5,
            max_tokens: 150,
            ..Default::default()
        };
        let hits = retrieve(&store, "fix ERR_TEST word", Some(&v), &opts).unwrap();
        assert!((1..=3).contains(&hits.len()), "expected 1..=3 items under 150-token cap, got {}", hits.len());
    }

    #[test]
    fn hot_path_retrieve_and_log_under_30ms() {
        let store = MemoryStore::open_in_memory().unwrap();
        let v = make_vec(&[(0, 1.0)]);
        for i in 0..50 {
            store
                .insert_memory(
                    MemoryKind::Fix,
                    &format!("Resolve cargo error E0433 variant {i} by checking Cargo.toml"),
                    "E0433",
                    MemoryStatus::Active,
                    Some(&v),
                )
                .unwrap();
        }
        let t0 = std::time::Instant::now();
        let hits = retrieve(&store, "cargo E0433 missing crate", Some(&v), &RetrieveOptions::default()).unwrap();
        store.insert_raw_event("cargo E0433 missing crate", "add crate to Cargo.toml").unwrap();
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert!(!hits.is_empty());
        assert!(elapsed_ms < 30.0, "hot path took {elapsed_ms:.2} ms");
    }
}
