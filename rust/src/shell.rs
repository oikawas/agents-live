//! Discovers live shell / command child processes spawned by running Claude Code
//! and Antigravity CLI sessions via a single `ps` snapshot. This catches shells
//! that are not reflected in a session's main transcript or summary DB — such as
//! Claude `Monitor` loops, `!` commands, subagent shells, manually backgrounded
//! commands, and Antigravity foreground/background `run_command` tasks — and
//! drops them the moment the OS process exits.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, PartialEq)]
pub struct LiveShell {
    pub pid: i64,
    pub ppid: i64,
    /// Short label for the name column (e.g. "bash", "zsh", "shell").
    pub name: String,
    /// Human-readable one-line command summary for the task column.
    pub command: String,
    pub elapsed_secs: f64,
}

const SHELL_NAMES: [&str; 8] = ["bash", "zsh", "sh", "fish", "dash", "ksh", "tcsh", "csh"];

/// Parse `ps` `etime` (`MM:SS`, `HH:MM:SS`, or `DD-HH:MM:SS`) into seconds.
pub fn parse_etime(raw: &str) -> Option<f64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let (days, rest) = match s.split_once('-') {
        Some((d, r)) => (d.parse::<u64>().ok()?, r),
        None => (0, s),
    };
    let parts: Vec<u64> = rest.split(':').map(|p| p.parse::<u64>().ok()).collect::<Option<_>>()?;
    let secs = match parts.as_slice() {
        [m, s] => m * 60 + s,
        [h, m, s] => h * 3600 + m * 60 + s,
        _ => return None,
    };
    Some((days * 86400 + secs) as f64)
}

fn first_token(s: &str) -> (&str, &str) {
    let trimmed = s.trim_start();
    match trimmed.find(char::is_whitespace) {
        Some(idx) => (&trimmed[..idx], trimmed[idx..].trim_start()),
        None => (trimmed, ""),
    }
}

fn basename(path: &str) -> &str {
    Path::new(path).file_name().and_then(|s| s.to_str()).unwrap_or(path)
}

fn is_shell_binary(bin: &str) -> bool {
    let base = basename(bin).trim_start_matches('-').to_lowercase();
    SHELL_NAMES.iter().any(|&sh| sh == base)
}

fn is_ignored_helper(args: &str) -> bool {
    let (exe, _) = first_token(args);
    let base = basename(exe).to_lowercase();
    if base == "caffeinate" || base == "agents-live" {
        return true;
    }
    // Never show our own statusLine hook invocation.
    if args.contains("agents-live") && args.contains("statusline") {
        return true;
    }
    // Ignore internal git fsmonitor daemon wrappers (e.g. Claude Code's
    // `sh -c 'exec 3<&0; "$@" & watcher=$!; (read -r _ <&3; kill 0) & stopper=$!; ... git ... fsmonitor--daemon run'`).
    if args.contains("fsmonitor--daemon")
        || (args.contains("exec 3<&0;") && args.contains("watcher=$!") && args.contains("stopper=$!"))
    {
        return true;
    }
    false
}

/// Strip leading `cd <dir> && ` so the actual command is visible first in
/// narrow task columns, and collapse newlines/excess whitespace into one line.
fn clean_command(raw: &str) -> String {
    let mut s = raw.trim();
    // Unwrap matching outer single or double quotes when the whole command is
    // quoted (e.g. Claude's `eval '...'`).
    if s.len() >= 2 && ((s.starts_with('\'') && s.ends_with('\'')) || (s.starts_with('"') && s.ends_with('"'))) {
        s = &s[1..s.len() - 1];
    } else if let Some(rest) = s.strip_prefix('\'') {
        // `ps` may truncate very long args before the closing quote.
        s = rest;
    }
    let unescaped = s.replace("'\"'\"'", "'").replace("'\\''", "'");
    let first_line = unescaped
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let stripped = strip_leading_cd(first_line);
    // Trim common trailing redirections Claude appends to eval commands.
    let trimmed = stripped
        .trim_end_matches("< /dev/null")
        .trim_end_matches("</dev/null")
        .trim_end()
        .trim_end_matches('\'')
        .trim();
    // Shorten a full path on the leading executable for readability.
    let (head, tail) = first_token(trimmed);
    if head.starts_with('/') {
        let base = basename(head);
        if tail.is_empty() {
            base.to_string()
        } else {
            format!("{} {}", base, tail)
        }
    } else {
        trimmed.to_string()
    }
}

fn strip_leading_cd(cmd: &str) -> &str {
    let trimmed = cmd.trim_start();
    if !trimmed.starts_with("cd ") {
        return trimmed;
    }
    if let Some(idx) = trimmed.find(" && ") {
        let after = trimmed[idx + 4..].trim_start();
        if !after.is_empty() {
            return after;
        }
    }
    trimmed
}

/// Extract `(shell_name, command)` from a Claude Code child process.
/// Claude executes every shell command through `<shell> -c ...` (typically
/// sourcing a snapshot and ending in `&& eval '<cmd>'`), while non-shell
/// helpers like `caffeinate` or LSP servers (`rust-analyzer`) are ignored.
pub fn extract_claude_shell(args: &str) -> Option<(String, String)> {
    if is_ignored_helper(args) {
        return None;
    }
    let (exe, rest) = first_token(args);
    if !is_shell_binary(exe) {
        return None;
    }
    let shell_name = basename(exe).trim_start_matches('-').to_lowercase();
    // Only match non-interactive `-c` invocations.
    let cmd_part = if let Some(idx) = rest.find(" && eval ") {
        &rest[idx + " && eval ".len()..]
    } else if let Some(after_c) = rest.strip_prefix("-c ").or_else(|| {
        rest.find(" -c ").map(|i| &rest[i + 4..])
    }) {
        after_c
    } else {
        return None;
    };
    let cleaned = clean_command(cmd_part);
    if cleaned.is_empty() {
        return None;
    }
    Some((shell_name, cleaned))
}

/// Extract `(shell_name, command)` from an Antigravity CLI child process.
/// Antigravity spawns `run_command` tasks either via `<shell> -c ...`, via
/// `sandbox-exec ... <shell> -c ...`, or directly when the shell execs a
/// single command.
pub fn extract_antigravity_shell(args: &str) -> Option<(String, String)> {
    if is_ignored_helper(args) {
        return None;
    }
    let (exe, rest) = first_token(args);
    if exe.is_empty() {
        return None;
    }
    let base = basename(exe).trim_start_matches('-').to_lowercase();
    // Unwrap `sandbox-exec -f <profile> <actual command...>` if present.
    let effective = if base == "sandbox-exec" {
        if let Some(idx) = rest.find(" -c ") {
            // Find the shell token right before ` -c `.
            let before = rest[..idx].trim_end();
            let sh_start = before.rfind(char::is_whitespace).map(|i| i + 1).unwrap_or(0);
            &rest[sh_start..]
        } else {
            args
        }
    } else {
        args
    };

    let (eff_exe, eff_rest) = first_token(effective);
    if is_shell_binary(eff_exe) {
        let shell_name = basename(eff_exe).trim_start_matches('-').to_lowercase();
        let cmd_part = eff_rest
            .strip_prefix("-c ")
            .or_else(|| eff_rest.find(" -c ").map(|i| &eff_rest[i + 4..]))
            .unwrap_or(eff_rest);
        let cleaned = clean_command(cmd_part);
        if cleaned.is_empty() {
            return None;
        }
        return Some((shell_name, cleaned));
    }

    let cleaned = clean_command(effective);
    if cleaned.is_empty() {
        return None;
    }
    Some(("shell".to_string(), cleaned))
}

/// Parse `ps -ww -eo pid=,ppid=,etime=,args=` output into `parent_pid -> shells`.
pub fn parse_ps_shells(
    ps_output: &str,
    claude_pids: &HashSet<i64>,
    agy_pids: &HashSet<i64>,
) -> HashMap<i64, Vec<LiveShell>> {
    let mut by_parent: HashMap<i64, Vec<LiveShell>> = HashMap::new();
    for line in ps_output.lines() {
        let mut iter = line.split_whitespace();
        let pid: i64 = match iter.next().and_then(|s| s.parse().ok()) {
            Some(p) => p,
            None => continue,
        };
        let ppid: i64 = match iter.next().and_then(|s| s.parse().ok()) {
            Some(p) => p,
            None => continue,
        };
        let is_claude = claude_pids.contains(&ppid);
        let is_agy = agy_pids.contains(&ppid);
        if !is_claude && !is_agy {
            continue;
        }
        let etime_str = match iter.next() {
            Some(e) => e,
            None => continue,
        };
        let elapsed_secs = match parse_etime(etime_str) {
            Some(s) => s,
            None => continue,
        };
        // Locate the start of `args` in the original line after the 3rd column.
        let args = match nth_column_tail(line, 3) {
            Some(a) if !a.is_empty() => a,
            _ => continue,
        };
        let extracted = if is_claude {
            extract_claude_shell(args)
        } else {
            extract_antigravity_shell(args)
        };
        if let Some((name, command)) = extracted {
            by_parent.entry(ppid).or_default().push(LiveShell {
                pid,
                ppid,
                name,
                command,
                elapsed_secs,
            });
        }
    }
    for list in by_parent.values_mut() {
        list.sort_by_key(|s| s.pid);
    }
    by_parent
}

fn nth_column_tail(line: &str, col_index: usize) -> Option<&str> {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    for _ in 0..col_index {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
    }
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i < bytes.len() {
        Some(&line[i..])
    } else {
        None
    }
}

/// Run a single `ps` snapshot to discover live shell children of the given
/// Claude Code and Antigravity CLI PIDs. Returns an empty map if `ps` fails or
/// no target PIDs are active.
pub fn discover_child_shells(
    claude_pids: &HashSet<i64>,
    agy_pids: &HashSet<i64>,
) -> HashMap<i64, Vec<LiveShell>> {
    if claude_pids.is_empty() && agy_pids.is_empty() {
        return HashMap::new();
    }
    let output = match Command::new("ps")
        .args(["-ww", "-eo", "pid=,ppid=,etime=,args="])
        .output()
    {
        Ok(o) if o.status.success() => o,
        _ => return HashMap::new(),
    };
    parse_ps_shells(&String::from_utf8_lossy(&output.stdout), claude_pids, agy_pids)
}

/// True if a `ps`-discovered shell command corresponds to a Claude `Bash`
/// child row already tracked via the JSONL transcript, so we do not show both.
pub fn matches_tracked_bash(shell_cmd: &str, tracked_commands: &[String]) -> bool {
    let needle = clean_command(shell_cmd);
    if needle.is_empty() {
        return false;
    }
    tracked_commands.iter().any(|tracked| {
        let t = clean_command(tracked);
        !t.is_empty() && (t == needle || t.starts_with(&needle) || needle.starts_with(&t))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_macos_ps_etime_formats() {
        assert_eq!(Some(131.0), parse_etime("02:11"));
        assert_eq!(Some(3731.0), parse_etime("01:02:11"));
        assert_eq!(Some(2.0 * 86400.0 + 3731.0), parse_etime("2-01:02:11"));
        assert_eq!(None, parse_etime(""));
        assert_eq!(None, parse_etime("invalid"));
    }

    #[test]
    fn extracts_claude_snapshot_and_plain_shells_while_ignoring_helpers() {
        let snapshot_cmd = "/opt/homebrew/bin/bash -c source /tmp/snapshot-bash-1.sh 2>/dev/null || true && eval 'cd /tmp/proj && cargo test --all' < /dev/null";
        assert_eq!(
            Some(("bash".to_string(), "cargo test --all".to_string())),
            extract_claude_shell(snapshot_cmd)
        );
        assert_eq!(
            Some(("zsh".to_string(), "make test".to_string())),
            extract_claude_shell("/bin/zsh -c make test")
        );
        // Non-shell helpers, statusline hook, and internal fsmonitor watchers are ignored.
        assert_eq!(None, extract_claude_shell("caffeinate -i -t 300"));
        assert_eq!(None, extract_claude_shell("/opt/bin/rust-analyzer"));
        assert_eq!(None, extract_claude_shell("/bin/sh -c /opt/bin/agents-live statusline ''"));
        assert_eq!(
            None,
            extract_claude_shell(
                "/bin/sh -c exec 3<&0; \"$@\" & watcher=$!; (read -r _ <&3; kill 0) & stopper=$!; wait $watcher; kill $stopper sh /opt/homebrew/bin/git -c gc.auto=0 fsmonitor--daemon run"
            )
        );
        // Even if `ps` truncates long args before `fsmonitor--daemon`, the wrapper signature is still ignored.
        assert_eq!(
            None,
            extract_claude_shell(
                "/bin/sh -c exec 3<&0; \"$@\" & watcher=$!; (read -r _ <&3; kill 0) & stopper=$!; wait $watcher"
            )
        );
    }

    #[test]
    fn extracts_antigravity_direct_sandboxed_and_shell_commands() {
        assert_eq!(
            Some(("zsh".to_string(), "cargo test".to_string())),
            extract_antigravity_shell("sandbox-exec -f /tmp/p.sb /bin/zsh -c 'cargo test'")
        );
        assert_eq!(
            Some(("shell".to_string(), "python3 script.py --flag".to_string())),
            extract_antigravity_shell("/opt/bin/python3 script.py --flag")
        );
        assert_eq!(None, extract_antigravity_shell("/opt/bin/agents-live statusline ''"));
        assert_eq!(None, extract_antigravity_shell("caffeinate -i -t 300"));
    }

    #[test]
    fn parses_ps_output_for_claude_and_antigravity_parents() {
        let ps = "\
  101  1000  02:11 /opt/homebrew/bin/bash -c source /tmp/snap.sh && eval 'cargo test -p app'
  102  1000  10:00 caffeinate -i -t 300
  103  1000  00:01 /bin/sh -c /opt/bin/agents-live statusline ''
  201  2000  00:45 /opt/bin/python3 /tmp/run.py
  301  9999  05:00 /bin/zsh -c unrelated
";
        let claude: HashSet<i64> = [1000].into_iter().collect();
        let agy: HashSet<i64> = [2000].into_iter().collect();
        let map = parse_ps_shells(ps, &claude, &agy);
        assert_eq!(2, map.len());
        assert_eq!(1, map[&1000].len());
        assert_eq!("bash", map[&1000][0].name);
        assert_eq!("cargo test -p app", map[&1000][0].command);
        assert_eq!(131.0, map[&1000][0].elapsed_secs);
        assert_eq!(1, map[&2000].len());
        assert_eq!("shell", map[&2000][0].name);
        assert_eq!("python3 /tmp/run.py", map[&2000][0].command);
    }

    #[test]
    fn dedup_matches_tracked_bash_commands() {
        let tracked = vec!["cd /tmp/proj && cargo test --all".to_string()];
        assert!(matches_tracked_bash("cargo test --all", &tracked));
        assert!(matches_tracked_bash("cargo test", &tracked));
        assert!(!matches_tracked_bash("npm run dev", &tracked));
    }
}
