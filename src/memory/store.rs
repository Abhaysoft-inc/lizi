//! SQLite + FTS5 + sqlite-vec storage layer and `core_memory.yaml` loader.
//!
//! All data lives locally in `%APPDATA%\Lizi\memory.db` and `%APPDATA%\Lizi\core_memory.yaml`.

use anyhow::{anyhow, Context, Result};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Once;
use zerocopy::IntoBytes;

/// Embedding dimensionality for `EmbeddingModel::BGESmallENV15`.
pub const EMBEDDING_DIMS: usize = 384;

/// Default token budget for `core_memory.yaml` when rendered into the system prompt.
pub const CORE_MEMORY_MAX_TOKENS: usize = 400;

static SQLITE_VEC_INIT: Once = Once::new();

/// Registers `sqlite-vec` globally as an automatic SQLite extension once per process.
pub fn register_sqlite_vec() {
    SQLITE_VEC_INIT.call_once(|| unsafe {
        rusqlite::ffi::sqlite3_auto_extension(Some(std::mem::transmute::<
            *const (),
            unsafe extern "C" fn(
                *mut rusqlite::ffi::sqlite3,
                *mut *mut std::os::raw::c_char,
                *const rusqlite::ffi::sqlite3_api_routines,
            ) -> std::os::raw::c_int,
        >(sqlite_vec::sqlite3_vec_init as *const ())));
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryKind {
    Fix,
    Preference,
    Fact,
}

impl MemoryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fix => "fix",
            Self::Preference => "preference",
            Self::Fact => "fact",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "fix" => Some(Self::Fix),
            "preference" => Some(Self::Preference),
            "fact" => Some(Self::Fact),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryStatus {
    Quarantine,
    Active,
    Archived,
}

impl MemoryStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Quarantine => "quarantine",
            Self::Active => "active",
            Self::Archived => "archived",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "quarantine" => Some(Self::Quarantine),
            "active" => Some(Self::Active),
            "archived" => Some(Self::Archived),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawEvent {
    pub id: i64,
    pub created_at: i64,
    pub user_input: String,
    pub assistant_output: String,
    pub processed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryRecord {
    pub id: i64,
    pub kind: MemoryKind,
    pub content: String,
    pub error_signature: String,
    pub status: MemoryStatus,
    pub success_count: i64,
    pub last_used_at: Option<i64>,
    pub created_at: i64,
}

/// Human-editable static profile & environment preferences stored in `core_memory.yaml`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct CoreMemory {
    pub user_profile: UserProfile,
    pub environment: EnvironmentProfile,
    pub preferences: PreferenceProfile,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UserProfile {
    pub name: String,
    pub role: String,
    pub projects: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct EnvironmentProfile {
    pub os: String,
    pub shell: String,
    pub editor: String,
    pub tools: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PreferenceProfile {
    pub reply_style: String,
    pub coding_style: String,
    pub notes: Vec<String>,
}

impl Default for UserProfile {
    fn default() -> Self {
        Self {
            name: String::new(),
            role: String::new(),
            projects: Vec::new(),
        }
    }
}

impl Default for EnvironmentProfile {
    fn default() -> Self {
        Self {
            os: if cfg!(windows) { "Windows 11".into() } else { std::env::consts::OS.into() },
            shell: if cfg!(windows) { "PowerShell".into() } else { "bash".into() },
            editor: String::new(),
            tools: Vec::new(),
        }
    }
}

impl Default for PreferenceProfile {
    fn default() -> Self {
        Self {
            reply_style: "Concise, natural, match the conversation language".into(),
            coding_style: "Prefer safe, idiomatic commands with no placeholders".into(),
            notes: Vec::new(),
        }
    }
}

impl Default for CoreMemory {
    fn default() -> Self {
        Self {
            user_profile: UserProfile::default(),
            environment: EnvironmentProfile::default(),
            preferences: PreferenceProfile::default(),
        }
    }
}

impl CoreMemory {
    /// Deterministic, compact representation capped to `max_tokens` (~4 chars/token)
    /// so Ollama's KV-cache prefix stays stable across turns.
    pub fn render_compact(&self, max_tokens: usize) -> String {
        let mut lines = Vec::new();
        if !self.user_profile.name.trim().is_empty() {
            lines.push(format!("user_name: {}", self.user_profile.name.trim()));
        }
        if !self.user_profile.role.trim().is_empty() {
            lines.push(format!("user_role: {}", self.user_profile.role.trim()));
        }
        if !self.user_profile.projects.is_empty() {
            let joined = self
                .user_profile
                .projects
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(", ");
            if !joined.is_empty() {
                lines.push(format!("projects: {joined}"));
            }
        }
        if !self.environment.os.trim().is_empty() {
            lines.push(format!("os: {}", self.environment.os.trim()));
        }
        if !self.environment.shell.trim().is_empty() {
            lines.push(format!("shell: {}", self.environment.shell.trim()));
        }
        if !self.environment.editor.trim().is_empty() {
            lines.push(format!("editor: {}", self.environment.editor.trim()));
        }
        if !self.environment.tools.is_empty() {
            let joined = self
                .environment
                .tools
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(", ");
            if !joined.is_empty() {
                lines.push(format!("tools: {joined}"));
            }
        }
        if !self.preferences.reply_style.trim().is_empty() {
            lines.push(format!("reply_style: {}", self.preferences.reply_style.trim()));
        }
        if !self.preferences.coding_style.trim().is_empty() {
            lines.push(format!("coding_style: {}", self.preferences.coding_style.trim()));
        }
        for note in &self.preferences.notes {
            let n = note.trim();
            if !n.is_empty() {
                lines.push(format!("note: {n}"));
            }
        }

        let max_chars = max_tokens.saturating_mul(4);
        let mut out = String::new();
        for line in lines {
            let add_len = line.chars().count() + usize::from(!out.is_empty());
            if out.chars().count() + add_len > max_chars {
                break;
            }
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&line);
        }
        out
    }
}

/// Loads `core_memory.yaml` from disk, creating a default human-editable file if missing.
pub fn load_core_memory(path: &Path) -> Result<CoreMemory> {
    if !path.exists() {
        let default = CoreMemory::default();
        if let Err(e) = save_core_memory(path, &default) {
            eprintln!("could not write default core_memory.yaml: {e:#}");
        }
        return Ok(default);
    }
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    let parsed: CoreMemory = serde_yaml::from_str(&raw)
        .with_context(|| format!("failed to parse {}", path.display()))?;
    Ok(parsed)
}

/// Persists `core_memory.yaml` to disk with a helpful header comment.
pub fn save_core_memory(path: &Path, core: &CoreMemory) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let yaml = serde_yaml::to_string(core)?;
    let content = format!(
        "# Lizi Core Memory (human-editable, ~400 tokens max).\n# Static profile, OS/shell environment, and reply/coding preferences.\n{yaml}"
    );
    std::fs::write(path, content)?;
    Ok(())
}

pub struct MemoryStore {
    conn: Connection,
}

impl MemoryStore {
    /// Opens (or creates) the SQLite database at `path` with `sqlite-vec` registered.
    pub fn open(path: &Path) -> Result<Self> {
        register_sqlite_vec();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("failed to open memory DB at {}", path.display()))?;
        let store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    /// Opens an isolated in-memory database (for unit and integration tests).
    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self> {
        register_sqlite_vec();
        let conn = Connection::open_in_memory()?;
        let store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    #[cfg(test)]
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    fn migrate(&self) -> Result<()> {
        self.conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 3000;

             CREATE TABLE IF NOT EXISTS raw_events (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 created_at INTEGER NOT NULL,
                 user_input TEXT NOT NULL,
                 assistant_output TEXT NOT NULL,
                 processed INTEGER NOT NULL DEFAULT 0 CHECK (processed IN (0, 1))
             );

             CREATE INDEX IF NOT EXISTS idx_raw_events_unprocessed
                 ON raw_events (processed, created_at)
                 WHERE processed = 0;

             CREATE TABLE IF NOT EXISTS memories (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 kind TEXT NOT NULL CHECK (kind IN ('fix', 'preference', 'fact')),
                 content TEXT NOT NULL,
                 error_signature TEXT NOT NULL DEFAULT '',
                 status TEXT NOT NULL DEFAULT 'quarantine' CHECK (status IN ('quarantine', 'active', 'archived')),
                 success_count INTEGER NOT NULL DEFAULT 1,
                 last_used_at INTEGER,
                 created_at INTEGER NOT NULL
             );

             CREATE INDEX IF NOT EXISTS idx_memories_status_kind
                 ON memories (status, kind, last_used_at);

             CREATE VIRTUAL TABLE IF NOT EXISTS memories_fts USING fts5(
                 content,
                 error_signature,
                 content='memories',
                 content_rowid='id',
                 tokenize='porter unicode61'
             );

             CREATE TRIGGER IF NOT EXISTS memories_ai AFTER INSERT ON memories BEGIN
                 INSERT INTO memories_fts(rowid, content, error_signature)
                 VALUES (new.id, new.content, new.error_signature);
             END;

             CREATE TRIGGER IF NOT EXISTS memories_ad AFTER DELETE ON memories BEGIN
                 INSERT INTO memories_fts(memories_fts, rowid, content, error_signature)
                 VALUES ('delete', old.id, old.content, old.error_signature);
             END;

             CREATE TRIGGER IF NOT EXISTS memories_au AFTER UPDATE OF content, error_signature ON memories BEGIN
                 INSERT INTO memories_fts(memories_fts, rowid, content, error_signature)
                 VALUES ('delete', old.id, old.content, old.error_signature);
                 INSERT INTO memories_fts(rowid, content, error_signature)
                 VALUES (new.id, new.content, new.error_signature);
             END;

             CREATE VIRTUAL TABLE IF NOT EXISTS memories_vec USING vec0(
                 memory_id INTEGER PRIMARY KEY,
                 embedding float[384] distance_metric=cosine
             );",
        )?;

        let version: i64 = self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap_or(0);
        if version < 1 {
            self.migrate_legacy_mem_table()?;
            self.conn.execute_batch("PRAGMA user_version = 1;")?;
        }
        Ok(())
    }

    /// Migrates high-signal `fix` and `fact` rows from the legacy `mem` table if present.
    fn migrate_legacy_mem_table(&self) -> Result<()> {
        let has_legacy: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='mem')",
                [],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if !has_legacy {
            return Ok(());
        }
        self.conn.execute_batch(
            "INSERT INTO memories (kind, content, error_signature, status, success_count, last_used_at, created_at)
             SELECT CASE WHEN kind = 'fix' THEN 'fix' ELSE 'fact' END,
                    text,
                    CASE WHEN kind = 'fix' THEN title ELSE '' END,
                    'active',
                    1,
                    NULL,
                    ts
             FROM mem
             WHERE kind IN ('fix', 'fact')
               AND NOT EXISTS (SELECT 1 FROM memories m WHERE m.content = mem.text);",
        )?;
        Ok(())
    }

    /// Logs a raw interaction turn for deferred background consolidation.
    pub fn insert_raw_event(&self, user_input: &str, assistant_output: &str) -> Result<i64> {
        let now = chrono::Utc::now().timestamp();
        self.conn.execute(
            "INSERT INTO raw_events (created_at, user_input, assistant_output, processed)
             VALUES (?1, ?2, ?3, 0)",
            params![now, user_input, assistant_output],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn fetch_unprocessed_events(&self, limit: usize) -> Result<Vec<RawEvent>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, created_at, user_input, assistant_output, processed
             FROM raw_events
             WHERE processed = 0
             ORDER BY created_at ASC, id ASC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            Ok(RawEvent {
                id: r.get(0)?,
                created_at: r.get(1)?,
                user_input: r.get(2)?,
                assistant_output: r.get(3)?,
                processed: r.get::<_, i64>(4)? != 0,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    pub fn mark_events_processed(&self, ids: &[i64]) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare("UPDATE raw_events SET processed = 1 WHERE id = ?1")?;
            for &id in ids {
                stmt.execute(params![id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Inserts a memory row and optional 384-dim CPU embedding into `memories` + `memories_vec`.
    pub fn insert_memory(
        &self,
        kind: MemoryKind,
        content: &str,
        error_signature: &str,
        status: MemoryStatus,
        embedding: Option<&[f32]>,
    ) -> Result<i64> {
        if let Some(emb) = embedding {
            if emb.len() != EMBEDDING_DIMS {
                return Err(anyhow!(
                    "expected {EMBEDDING_DIMS}-dim embedding, got {}",
                    emb.len()
                ));
            }
        }
        let now = chrono::Utc::now().timestamp();
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO memories (kind, content, error_signature, status, success_count, last_used_at, created_at)
             VALUES (?1, ?2, ?3, ?4, 1, NULL, ?5)",
            params![kind.as_str(), content, error_signature, status.as_str(), now],
        )?;
        let id = tx.last_insert_rowid();
        if let Some(emb) = embedding {
            tx.execute(
                "INSERT INTO memories_vec (memory_id, embedding) VALUES (?1, ?2)",
                params![id, emb.as_bytes()],
            )?;
        }
        tx.commit()?;
        Ok(id)
    }

    /// Attaches or replaces the embedding vector for an existing memory.
    #[allow(dead_code)]
    pub fn upsert_embedding(&self, memory_id: i64, embedding: &[f32]) -> Result<()> {
        if embedding.len() != EMBEDDING_DIMS {
            return Err(anyhow!(
                "expected {EMBEDDING_DIMS}-dim embedding, got {}",
                embedding.len()
            ));
        }
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM memories_vec WHERE memory_id = ?1",
            params![memory_id],
        )?;
        tx.execute(
            "INSERT INTO memories_vec (memory_id, embedding) VALUES (?1, ?2)",
            params![memory_id, embedding.as_bytes()],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn set_status(&self, id: i64, status: MemoryStatus) -> Result<()> {
        self.conn.execute(
            "UPDATE memories SET status = ?2 WHERE id = ?1",
            params![id, status.as_str()],
        )?;
        Ok(())
    }

    /// Increments `success_count` and promotes `quarantine` -> `active` once `promote_at` is reached.
    pub fn bump_success(&self, id: i64, promote_at: i64) -> Result<()> {
        let now = chrono::Utc::now().timestamp();
        self.conn.execute(
            "UPDATE memories
             SET success_count = success_count + 1,
                 last_used_at = ?2,
                 status = CASE
                     WHEN status = 'quarantine' AND success_count + 1 >= ?3 THEN 'active'
                     ELSE status
                 END
             WHERE id = ?1",
            params![id, now, promote_at],
        )?;
        Ok(())
    }

    /// Updates `last_used_at` for retrieved memories.
    pub fn touch_used(&self, ids: &[i64]) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let now = chrono::Utc::now().timestamp();
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare("UPDATE memories SET last_used_at = ?2 WHERE id = ?1")?;
            for &id in ids {
                stmt.execute(params![id, now])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Finds an existing non-archived memory of the same `kind` matching normalized text or close cosine distance.
    pub fn find_near_duplicate(
        &self,
        kind: MemoryKind,
        content: &str,
        embedding: Option<&[f32]>,
        max_cosine_distance: f32,
    ) -> Result<Option<i64>> {
        let norm = normalize_for_dedup(content);
        if !norm.is_empty() {
            let mut stmt = self.conn.prepare(
                "SELECT id, content FROM memories WHERE kind = ?1 AND status != 'archived'",
            )?;
            let mut rows = stmt.query(params![kind.as_str()])?;
            while let Some(row) = rows.next()? {
                let id: i64 = row.get(0)?;
                let existing: String = row.get(1)?;
                if normalize_for_dedup(&existing) == norm {
                    return Ok(Some(id));
                }
            }
        }

        let Some(emb) = embedding else {
            return Ok(None);
        };
        if emb.len() != EMBEDDING_DIMS {
            return Ok(None);
        }

        let mut stmt = self.conn.prepare(
            "WITH knn AS (
                 SELECT memory_id, distance
                 FROM memories_vec
                 WHERE embedding MATCH ?1 AND k = 5
             )
             SELECT m.id, knn.distance
             FROM knn
             JOIN memories m ON m.id = knn.memory_id
             WHERE m.kind = ?2 AND m.status != 'archived'
             ORDER BY knn.distance ASC
             LIMIT 1",
        )?;
        let hit: Option<(i64, f64)> = stmt
            .query_row(params![emb.as_bytes(), kind.as_str()], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .ok();

        Ok(hit.and_then(|(id, dist)| {
            if (dist as f32) <= max_cosine_distance {
                Some(id)
            } else {
                None
            }
        }))
    }

    /// FTS5 BM25 search over `active` memories, ordered best-first (most negative BM25 first).
    pub fn fts_search_active(
        &self,
        fts_match: &str,
        kinds: Option<&[MemoryKind]>,
        limit: usize,
    ) -> Result<Vec<(i64, f64)>> {
        if fts_match.trim().is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let kind_clause = kinds_sql_filter(kinds);
        let sql = format!(
            "SELECT m.id, bm25(memories_fts) AS rank
             FROM memories_fts
             JOIN memories m ON m.id = memories_fts.rowid
             WHERE memories_fts MATCH ?1 AND m.status = 'active'{kind_clause}
             ORDER BY rank ASC
             LIMIT ?2"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![fts_match, limit as i64], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?))
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// `sqlite-vec` KNN cosine search over `active` memories, ordered closest-first.
    pub fn vec_search_active(
        &self,
        embedding: &[f32],
        kinds: Option<&[MemoryKind]>,
        limit: usize,
    ) -> Result<Vec<(i64, f32)>> {
        if embedding.len() != EMBEDDING_DIMS || limit == 0 {
            return Ok(Vec::new());
        }
        // Over-fetch inside vec0 so filtering out quarantine/archived rows still leaves `limit` hits.
        let k = (limit.saturating_mul(4)).clamp(limit, 200) as i64;
        let kind_clause = kinds_sql_filter(kinds);
        let sql = format!(
            "WITH knn AS (
                 SELECT memory_id, distance
                 FROM memories_vec
                 WHERE embedding MATCH ?1 AND k = ?2
             )
             SELECT m.id, knn.distance
             FROM knn
             JOIN memories m ON m.id = knn.memory_id
             WHERE m.status = 'active'{kind_clause}
             ORDER BY knn.distance ASC
             LIMIT ?3"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![embedding.as_bytes(), k, limit as i64], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)? as f32))
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    pub fn get_memories_by_ids(&self, ids: &[i64]) -> Result<Vec<MemoryRecord>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, content, error_signature, status, success_count, last_used_at, created_at
             FROM memories
             WHERE id = ?1",
        )?;
        let mut out = Vec::with_capacity(ids.len());
        for &id in ids {
            if let Ok(rec) = stmt.query_row(params![id], row_to_memory_record) {
                out.push(rec);
            }
        }
        Ok(out)
    }

    /// Lists memories for UI/dashboard browsing (newest first).
    pub fn list_memories(
        &self,
        filter: &str,
        kind: Option<MemoryKind>,
        limit: usize,
    ) -> Result<Vec<MemoryRecord>> {
        let like = format!("%{}%", filter.trim());
        let kind_str = kind.map(MemoryKind::as_str).unwrap_or("");
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, content, error_signature, status, success_count, last_used_at, created_at
             FROM memories
             WHERE status != 'archived'
               AND (content LIKE ?1 OR error_signature LIKE ?1)
               AND (?2 = '' OR kind = ?2)
             ORDER BY created_at DESC, id DESC
             LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![like, kind_str, limit as i64], row_to_memory_record)?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    pub fn delete_memory(&self, id: i64) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM memories_vec WHERE memory_id = ?1", params![id])?;
        tx.execute("DELETE FROM memories WHERE id = ?1", params![id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn clear_all(&self) -> Result<()> {
        self.conn.execute_batch(
            "DELETE FROM memories_vec;
             DELETE FROM memories;
             DELETE FROM raw_events;
             INSERT INTO memories_fts(memories_fts) VALUES('rebuild');",
        )?;
        Ok(())
    }

    pub fn count_memories(&self) -> i64 {
        self.conn
            .query_row("SELECT COUNT(*) FROM memories WHERE status != 'archived'", [], |r| r.get(0))
            .unwrap_or(0)
    }

    pub fn count_unprocessed_raw_events(&self) -> i64 {
        self.conn
            .query_row("SELECT COUNT(*) FROM raw_events WHERE processed = 0", [], |r| r.get(0))
            .unwrap_or(0)
    }
}

fn row_to_memory_record(r: &rusqlite::Row<'_>) -> rusqlite::Result<MemoryRecord> {
    let kind_s: String = r.get(1)?;
    let status_s: String = r.get(4)?;
    Ok(MemoryRecord {
        id: r.get(0)?,
        kind: MemoryKind::parse(&kind_s).unwrap_or(MemoryKind::Fact),
        content: r.get(2)?,
        error_signature: r.get(3)?,
        status: MemoryStatus::parse(&status_s).unwrap_or(MemoryStatus::Quarantine),
        success_count: r.get(5)?,
        last_used_at: r.get(6)?,
        created_at: r.get(7)?,
    })
}

fn kinds_sql_filter(kinds: Option<&[MemoryKind]>) -> String {
    let Some(ks) = kinds else {
        return String::new();
    };
    if ks.is_empty() {
        return " AND 1 = 0".to_string();
    }
    let quoted = ks
        .iter()
        .map(|k| format!("'{}'", k.as_str()))
        .collect::<Vec<_>>()
        .join(",");
    format!(" AND m.kind IN ({quoted})")
}

fn normalize_for_dedup(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit_vec(axis: usize) -> Vec<f32> {
        let mut v = vec![0.0f32; EMBEDDING_DIMS];
        v[axis % EMBEDDING_DIMS] = 1.0;
        v
    }

    #[test]
    fn sqlite_vec_and_fts_crud_roundtrip() {
        let store = MemoryStore::open_in_memory().unwrap();
        let ver: String = store
            .conn()
            .query_row("SELECT vec_version()", [], |r| r.get(0))
            .unwrap();
        assert!(ver.starts_with('v'));

        let id = store
            .insert_memory(
                MemoryKind::Fix,
                "Run `cargo clean` to fix stale incremental build cache",
                "error[E0433]: unresolved crate",
                MemoryStatus::Active,
                Some(&unit_vec(0)),
            )
            .unwrap();
        assert!(id > 0);

        let fts_hits = store.fts_search_active("E0433 OR cargo", None, 5).unwrap();
        assert_eq!(fts_hits.len(), 1);
        assert_eq!(fts_hits[0].0, id);

        let vec_hits = store.vec_search_active(&unit_vec(0), None, 5).unwrap();
        assert_eq!(vec_hits.len(), 1);
        assert_eq!(vec_hits[0].0, id);
        assert!(vec_hits[0].1 < 0.01);

        store.upsert_embedding(id, &unit_vec(3)).unwrap();
        let orthogonal = store.vec_search_active(&unit_vec(0), None, 5).unwrap();
        assert_eq!(orthogonal.len(), 1);
        assert!((orthogonal[0].1 - 1.0).abs() < 0.01);
        let aligned = store.vec_search_active(&unit_vec(3), None, 5).unwrap();
        assert_eq!(aligned[0].0, id);
        assert!(aligned[0].1 < 0.01);

        store.set_status(id, MemoryStatus::Archived).unwrap();
        assert!(store.fts_search_active("cargo", None, 5).unwrap().is_empty());
        assert!(store.vec_search_active(&unit_vec(3), None, 5).unwrap().is_empty());

        store.delete_memory(id).unwrap();
        assert_eq!(store.count_memories(), 0);
        assert!(store.fts_search_active("cargo", None, 5).unwrap().is_empty());
        assert!(store.vec_search_active(&unit_vec(0), None, 5).unwrap().is_empty());
    }

    #[test]
    fn raw_events_and_core_memory_yaml_roundtrip() {
        let store = MemoryStore::open_in_memory().unwrap();
        let e1 = store.insert_raw_event("cargo build failed", "run cargo check").unwrap();
        assert_eq!(store.count_unprocessed_raw_events(), 1);
        let pending = store.fetch_unprocessed_events(10).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, e1);
        store.mark_events_processed(&[e1]).unwrap();
        assert_eq!(store.count_unprocessed_raw_events(), 0);

        let dir = std::env::temp_dir().join(format!("lizi-core-mem-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let yaml_path = dir.join("core_memory.yaml");
        let loaded = load_core_memory(&yaml_path).unwrap();
        assert!(yaml_path.exists());
        let compact = loaded.render_compact(CORE_MEMORY_MAX_TOKENS);
        assert!(compact.chars().count() <= CORE_MEMORY_MAX_TOKENS * 4);
        let _ = std::fs::remove_dir_all(dir);
    }
}
