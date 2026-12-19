//! Antigravity CLI's SQLite stores under `~/.gemini/antigravity-cli`:
//! `conversation_summaries.db` (one row per conversation: status, title,
//! workspace, parent) and `conversations/<id>.db` (the conversation's steps,
//! each model call's usage inside a protobuf blob).

use crate::antigravity::proto;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::collections::HashMap;
use std::path::Path;

fn is_busy_error(err: &rusqlite::Error) -> bool {
    matches!(
        err.sqlite_error_code(),
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
    )
}

/// Open read-only. The CLI keeps these databases in WAL mode and removes the
/// `-shm` file once no writer has them open, and a read-only connection
/// cannot create it, so that case falls back to `immutable=1`: nothing is
/// writing then, so nothing can be missed. Set `busy_timeout` before probing
/// and never fall back on a busy error, or a live WAL would be skipped.
pub fn open_read_only(path: &Path) -> rusqlite::Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI;
    // Opening succeeds lazily; the first read is what hits the missing -shm.
    let ro = Connection::open_with_flags(format!("file:{}?mode=ro", path.display()), flags).and_then(|c| {
        c.busy_timeout(std::time::Duration::from_secs(1))?;
        c.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))?;
        Ok(c)
    });
    match ro {
        Ok(connection) => Ok(connection),
        Err(err) if is_busy_error(&err) => Err(err),
        Err(_) => Connection::open_with_flags(format!("file:{}?immutable=1", path.display()), flags),
    }
}

#[derive(Debug, Clone)]
pub struct Conversation {
    #[allow(dead_code)] // the map key; kept so a row is self-describing
    pub id: String,
    pub title: String,
    pub preview: String,
    pub workspace: String,
    pub status: String,
    pub parent_id: Option<String>,
    pub agent_name: String,
    pub agent_role: Option<String>,
    pub killed: bool,
    pub last_modified_at: Option<f64>,
    pub created_at: Option<f64>,
}

/// "2026-11-22 22:47:29.20742+00:00" (Go's time format, zero time when unset).
fn parse_go_time(value: &str) -> Option<f64> {
    if value.starts_with("0001-") {
        return None;
    }
    let normalized = value.replacen(' ', "T", 1);
    chrono::DateTime::parse_from_rfc3339(&normalized)
        .ok()
        .map(|dt| dt.timestamp() as f64 + dt.timestamp_subsec_nanos() as f64 / 1e9)
}

/// `file:///Users/x/proj` -> `/Users/x/proj` (percent-escapes decoded).
fn uri_to_path(uri: &str) -> String {
    let raw = uri.strip_prefix("file://").unwrap_or(uri);
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(b) = u8::from_str_radix(&raw[i + 1..i + 3], 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Subagent role inside `raw_summary` (field 17 -> field 8 -> field 2), e.g.
/// "Codebase Researcher", used when `title` and `preview` are empty.
fn subagent_role(raw: &[u8]) -> Option<String> {
    let meta = proto::bytes(raw, 17)?;
    let info = proto::bytes(meta, 8)?;
    proto::string(info, 2).filter(|s| !s.trim().is_empty())
}

/// Every conversation in the summaries database, keyed by id.
pub fn load_conversations(home: &Path) -> rusqlite::Result<HashMap<String, Conversation>> {
    let connection = open_read_only(&home.join("conversation_summaries.db"))?;
    let mut stmt = connection.prepare(
        "SELECT conversation_id, title, preview, workspace_uris, status, parent_conversation_id, agent_name, \
         last_modified_time, raw_summary, killed FROM conversation_summaries",
    )?;
    let mut rows = stmt.query([])?;
    let mut out = HashMap::new();
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let workspaces: String = row.get(3)?;
        let workspace = serde_json::from_str::<Vec<String>>(&workspaces)
            .ok()
            .and_then(|w| w.into_iter().next())
            .map(|uri| uri_to_path(&uri))
            .unwrap_or_default();
        let parent: String = row.get(5)?;
        let modified: String = row.get(7)?;
        let raw: Option<Vec<u8>> = row.get(8)?;
        let killed: bool = row.get(9).unwrap_or(false);
        out.insert(
            id.clone(),
            Conversation {
                id,
                title: row.get(1)?,
                preview: row.get(2)?,
                workspace,
                status: row.get(4)?,
                parent_id: if parent.is_empty() { None } else { Some(parent) },
                agent_name: row.get(6)?,
                agent_role: raw.as_deref().and_then(subagent_role),
                killed,
                last_modified_at: parse_go_time(&modified),
                // the summary message's field 7 is when the conversation began
                created_at: raw.as_deref().and_then(|r| proto::timestamp(r, 7)),
            },
        );
    }
    Ok(out)
}

/// One model call's token counts (Antigravity's `ModelUsageStats`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CallUsage {
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_write_tokens: i64,
    pub cache_read_tokens: i64,
}

impl CallUsage {
    /// ModelUsageStats: 1 model (enum), 2 input, 3 output (thinking and
    /// response together), 4 cache write, 5 cache read. Input excludes the
    /// cache reads.
    fn from_stats(stats: &[u8]) -> (Option<u64>, CallUsage) {
        let get = |n| proto::varint_field(stats, n).unwrap_or(0) as i64;
        (
            proto::varint_field(stats, 1),
            CallUsage {
                input_tokens: get(2),
                output_tokens: get(3),
                cache_write_tokens: get(4),
                cache_read_tokens: get(5),
            },
        )
    }

    pub fn total_tokens(&self) -> i64 {
        self.input_tokens + self.output_tokens + self.cache_write_tokens + self.cache_read_tokens
    }
}

#[derive(Debug, Clone)]
pub struct CallEvent {
    pub at: f64,
    pub model: Option<String>,
    pub usage: CallUsage,
}

/// The model calls of one `conversations/<id>.db`, re-read whenever the file
/// (or its WAL) changes. Steps are small and few; the per-call generator
/// records that name each model enum are large, so only new ones are read.
pub struct ConversationLog {
    path: String,
    signature: Option<(u64, u64, u64, u64)>,
    model_names: HashMap<u64, (String, String)>,
    last_gen_idx: i64,
    pub events: Vec<CallEvent>,
    /// Display name of the latest call's model, e.g. "Gemini 4 Neon (Medium)".
    pub last_display_name: Option<String>,
    /// Highest `steps.idx` written to this conversation database.
    pub last_step_idx: Option<i64>,
    /// Creation timestamp (step metadata field 1) of the latest step that has one.
    pub last_step_at: Option<f64>,
    /// `last_step_idx` (field 3) of the latest `executor_metadata` row, written
    /// once a turn terminates.
    pub last_executor_step_idx: Option<i64>,
    /// Creation timestamp of the first step past `last_executor_step_idx`.
    pub turn_started_at: Option<f64>,
}

fn file_signature(path: &str) -> Option<(u64, u64, u64, u64)> {
    let stamp = |p: &str| {
        std::fs::metadata(p)
            .ok()
            .map(|m| {
                let mtime = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(0);
                (mtime, m.len())
            })
    };
    let (db_mtime, db_len) = stamp(path)?;
    let (wal_mtime, wal_len) = stamp(&format!("{}-wal", path)).unwrap_or((0, 0));
    Some((db_mtime, db_len, wal_mtime, wal_len))
}

impl ConversationLog {
    pub fn new(path: String) -> Self {
        ConversationLog {
            path,
            signature: None,
            model_names: HashMap::new(),
            last_gen_idx: -1,
            events: Vec::new(),
            last_display_name: None,
            last_step_idx: None,
            last_step_at: None,
            last_executor_step_idx: None,
            turn_started_at: None,
        }
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    /// Re-read if the file changed since the last call. Errors (a file being
    /// replaced mid-read, a schema this tool does not know) keep the
    /// previous reading.
    pub fn refresh(&mut self) {
        let signature = match file_signature(&self.path) {
            Some(s) => s,
            None => return,
        };
        if self.signature == Some(signature) {
            return;
        }
        if self.read().is_ok() {
            self.signature = Some(signature);
        }
    }

    fn read(&mut self) -> rusqlite::Result<()> {
        let connection = open_read_only(Path::new(&self.path))?;
        {
            let mut stmt = connection.prepare("SELECT idx, data FROM gen_metadata WHERE idx > ?1 ORDER BY idx")?;
            let mut rows = stmt.query([self.last_gen_idx])?;
            while let Some(row) = rows.next()? {
                let idx: i64 = row.get(0)?;
                let data: Option<Vec<u8>> = row.get(1)?;
                self.last_gen_idx = self.last_gen_idx.max(idx);
                // {1: {4: ModelUsageStats, 19: model id, 21: display name}}
                let generation = match data.as_deref().and_then(|d| proto::bytes(d, 1)) {
                    Some(g) => g,
                    None => continue,
                };
                let model_enum = proto::bytes(generation, 4).and_then(|stats| proto::varint_field(stats, 1));
                if let (Some(model_enum), Some(name)) = (model_enum, proto::string(generation, 19)) {
                    let display = proto::string(generation, 21).unwrap_or_default();
                    self.model_names.insert(model_enum, (name, display));
                }
            }
        }
        // Each finished turn appends one ExecutorMetadata row whose field 3 is
        // the step index where that turn ended (proto3 omits 0 on the wire).
        let last_executor_step_idx = match connection.prepare("SELECT data FROM executor_metadata ORDER BY idx DESC LIMIT 1") {
            Ok(mut stmt) => stmt
                .query_row([], |row| row.get::<_, Option<Vec<u8>>>(0))
                .optional()?
                .flatten()
                .map(|data| proto::varint_field(&data, 3).unwrap_or(0) as i64),
            Err(_) => None,
        };
        let mut events = Vec::new();
        let mut last_display_name = None;
        let mut last_step_idx = None;
        let mut last_step_at = None;
        let mut turn_started_at = None;
        let mut stmt = connection.prepare("SELECT idx, metadata FROM steps ORDER BY idx")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let idx: i64 = row.get(0)?;
            let metadata: Option<Vec<u8>> = row.get(1)?;
            last_step_idx = Some(idx);
            let step_at = metadata.as_deref().and_then(|m| proto::timestamp(m, 1));
            if step_at.is_some() {
                last_step_at = step_at;
            }
            if turn_started_at.is_none() && last_executor_step_idx.map_or(true, |ended| idx > ended) {
                turn_started_at = step_at;
            }
            // step metadata: 1 created (Timestamp), 9 ModelUsageStats
            let stats = match metadata.as_deref().and_then(|m| proto::bytes(m, 9)) {
                Some(s) => s,
                None => continue,
            };
            let at = match step_at {
                Some(t) => t,
                None => continue,
            };
            let (model_enum, usage) = CallUsage::from_stats(stats);
            let named = model_enum.and_then(|m| self.model_names.get(&m));
            last_display_name = named.map(|(_, display)| display.clone()).or(last_display_name);
            events.push(CallEvent { at, model: named.map(|(name, _)| name.clone()), usage });
        }
        self.events = events;
        self.last_display_name = last_display_name;
        self.last_step_idx = last_step_idx;
        self.last_step_at = last_step_at;
        self.last_executor_step_idx = last_executor_step_idx;
        self.turn_started_at = turn_started_at;
        Ok(())
    }

    /// True when the conversation's own DB has steps beyond the last recorded
    /// turn termination (`executor_metadata` field 3). Unlike
    /// `conversation_summaries.status`, another Antigravity process's startup
    /// reconciliation cannot overwrite a conversation's own DB, so this stays
    /// accurate for subagents and main turns throughout long runs.
    pub fn turn_in_progress(&self) -> bool {
        match (self.last_step_idx, self.last_executor_step_idx) {
            (Some(step), Some(ended)) => step > ended,
            (Some(_), None) => true,
            (None, _) => false,
        }
    }

    pub fn total_tokens(&self) -> i64 {
        self.events.iter().map(|e| e.usage.total_tokens()).sum()
    }

    pub fn last_model(&self) -> Option<String> {
        self.events.iter().rev().find_map(|e| e.model.clone())
    }

    /// "Gemini 4 Neon (Medium)" -> "medium": the effort Antigravity puts in
    /// the model's display name.
    pub fn last_effort(&self) -> Option<String> {
        let display = self.last_display_name.as_deref()?;
        let open = display.rfind('(')?;
        let effort = display[open + 1..].strip_suffix(')')?.trim().to_lowercase();
        if effort.is_empty() {
            None
        } else {
            Some(effort)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn go_times_and_file_uris_are_read() {
        assert_eq!(Some(1_795_387_649.20742), parse_go_time("2026-11-22 22:47:29.20742+00:00"));
        assert_eq!(None, parse_go_time("0001-01-01 00:00:00+00:00"));
        assert_eq!("/Users/x/my proj", uri_to_path("file:///Users/x/my%20proj"));
    }

    #[test]
    fn subagent_role_is_read_from_raw_summary() {
        let role = b"Code Auditor";
        let mut info = vec![0x12, role.len() as u8]; // field 2
        info.extend_from_slice(role);
        let mut meta = vec![0x42, info.len() as u8]; // field 8
        meta.extend_from_slice(&info);
        let mut raw = vec![0x8a, 0x01, meta.len() as u8]; // field 17
        raw.extend_from_slice(&meta);
        assert_eq!(Some("Code Auditor".to_string()), subagent_role(&raw));
        assert_eq!(None, subagent_role(&[]));
    }

    #[test]
    fn effort_comes_from_the_display_name() {
        let mut log = ConversationLog::new("x.db".to_string());
        log.last_display_name = Some("Gemini 4 Neon (Medium)".to_string());
        assert_eq!(Some("medium".to_string()), log.last_effort());
        log.last_display_name = Some("Gemini 3.5 Flash Lite".to_string());
        assert_eq!(None, log.last_effort());
    }

    fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
        loop {
            let byte = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                out.push(byte);
                break;
            }
            out.push(byte | 0x80);
        }
    }

    fn step_metadata_with_ts(secs: u64) -> Vec<u8> {
        let mut ts = vec![0x08]; // field 1 (seconds), varint
        encode_varint(secs, &mut ts);
        let mut meta = vec![0x0a]; // field 1 (Timestamp), bytes
        encode_varint(ts.len() as u64, &mut meta);
        meta.extend_from_slice(&ts);
        meta
    }

    fn executor_meta_with_end_step(end_step: u64) -> Vec<u8> {
        if end_step == 0 {
            return Vec::new();
        }
        let mut buf = vec![0x18]; // field 3 (last_step_idx), varint
        encode_varint(end_step, &mut buf);
        buf
    }

    #[test]
    fn turn_in_progress_tracks_steps_past_executor_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("conv.db");
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE gen_metadata (idx INTEGER PRIMARY KEY, data BLOB);
             CREATE TABLE steps (idx INTEGER PRIMARY KEY, metadata BLOB);
             CREATE TABLE executor_metadata (idx INTEGER PRIMARY KEY, data BLOB);",
        )
        .unwrap();

        let mut log = ConversationLog::new(db_path.to_string_lossy().to_string());
        log.refresh();
        assert!(!log.turn_in_progress());
        assert_eq!(None, log.turn_started_at);

        // Turn 1 starts: steps written, no executor_metadata yet.
        conn.execute("INSERT INTO steps (idx, metadata) VALUES (0, ?1)", [step_metadata_with_ts(1_700_000_000)])
            .unwrap();
        conn.execute("INSERT INTO steps (idx, metadata) VALUES (1, ?1)", [step_metadata_with_ts(1_700_000_005)])
            .unwrap();
        log.signature = None;
        log.refresh();
        assert!(log.turn_in_progress());
        assert_eq!(Some(1_700_000_000.0), log.turn_started_at);
        assert_eq!(Some(1_700_000_005.0), log.last_step_at);

        // Turn 1 finishes at step 1.
        conn.execute("INSERT INTO executor_metadata (idx, data) VALUES (0, ?1)", [executor_meta_with_end_step(1)])
            .unwrap();
        log.signature = None;
        log.refresh();
        assert!(!log.turn_in_progress());
        assert_eq!(None, log.turn_started_at);
        assert_eq!(Some(1_700_000_005.0), log.last_step_at);

        // Turn 2 starts at step 2.
        conn.execute("INSERT INTO steps (idx, metadata) VALUES (2, ?1)", [step_metadata_with_ts(1_700_000_100)])
            .unwrap();
        conn.execute("INSERT INTO steps (idx, metadata) VALUES (3, ?1)", [step_metadata_with_ts(1_700_000_110)])
            .unwrap();
        log.signature = None;
        log.refresh();
        assert!(log.turn_in_progress());
        assert_eq!(Some(1_700_000_100.0), log.turn_started_at);

        // Turn 2 finishes at step 3.
        conn.execute("INSERT INTO executor_metadata (idx, data) VALUES (1, ?1)", [executor_meta_with_end_step(3)])
            .unwrap();
        log.signature = None;
        log.refresh();
        assert!(!log.turn_in_progress());
    }

    #[test]
    fn turn_ending_at_step_zero_with_omitted_proto3_field_is_not_running() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("zero.db");
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE gen_metadata (idx INTEGER PRIMARY KEY, data BLOB);
             CREATE TABLE steps (idx INTEGER PRIMARY KEY, metadata BLOB);
             CREATE TABLE executor_metadata (idx INTEGER PRIMARY KEY, data BLOB);",
        )
        .unwrap();
        conn.execute("INSERT INTO steps (idx, metadata) VALUES (0, ?1)", [step_metadata_with_ts(1_700_000_000)])
            .unwrap();
        conn.execute("INSERT INTO executor_metadata (idx, data) VALUES (0, ?1)", [executor_meta_with_end_step(0)])
            .unwrap();

        let mut log = ConversationLog::new(db_path.to_string_lossy().to_string());
        log.refresh();
        assert!(!log.turn_in_progress());
    }
}
