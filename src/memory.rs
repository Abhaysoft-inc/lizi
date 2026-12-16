//! Local memory: what Lizi saw and what you approved, so later answers are
//! more relevant. Stored in %APPDATA%\Lizi\memory.db (SQLite + FTS5).
//! Retrieval = keyword search (FTS5/BM25) + meaning search (local Ollama
//! embeddings, brute-force cosine), fused with reciprocal-rank fusion.
//! Writes happen on a background thread so they never slow down a reply.
//!
//! Design, after Mem0 (Chhikara et al. 2025), CRAG (Yan et al. 2024) and
//! "LLMs can be easily distracted by irrelevant context" (Shi et al. 2023):
//! - Approved replies are distilled into short FACTS in the background; the reply
//!   prompt only ever sees facts, never earlier replies (models copy those).
//! - A memory is used only if its meaning is close to the *current* message
//!   (relevance gate); being from the same chat is not evidence of relevance.
//! - Old snapshots of the window on screen are never recalled: the screen is newer.
//! - A new fact that restates an old one replaces it (newest wins).

use crate::settings;
use anyhow::Result;
use regex::Regex;
use rusqlite::{params, Connection};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

pub const MAX_ITEMS: i64 = 5000;
const MAX_TEXT: usize = 700;
/// A memory must be at least this close in meaning to the current message.
const MIN_COSINE: f32 = 0.55;
/// A new fact this close to an old one replaces it.
const SAME_FACT_COSINE: f32 = 0.9;

/// Kinds of memory.
pub mod kind {
    /// A screen Lizi read (app, title, summary, excerpt).
    pub const SCREEN: &str = "screen";
    /// Latest snapshot of a chat (one per chat title).
    pub const CHAT: &str = "chat";
    /// A reply you approved: their message → your reply.
    pub const REPLY: &str = "reply";
    /// A terminal error → the command you approved.
    pub const FIX: &str = "fix";
    /// A task you approved: request → steps.
    pub const TASK: &str = "task";
    /// A short lasting fact distilled from an approved exchange (plans, names, dates…).
    pub const FACT: &str = "fact";

    /// What each task may see. Replies see facts only: showing a model its own earlier
    /// reply to the same person makes it copy that reply.
    pub const FOR_REPLY: &[&str] = &[FACT];
    pub const FOR_TERMINAL: &[&str] = &[FIX, FACT];
    pub const FOR_OTHER: &[&str] = &[FACT, TASK, FIX, SCREEN, CHAT];
}

pub fn path() -> PathBuf {
    settings::path().with_file_name("memory.db")
}

struct Store {
    conn: Connection,
    /// id → embedding, kept in RAM for fast cosine search.
    vectors: HashMap<i64, Vec<f32>>,
    loaded_count: i64,
}

fn open() -> Result<Store> {
    let p = path();
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    let conn = Connection::open(p)?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE IF NOT EXISTS mem(
             id INTEGER PRIMARY KEY, ts INTEGER NOT NULL, kind TEXT NOT NULL,
             app TEXT NOT NULL, title TEXT NOT NULL, text TEXT NOT NULL,
             hash TEXT NOT NULL UNIQUE, emb BLOB);
         CREATE VIRTUAL TABLE IF NOT EXISTS mem_fts USING fts5(
             text, title, content='mem', content_rowid='id');
         CREATE TRIGGER IF NOT EXISTS mem_ai AFTER INSERT ON mem BEGIN
             INSERT INTO mem_fts(rowid, text, title) VALUES (new.id, new.text, new.title); END;
         CREATE TRIGGER IF NOT EXISTS mem_ad AFTER DELETE ON mem BEGIN
             INSERT INTO mem_fts(mem_fts, rowid, text, title) VALUES ('delete', old.id, old.text, old.title); END;",
    )?;
    let mut s = Store { conn, vectors: HashMap::new(), loaded_count: -1 };
    s.reload_vectors()?;
    Ok(s)
}

impl Store {
    fn count(&self) -> i64 {
        self.conn.query_row("SELECT COUNT(*) FROM mem", [], |r| r.get(0)).unwrap_or(0)
    }

    fn reload_vectors(&mut self) -> Result<()> {
        let mut st = self.conn.prepare("SELECT id, emb FROM mem WHERE emb IS NOT NULL")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?)))?;
        self.vectors = rows.flatten().map(|(id, b)| (id, from_blob(&b))).collect();
        self.loaded_count = self.count();
        Ok(())
    }
}

fn store() -> Option<&'static Mutex<Store>> {
    static S: OnceLock<Option<Mutex<Store>>> = OnceLock::new();
    S.get_or_init(|| match open() {
        Ok(s) => Some(Mutex::new(s)),
        Err(e) => {
            eprintln!("memory disabled: {e:#}");
            None
        }
    })
    .as_ref()
}

fn enabled() -> bool {
    settings::get().memory_enabled
}

// ---------- privacy ----------

fn number_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    // OTPs, phone / card / account numbers.
    R.get_or_init(|| Regex::new(r"\d[\d \-]{4,}\d").unwrap())
}

/// Windows that are never remembered.
pub fn is_sensitive(app: &str, title: &str) -> bool {
    let s = format!("{app} {title}").to_lowercase();
    [
        "password", "bitwarden", "1password", "keepass", "lastpass", "dashlane", "bank", "netbanking",
        "paytm", "phonepe", "gpay", "google pay", "upi", "incognito", "inprivate", "private browsing",
        "otp", "login", "sign in",
    ]
    .iter()
    .any(|k| s.contains(k))
}

pub fn redact(text: &str) -> String {
    let t = number_re().replace_all(text, "[number]");
    let t: String = t.split_whitespace().collect::<Vec<_>>().join(" ");
    t.chars().take(MAX_TEXT).collect()
}

// ---------- embeddings (local Ollama) ----------

fn embed(text: &str, query: bool, timeout_ms: u64) -> Option<Vec<f32>> {
    let model = settings::get().embed_model;
    if model.trim().is_empty() {
        return None;
    }
    // nomic-embed-text expects task prefixes; harmless for other models.
    let prefix = if query { "search_query: " } else { "search_document: " };
    crate::llm::embed(&model, &format!("{prefix}{text}"), timeout_ms).map(normalize)
}

/// Loads the embedding model into memory so the first recall is fast.
pub fn warm_up() {
    if enabled() {
        let _ = embed("warm up", true, 60_000);
    }
}

fn normalize(mut v: Vec<f32>) -> Vec<f32> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
    v.iter_mut().for_each(|x| *x /= n);
    v
}

fn to_blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn from_blob(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn hash_of(parts: &[&str]) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut h);
    format!("{:016x}", h.finish())
}

// ---------- write ----------

/// Saves a memory in the background. `unique_per_title`: replace the previous
/// memory of this kind for the same window title (used for chat snapshots).
pub fn remember(kind: &'static str, app: &str, title: &str, text: &str, unique_per_title: bool) {
    if !enabled() || is_sensitive(app, title) {
        return;
    }
    let text = redact(text);
    if text.split_whitespace().count() < 3 {
        return;
    }
    let (app, title) = (app.to_string(), redact(title));
    std::thread::spawn(move || {
        let emb = embed(&text, false, 10_000);
        let Some(st) = store() else { return };
        let mut s = st.lock().unwrap();
        let hash = hash_of(&[kind, &title, &text]);
        if kind == kind::FACT {
            if let Some(e) = &emb {
                // Same fact said again (maybe updated): drop the old copy, keep the new one.
                let fact_ids: Vec<i64> = s
                    .conn
                    .prepare("SELECT id FROM mem WHERE kind=?1")
                    .and_then(|mut q| q.query_map(params![kind::FACT], |r| r.get(0))?.collect())
                    .unwrap_or_default();
                let stale = restated_facts(&fact_ids, &s.vectors, e);
                for id in stale {
                    let _ = s.conn.execute("DELETE FROM mem WHERE id=?1", params![id]);
                    s.vectors.remove(&id);
                }
            }
        }
        if unique_per_title {
            let ids: Vec<i64> = s
                .conn
                .prepare("SELECT id FROM mem WHERE kind=?1 AND title=?2")
                .and_then(|mut q| q.query_map(params![kind, title], |r| r.get(0))?.collect())
                .unwrap_or_default();
            for id in ids {
                let _ = s.conn.execute("DELETE FROM mem WHERE id=?1", params![id]);
                s.vectors.remove(&id);
            }
        }
        let ok = s.conn.execute(
            "INSERT OR IGNORE INTO mem(ts, kind, app, title, text, hash, emb) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![chrono::Utc::now().timestamp(), kind, app, title, text, hash, emb.as_ref().map(|e| to_blob(e))],
        );
        if let (Ok(1), Some(e)) = (ok, emb) {
            let id = s.conn.last_insert_rowid();
            s.vectors.insert(id, e);
        }
        // Keep the newest MAX_ITEMS.
        let _ = s.conn.execute(
            "DELETE FROM mem WHERE id IN (SELECT id FROM mem ORDER BY ts DESC LIMIT -1 OFFSET ?1)",
            params![MAX_ITEMS],
        );
        s.loaded_count = s.count();
    });
}

/// Old facts that a new fact (embedding `e`) restates: they get replaced.
fn restated_facts(fact_ids: &[i64], vectors: &HashMap<i64, Vec<f32>>, e: &[f32]) -> Vec<i64> {
    fact_ids.iter().copied().filter(|id| vectors.get(id).is_some_and(|v| dot(v, e) >= SAME_FACT_COSINE)).collect()
}

/// Mem0-style extraction: after you approve a reply, ask the local model (in the
/// background, never on the reply path) for the lasting facts in that exchange and
/// store each one as a FACT. Small talk yields nothing.
pub fn learn_facts(app: &str, title: &str, exchange: &str) {
    if !enabled() || is_sensitive(app, title) {
        return;
    }
    let (app, title, exchange) = (app.to_string(), title.to_string(), redact(exchange));
    std::thread::spawn(move || {
        let llm = crate::llm::Llm::new();
        let user = format!("Chat: {title}\n{exchange}");
        let Ok(v) = llm.chat_json(&crate::config::text_model(), crate::prompts::FACTS, &user, None, 120) else { return };
        for f in parse_facts(&v) {
            remember(kind::FACT, &app, &title, &f, false);
        }
    });
}

/// `{"facts": ["…", …]}` → at most 3 short, non-empty facts.
pub fn parse_facts(v: &serde_json::Value) -> Vec<String> {
    v["facts"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|f| f.as_str())
                .map(|f| f.trim().to_string())
                .filter(|f| f.split_whitespace().count() >= 3 && f.chars().count() <= 200)
                .take(3)
                .collect()
        })
        .unwrap_or_default()
}

// ---------- read ----------

#[derive(Clone, Debug)]
pub struct Recall {
    pub items: Vec<String>,
    pub ms: f64,
}

impl Recall {
    /// Text block for the prompt, or None if nothing relevant.
    pub fn prompt_block(&self) -> Option<String> {
        (!self.items.is_empty()).then(|| {
            format!(
                "Background facts from memory. Use them only if they matter for the CURRENT message; they may be out of date; never copy their wording:\n{}",
                self.items.iter().map(|i| format!("- {i}")).collect::<Vec<_>>().join("\n")
            )
        })
    }
}

/// FTS5 query: OR of the distinct meaningful words.
pub fn fts_query(q: &str) -> Option<String> {
    let mut words: Vec<String> = q
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3 && !w.chars().all(|c| c.is_ascii_digit()))
        .map(|w| w.to_lowercase())
        .collect();
    words.sort();
    words.dedup();
    words.truncate(16);
    (!words.is_empty()).then(|| words.iter().map(|w| format!("\"{w}\"")).collect::<Vec<_>>().join(" OR "))
}

/// Top `k` memories of the given `kinds` relevant to `query`. `title` is the window
/// on screen now: its own old snapshots are skipped (the live screen is newer).
pub fn recall(query: &str, title: &str, k: usize, kinds: &[&str]) -> Recall {
    let t0 = std::time::Instant::now();
    let empty = |t0: std::time::Instant| Recall { items: vec![], ms: t0.elapsed().as_secs_f64() * 1000.0 };
    if !enabled() || query.trim().is_empty() {
        return empty(t0);
    }
    let Some(st) = store() else { return empty(t0) };

    // Query embedding first (no lock held): short timeout keeps replies fast.
    let qv = embed(query, true, 250);

    let mut s = st.lock().unwrap();
    if s.count() != s.loaded_count {
        let _ = s.reload_vectors(); // the Dashboard cleared or another process wrote
    }

    // Rank lists: keyword (BM25) and meaning (cosine).
    let mut kw: Vec<i64> = vec![];
    if let Some(fq) = fts_query(query) {
        if let Ok(mut q) = s.conn.prepare("SELECT rowid FROM mem_fts WHERE mem_fts MATCH ?1 ORDER BY bm25(mem_fts) LIMIT 30") {
            kw = q.query_map(params![fq], |r| r.get(0)).map(|r| r.flatten().collect()).unwrap_or_default();
        }
    }
    let mut sem: Vec<(i64, f32)> = vec![];
    if let Some(qv) = &qv {
        sem = s.vectors.iter().map(|(id, v)| (*id, dot(qv, v))).collect();
        sem.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
        sem.truncate(30);
    }

    // Reciprocal-rank fusion.
    let mut score: HashMap<i64, f32> = HashMap::new();
    for (rank, id) in kw.iter().enumerate() {
        *score.entry(*id).or_default() += 1.0 / (60.0 + rank as f32);
    }
    for (rank, (id, cos)) in sem.iter().enumerate() {
        if *cos >= MIN_COSINE {
            *score.entry(*id).or_default() += 1.0 / (60.0 + rank as f32);
        }
    }
    // Relevance gate: with meaning search available, a keyword hit alone is not enough
    // (it matches names and common words); the memory must also be close in meaning.
    if qv.is_some() {
        let close: std::collections::HashSet<i64> = sem.iter().filter(|(_, c)| *c >= MIN_COSINE).map(|(id, _)| *id).collect();
        score.retain(|id, _| close.contains(id) || !s.vectors.contains_key(id));
    }
    let mut ranked: Vec<(i64, f32)> = score.into_iter().collect();
    ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());

    let now = chrono::Utc::now().timestamp();
    let mut out: Vec<(f32, String)> = vec![];
    for (id, sc) in ranked.into_iter().take(k * 3) {
        let row = s.conn.query_row(
            "SELECT kind, title, text, ts FROM mem WHERE id=?1",
            params![id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?)),
        );
        let Ok((kind, t, text, ts)) = row else { continue };
        if !kinds.contains(&kind.as_str()) {
            continue;
        }
        // Old snapshots of the window that is on screen right now only mislead: the
        // live screen is newer, and a small model would repeat the stale content.
        if t == title && (kind == kind::SCREEN || kind == kind::CHAT) {
            continue;
        }
        let mut sc = sc;
        if kind == kind::FACT || kind == kind::FIX {
            sc *= 1.3; // distilled / approved knowledge
        }
        let age_days = ((now - ts).max(0) as f32) / 86_400.0;
        sc *= 1.0 + 0.5 * (-age_days / 7.0).exp(); // recent first
        let ago = if age_days < 1.0 { "today".to_string() } else { format!("{:.0}d ago", age_days) };
        let short: String = text.chars().take(260).collect();
        out.push((sc, format!("[{kind}, {ago}, {t}] {short}")));
    }
    out.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
    Recall { items: out.into_iter().take(k).map(|(_, s)| s).collect(), ms: t0.elapsed().as_secs_f64() * 1000.0 }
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

/// Newest first; `filter` matches text, title or app (case-insensitive).
pub fn list(filter: &str, kind: Option<&str>, limit: usize) -> Vec<Item> {
    let Some(st) = store() else { return vec![] };
    let s = st.lock().unwrap();
    let like = format!("%{}%", filter.trim());
    let sql = "SELECT id, ts, kind, app, title, text FROM mem
               WHERE (text LIKE ?1 OR title LIKE ?1 OR app LIKE ?1) AND (?2 = '' OR kind = ?2)
               ORDER BY ts DESC LIMIT ?3";
    let Ok(mut q) = s.conn.prepare(sql) else { return vec![] };
    q.query_map(params![like, kind.unwrap_or(""), limit as i64], |r| {
        Ok(Item { id: r.get(0)?, ts: r.get(1)?, kind: r.get(2)?, app: r.get(3)?, title: r.get(4)?, text: r.get(5)? })
    })
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
}

pub fn delete(id: i64) -> Result<()> {
    if let Some(st) = store() {
        let mut s = st.lock().unwrap();
        s.conn.execute("DELETE FROM mem WHERE id=?1", params![id])?;
        s.vectors.remove(&id);
        s.loaded_count = s.count();
    }
    Ok(())
}

pub fn count() -> i64 {
    store().map(|s| s.lock().unwrap().count()).unwrap_or(0)
}

pub fn clear() -> Result<()> {
    if let Some(st) = store() {
        let mut s = st.lock().unwrap();
        s.conn.execute_batch("DELETE FROM mem; INSERT INTO mem_fts(mem_fts) VALUES('rebuild'); VACUUM;")?;
        s.vectors.clear();
        s.loaded_count = 0;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy_and_query() {
        assert_eq!(redact("Your OTP is 482913, call 98765 43210"), "Your OTP is [number], call [number]");
        assert!(is_sensitive("chrome.exe", "HDFC NetBanking - Chrome"));
        assert!(!is_sensitive("whatsapp.root.exe", "hakathon"));
        assert_eq!(fts_query("Install ollama, then run it!").unwrap(), "\"install\" OR \"ollama\" OR \"run\" OR \"then\"");
        assert!(fts_query("ok 12").is_none());
        let v = normalize(vec![3.0, 4.0]);
        assert!((dot(&v, &v) - 1.0).abs() < 1e-5);
        assert_eq!(from_blob(&to_blob(&v)), v);
    }

    #[test]
    fn sqlite_fts_roundtrip() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE mem(id INTEGER PRIMARY KEY, text TEXT, title TEXT);
             CREATE VIRTUAL TABLE mem_fts USING fts5(text, title, content='mem', content_rowid='id');
             CREATE TRIGGER mem_ai AFTER INSERT ON mem BEGIN
               INSERT INTO mem_fts(rowid, text, title) VALUES (new.id, new.text, new.title); END;
             INSERT INTO mem(text, title) VALUES ('they asked about the hackathon demo time', 'hakathon');
             INSERT INTO mem(text, title) VALUES ('pip install requests fixed the error', 'PowerShell');",
        )
        .unwrap();
        let q = fts_query("when is the demo?").unwrap();
        let id: i64 = c
            .query_row("SELECT rowid FROM mem_fts WHERE mem_fts MATCH ?1 ORDER BY bm25(mem_fts)", params![q], |r| r.get(0))
            .unwrap();
        assert_eq!(id, 1);
    }
}

#[cfg(test)]
mod e2e {
    use super::*;

    fn wait_for_count(n: i64) {
        let t = std::time::Instant::now();
        while count() < n && t.elapsed() < std::time::Duration::from_secs(30) {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert_eq!(count(), n, "memories were not written in time");
    }

    /// remember → recall through the real store (keyword search only: no Ollama in tests).
    #[test]
    fn remember_then_recall() {
        let dir = std::env::temp_dir().join(format!("drishti-mem-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("APPDATA", &dir);
        let mut cfg = crate::settings::Settings::default();
        cfg.memory_enabled = true;
        cfg.voice_tuned = true;
        cfg.embed_model.clear();
        crate::settings::save(&cfg).unwrap();
        crate::settings::reload();
        assert!(path().starts_with(&dir));
        remember(kind::REPLY, "whatsapp.root.exe", "hakathon",
            "They said: when is the demo? | I replied: Demo is at 6 pm in Lab 3, bring the laptop", false);
        remember(kind::SCREEN, "chrome.exe", "Recipes",
            "Suggestion | paneer butter masala recipe | seen: ingredients list", false);
        remember(kind::REPLY, "whatsapp.root.exe", "Bank OTP", "They said: share OTP 123456 | I replied: no", false);
        // An old look at the same window: must not come back (the live screen is newer).
        remember(kind::SCREEN, "whatsapp.root.exe", "hakathon",
            "Reply | demo talk | seen: old demo messages from this morning", false);
        // Writes are background threads that first try the embedding model. With no
        // Ollama running, Windows takes ~2 s to refuse a localhost connection (Linux is
        // instant), so wait for the rows instead of sleeping a fixed time.
        wait_for_count(3);
        let r = recall("bhai demo kab hai", "hakathon", 3, &[kind::REPLY, kind::SCREEN, kind::FACT]);
        assert!(!r.items.is_empty(), "nothing recalled");
        assert!(r.items[0].contains("Lab 3"), "{:?}", r.items);
        assert!(!r.items.iter().any(|i| i.contains("paneer")));
        assert!(!r.items.iter().any(|i| i.contains("old demo messages")), "stale same-window snapshot recalled");
        assert!(!r.items.iter().any(|i| i.contains("OTP")), "sensitive window stored");
        assert!(r.ms < 600.0);
        // A reply never sees earlier replies (models copy them), only facts.
        remember(kind::FACT, "whatsapp.root.exe", "hakathon", "The demo is in Lab 3 at 6 pm on Friday", false);
        wait_for_count(4);
        let rr = recall("bhai demo kab hai", "hakathon", 4, kind::FOR_REPLY);
        assert!(rr.items.iter().all(|i| i.starts_with("[fact")), "reply saw non-facts: {:?}", rr.items);
        assert!(rr.items.iter().any(|i| i.contains("Friday")), "{:?}", rr.items);
        println!("recall {:.1} ms -> {:?}", r.ms, r.items);
        let all = list("", None, 50);
        assert_eq!(all.len(), 4); // the OTP window was never stored
        assert_eq!(list("Lab 3", Some(kind::REPLY), 10).len(), 1);
        delete(all[0].id).unwrap();
        assert_eq!(count(), 3);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod facts {
    use super::*;

    #[test]
    fn parse_and_restate() {
        let v = serde_json::json!({"facts": ["Ishaan is building the website", "ok", "  Demo moved to 7 pm in Lab 3  ", "a", "b c d", "e f g"]});
        assert_eq!(parse_facts(&v), vec!["Ishaan is building the website", "Demo moved to 7 pm in Lab 3", "b c d"]);
        assert!(parse_facts(&serde_json::json!({"facts": []})).is_empty());
        assert!(parse_facts(&serde_json::json!({"nope": 1})).is_empty());

        // Old fact restated (near-identical meaning) → replaced; unrelated fact kept.
        let mut vecs = HashMap::new();
        vecs.insert(1, normalize(vec![1.0, 0.0, 0.0]));
        vecs.insert(2, normalize(vec![0.0, 1.0, 0.0]));
        let new = normalize(vec![0.98, 0.05, 0.0]);
        assert_eq!(restated_facts(&[1, 2], &vecs, &new), vec![1]);
    }
}
