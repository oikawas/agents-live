//! Live Antigravity CLI conversations. A running `antigravity` process holds
//! `presence/<conversation id>.lock` open for each conversation it has open
//! (the same scheme as Codex's thread-writer locks), and the summaries
//! database says whether each one is working.

use crate::antigravity::db::{load_conversations, Conversation, ConversationLog};
use crate::antigravity::quota::latest_quota;
use crate::codex::lock::held_lock_ids;
use crate::model::{AgentRowState, Thread};
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub const ORIGIN: &str = "antigravity";

/// RUNNING and BUSY are a turn in progress; CANCELING is still winding one
/// down. IDLE (and UNSPECIFIED, for a conversation never run) is not.
pub fn status_is_running(status: &str) -> bool {
    matches!(
        status,
        "CASCADE_RUN_STATUS_RUNNING" | "CASCADE_RUN_STATUS_BUSY" | "CASCADE_RUN_STATUS_CANCELING"
    )
}

/// The held conversations plus every conversation descending from one (an
/// agent it started), each with the pid of the process holding its root and
/// its depth below the nearest shown ancestor.
fn shown_conversations(
    held: &HashMap<String, i64>,
    conversations: &HashMap<String, Conversation>,
) -> Vec<(String, i64)> {
    let mut out: Vec<(String, i64)> = held.iter().map(|(id, pid)| (id.clone(), *pid)).collect();
    for id in conversations.keys() {
        if held.contains_key(id) {
            continue;
        }
        let mut current = id.as_str();
        for _ in 0..32 {
            let parent = match conversations.get(current).and_then(|c| c.parent_id.as_deref()) {
                Some(p) => p,
                None => break,
            };
            if let Some(pid) = held.get(parent) {
                out.push((id.clone(), *pid));
                break;
            }
            current = parent;
        }
    }
    out.sort();
    out
}

pub fn snapshot(
    home: &Path,
    logs: &mut HashMap<String, ConversationLog>,
) -> (Vec<Thread>, HashMap<String, AgentRowState>, Option<String>) {
    let (held, lock_error) = held_lock_ids(&home.join("presence"), "antigravity", "Antigravity");
    if held.is_empty() {
        logs.clear();
        return (Vec::new(), HashMap::new(), lock_error);
    }
    let (threads, states, db_error) = snapshot_held(home, &held, logs);
    let error = match (lock_error, db_error) {
        (Some(a), Some(b)) => Some(format!("{}; {}", a, b)),
        (a, b) => a.or(b),
    };
    (threads, states, error)
}

fn snapshot_held(
    home: &Path,
    held: &HashMap<String, i64>,
    logs: &mut HashMap<String, ConversationLog>,
) -> (Vec<Thread>, HashMap<String, AgentRowState>, Option<String>) {
    let (conversations, db_error) = match load_conversations(home) {
        Ok(c) => (c, None),
        Err(err) => (HashMap::new(), Some(format!("antigravity summaries unavailable: {}", err))),
    };
    let shown = shown_conversations(held, &conversations);
    // Account-wide limits, cached by the optional statusLine hook.
    let quota = latest_quota(home);
    let shown_ids: HashSet<&str> = shown.iter().map(|(id, _)| id.as_str()).collect();

    let mut threads = Vec::new();
    let mut states = HashMap::new();
    for (id, pid) in &shown {
        let conversation = conversations.get(id);
        let log = logs
            .entry(id.clone())
            .or_insert_with(|| ConversationLog::new(home.join("conversations").join(format!("{}.db", id)).to_string_lossy().to_string()));
        log.refresh();

        let parent_id = conversation
            .and_then(|c| c.parent_id.clone())
            .filter(|p| shown_ids.contains(p.as_str()));
        let mut depth = 0i64;
        let mut cursor = parent_id.clone();
        while let Some(p) = cursor {
            depth += 1;
            if depth > 32 {
                break;
            }
            cursor = conversations.get(&p).and_then(|c| c.parent_id.clone()).filter(|q| shown_ids.contains(q.as_str()));
        }
        let status = conversation.map(|c| c.status.as_str()).unwrap_or("");
        let killed = conversation.map(|c| c.killed).unwrap_or(false);
        let running = !killed && (status_is_running(status) || log.turn_in_progress());
        let first_call_at = log.events.first().map(|e| e.at);
        let last_call_at = log.events.last().map(|e| e.at);
        let title = conversation
            .map(|c| {
                if !c.title.trim().is_empty() {
                    c.title.clone()
                } else if !c.preview.trim().is_empty() {
                    c.preview.clone()
                } else {
                    c.agent_role.clone().unwrap_or_default()
                }
            })
            .unwrap_or_default();
        let thread = Thread {
            id: id.clone(),
            pid: *pid,
            rollout_path: log.path().to_string(),
            source: String::new(),
            cwd: conversation.map(|c| c.workspace.clone()).unwrap_or_default(),
            title,
            session_name: None,
            model: log.last_model(),
            tokens_used: Some(log.total_tokens()),
            nickname: conversation.map(|c| c.agent_name.clone()).filter(|n| !n.is_empty()),
            role: None,
            agent_path: None,
            created_at_ms: (conversation.and_then(|c| c.created_at).or(first_call_at).unwrap_or(0.0) * 1000.0) as i64,
            reasoning_effort: log.last_effort(),
            parent_id: parent_id.clone(),
            kind: if parent_id.is_some() { "spawn".to_string() } else { "main".to_string() },
            depth,
            origin: ORIGIN.to_string(),
        };
        let phase_at = if running {
            log.turn_started_at
                .or_else(|| conversation.and_then(|c| c.last_modified_at))
                .or(last_call_at)
                .unwrap_or(thread.created_at_ms as f64 / 1000.0)
        } else {
            conversation
                .and_then(|c| c.last_modified_at)
                .or(log.last_step_at)
                .or(last_call_at)
                .unwrap_or(thread.created_at_ms as f64 / 1000.0)
        };
        let phase = if killed {
            "stop"
        } else if running {
            "run"
        } else {
            "done"
        };
        let activity = if killed {
            "stopped"
        } else {
            match status {
                "CASCADE_RUN_STATUS_CANCELING" => "canceling",
                _ if running => "running",
                _ => "complete",
            }
        };
        states.insert(
            id.clone(),
            AgentRowState {
                phase: phase.to_string(),
                phase_at,
                activity: activity.to_string(),
                total_tokens: Some(log.total_tokens()),
                weekly_used_percent: quota.and_then(|q| q.weekly).map(|l| l.used_percent),
                weekly_sample_at: quota.and_then(|q| q.weekly.map(|_| q.captured_at)),
                weekly_resets_at: quota.and_then(|q| q.weekly).and_then(|l| l.resets_at),
                five_hour_used_percent: quota.and_then(|q| q.five_hour).map(|l| l.used_percent),
                five_hour_sample_at: quota.and_then(|q| q.five_hour.map(|_| q.captured_at)),
                five_hour_resets_at: quota.and_then(|q| q.five_hour).and_then(|l| l.resets_at),
                ..AgentRowState::default()
            },
        );
        threads.push(thread);
    }
    logs.retain(|id, _| shown_ids.contains(id.as_str()));
    (threads, states, db_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conversation(id: &str, parent: Option<&str>) -> Conversation {
        Conversation {
            id: id.to_string(),
            title: String::new(),
            preview: String::new(),
            workspace: String::new(),
            status: "CASCADE_RUN_STATUS_IDLE".to_string(),
            parent_id: parent.map(|p| p.to_string()),
            agent_name: String::new(),
            agent_role: None,
            killed: false,
            last_modified_at: None,
            created_at: None,
        }
    }

    #[test]
    fn descendants_of_a_held_conversation_are_shown_under_its_pid() {
        let conversations: HashMap<String, Conversation> = [
            conversation("root", None),
            conversation("child", Some("root")),
            conversation("grandchild", Some("child")),
            conversation("other", None),
            conversation("orphan", Some("gone")),
        ]
        .into_iter()
        .map(|c| (c.id.clone(), c))
        .collect();
        let held: HashMap<String, i64> = [("root".to_string(), 42)].into_iter().collect();
        let shown = shown_conversations(&held, &conversations);
        assert_eq!(
            vec![("child".to_string(), 42), ("grandchild".to_string(), 42), ("root".to_string(), 42)],
            shown
        );
    }

    #[test]
    fn only_a_turn_in_progress_counts_as_running() {
        assert!(status_is_running("CASCADE_RUN_STATUS_RUNNING"));
        assert!(status_is_running("CASCADE_RUN_STATUS_BUSY"));
        assert!(status_is_running("CASCADE_RUN_STATUS_CANCELING"));
        assert!(!status_is_running("CASCADE_RUN_STATUS_IDLE"));
        assert!(!status_is_running("CASCADE_RUN_STATUS_UNSPECIFIED"));
    }

    fn step_meta_ts(secs: u64) -> Vec<u8> {
        fn enc(mut v: u64, out: &mut Vec<u8>) {
            loop {
                let b = (v & 0x7f) as u8;
                v >>= 7;
                if v == 0 {
                    out.push(b);
                    break;
                }
                out.push(b | 0x80);
            }
        }
        let mut ts = vec![0x08];
        enc(secs, &mut ts);
        let mut meta = vec![0x0a];
        enc(ts.len() as u64, &mut meta);
        meta.extend_from_slice(&ts);
        meta
    }

    #[test]
    fn child_with_stale_idle_summary_stays_running_until_executor_metadata_lands() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        std::fs::create_dir_all(home.join("conversations")).unwrap();

        let sum = rusqlite::Connection::open(home.join("conversation_summaries.db")).unwrap();
        sum.execute_batch(
            "CREATE TABLE conversation_summaries (
                conversation_id TEXT PRIMARY KEY,
                title TEXT NOT NULL DEFAULT '',
                preview TEXT NOT NULL DEFAULT '',
                workspace_uris TEXT NOT NULL DEFAULT '[]',
                status TEXT NOT NULL DEFAULT '',
                parent_conversation_id TEXT NOT NULL DEFAULT '',
                agent_name TEXT NOT NULL DEFAULT '',
                last_modified_time TEXT NOT NULL DEFAULT '0001-01-01 00:00:00+00:00',
                raw_summary BLOB,
                killed INTEGER NOT NULL DEFAULT 0
            );",
        )
        .unwrap();
        // Parent is idle waiting for children; both children have stale IDLE
        // status (as happens after another process's summary reconciliation).
        sum.execute(
            "INSERT INTO conversation_summaries
             (conversation_id, title, workspace_uris, status, parent_conversation_id, agent_name, last_modified_time, killed)
             VALUES
             ('root-1', 'Parent task', '[\"file:///tmp/proj\"]', 'CASCADE_RUN_STATUS_IDLE', '', '', '2026-11-20 10:00:00+00:00', 0),
             ('child-run', '', '[\"file:///tmp/proj\"]', 'CASCADE_RUN_STATUS_IDLE', 'root-1', 'research', '0001-01-01 00:00:00+00:00', 0),
             ('child-killed', '', '[\"file:///tmp/proj\"]', 'CASCADE_RUN_STATUS_IDLE', 'root-1', 'research', '0001-01-01 00:00:00+00:00', 1)",
            [],
        )
        .unwrap();

        let create_conv = |id: &str| {
            let c = rusqlite::Connection::open(home.join("conversations").join(format!("{}.db", id))).unwrap();
            c.execute_batch(
                "CREATE TABLE gen_metadata (idx INTEGER PRIMARY KEY, data BLOB);
                 CREATE TABLE steps (idx INTEGER PRIMARY KEY, metadata BLOB);
                 CREATE TABLE executor_metadata (idx INTEGER PRIMARY KEY, data BLOB);",
            )
            .unwrap();
            c
        };
        let parent_db = create_conv("root-1");
        parent_db.execute("INSERT INTO steps (idx, metadata) VALUES (0, ?1)", [step_meta_ts(1_700_000_000)]).unwrap();
        parent_db.execute("INSERT INTO steps (idx, metadata) VALUES (1, ?1)", [step_meta_ts(1_700_000_010)]).unwrap();
        parent_db.execute("INSERT INTO executor_metadata (idx, data) VALUES (0, ?1)", [vec![0x18u8, 1]]).unwrap();

        let child_db = create_conv("child-run");
        child_db.execute("INSERT INTO steps (idx, metadata) VALUES (0, ?1)", [step_meta_ts(1_700_000_020)]).unwrap();
        child_db.execute("INSERT INTO steps (idx, metadata) VALUES (1, ?1)", [step_meta_ts(1_700_000_030)]).unwrap();

        let killed_db = create_conv("child-killed");
        killed_db.execute("INSERT INTO steps (idx, metadata) VALUES (0, ?1)", [step_meta_ts(1_700_000_025)]).unwrap();

        let held: HashMap<String, i64> = [("root-1".to_string(), 77)].into_iter().collect();
        let mut logs = HashMap::new();
        let (threads, states, err) = snapshot_held(home, &held, &mut logs);
        assert_eq!(None, err);
        assert_eq!(3, threads.len());
        assert_eq!("done", states["root-1"].phase);
        assert_eq!("run", states["child-run"].phase);
        assert_eq!("running", states["child-run"].activity);
        assert_eq!(1_700_000_020.0, states["child-run"].phase_at);
        assert_eq!("stop", states["child-killed"].phase);
        assert_eq!("stopped", states["child-killed"].activity);

        // Once the child writes executor_metadata covering step 1, it finishes
        // and falls back to last_step_at even if last_modified_time stays zero.
        child_db.execute("INSERT INTO executor_metadata (idx, data) VALUES (0, ?1)", [vec![0x18u8, 1]]).unwrap();
        logs.clear();
        let (_, states, _) = snapshot_held(home, &held, &mut logs);
        assert_eq!("done", states["child-run"].phase);
        assert_eq!("complete", states["child-run"].activity);
        assert_eq!(1_700_000_030.0, states["child-run"].phase_at);
    }
}
