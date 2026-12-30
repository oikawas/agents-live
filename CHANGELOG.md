# Changelog

English | [日本語](CHANGELOG.ja.md)

User-facing changes, by version. Run `agents-live --version` to see which version you have.

## 0.7.1 (2026-12-30)

### Fixed

- Antigravity's `Weekly` and `5h` summary figures now read only the Gemini buckets (`gemini-weekly` and `gemini-5h`) so third-party (`3p`) quota usage does not mask Gemini's remaining limits.
- Stale Antigravity statusline cache entries whose weekly `reset_time` has already passed are now treated as expired (`Weekly --` / `5h --`) instead of showing last week's percentage and a >7-day elapsed reset time.

## 0.7.0 (2026-12-26)

### Changed

- Shell and command child rows (`ps`-discovered shells under Claude Code and Antigravity, Claude background `Bash` rows, and Codex `command_sessions`) are now hidden by default so only AI subagents are shown. Pass `--shells on` to include them.

### Fixed

- Even with `--shells on`, Claude Code's internal `git fsmonitor--daemon` watcher wrapper (`sh -c 'exec 3<&0; "$@" & watcher=$!; ...'`) is now ignored as an internal helper instead of appearing as a `RUN` child row.
- Added Anthropic standard-tier rates for `claude-opus-5-6` ($4.00 input / $0.20 cache read / $20.00 output per 1M tokens) and `claude-sonnet-5-6` ($2.00 input / $0.10 cache read / $10.00 output per 1M tokens).

## 0.6.1 (2026-12-20)

### Added

- Running shell and command processes spawned by Claude Code and Antigravity CLI sessions are now discovered via `ps` and shown as `RUN` child rows (`bash`, `zsh`, `shell`, etc.). This surfaces shells not covered by Claude's main transcript alone (such as `Monitor` loops, `!` commands, and subagent shells) as well as Antigravity's foreground and background `run_command` tasks, clearing as soon as the process exits.
- Running Codex background command sessions (`world_state.state.command_sessions` in the thread rollout) are now also shown as `RUN` `shell` child rows under their owning thread and cleared as soon as `CommandExecution` finishes or the session is removed.
- The Codex summary line now shows the latest remaining credit balance beside the 30-day credit spend, converted at 25 credits = $1 (e.g., `cr $57 rem $120`).
- The bottom hint line (`q / Esc / Ctrl-C to stop`) now right-aligns the version number (`v0.6.1`).

### Fixed

- Brightened the Antigravity group header/border (`border`) and summary header (`header`) blues for higher contrast on dark terminals.

- Running Antigravity subagents and main turns could flip to `DONE` / `IDLE` and disappear under `--hide-done`. Another Antigravity process's summary reconciliation can reset `conversation_summaries.db` to `IDLE` while a turn is still running; `agents-live` now also checks each conversation's own DB (`conversations/<conversation id>.db`) for steps beyond the last completed turn so running rows stay `RUN`.
- Antigravity child agents have empty `title` and `preview` fields and previously fell back to the first 8 characters of their conversation ID; `agents-live` now reads the subagent role name from the conversation summary and displays it as the task title.
- `agents-live install-statusline --antigravity` now writes `"enabled": true` to `statusLine` in `settings.json` (newer Antigravity CLI versions treat a missing `enabled` field as disabled, stopping quota cache updates). Re-running the command re-enables an already-hooked configuration.
- Untouched Antigravity quota buckets reporting Unix epoch (`1970-01-01T00:00:00Z`) as `reset_time` are now treated as having no reset time.
- Updated the Gemini model and pricing table with rates for `gemini-helium` (and unprefixed aliases such as `gemini-neon`, `gemini-carbon`, and `gemini-hydrogen`), `gemini-4-carbon`, `gemini-4-argon`, `gemini-3.8-flash`, `gemini-3.6-flash`, `gemini-3.1-pro`, and `gemini-3.1-flash-lite`, and stripped Antigravity's `-tiered-<effort>` suffixes (e.g. `gemini-helium-tiered-xhigh`, `gemini-4-hydrogen-tiered-high` / `xhigh`) before lookup so their usage is priced instead of flagging `+?`.
- Added OpenAI standard-tier rates for `gpt-6.3-astra` and `gpt-6.2-astra` ($8.00 input / $0.40 cached input / $40.00 output per 1M tokens).

## 0.5.0 (2026-11-23)

### Added

- The Antigravity summary line now shows the remaining weekly and 5-hour limits (`Weekly nn%`, `5h nn%`), and the top line shows the time since Antigravity's weekly reset. They need the Antigravity CLI's status line hooked with `agents-live install-statusline --antigravity` (`--uninstall` undoes it).

## 0.4.0 (2026-11-23)

### Added

- Support for Google's Antigravity CLI. Running conversations and the agents they start are shown as a third source (`ANTIGRAVITY`) alongside Codex and Claude, with status, title, model, effort, and tokens, and a summary line with the 30-day token count and an estimated cost at Gemini API rates. Use `--antigravity on|off` and `--antigravity-home PATH` to control it. Without an Antigravity CLI data directory, the display is the same as before.

### Fixed

- Added the rate for Codex's new model `gpt-6.2-sol`. It had no rate, so its usage was missing from the 30-day token count and cost, and the cost carried a `+?`.

## 0.3.1 (2026-11-17)

### Fixed

- Added the rate for Claude's new model `claude-fable-5-2` (Fable 5.2). It had no rate, so its usage was missing from the 30-day token count and cost, and the cost carried a `+?`.

## 0.3.0 (2026-11-01)

### Added

- When Codex credits are in use, the summary line now shows the last 30 days' credit spend after the cost, as in `cr $57`. It is worked out from the credit balance in your session records and converted at 25 credits = $1 (a provisional rate).

## 0.2.4 (2026-10-29)

### Fixed

- Added the rate for Codex's new model `gpt-6.1-terra`. It had no rate, so its usage was missing from the 30-day token count and cost, and the cost carried a `+?`.

## 0.2.3 (2026-10-20)

### Fixed

- A Claude subagent could stay RUN after it had finished. Claude Code occasionally records a subagent's completion notice without the ID this tool matched on; such notices now mark it DONE too.
- Added the rate for Claude's new model `claude-haiku-5-5` (Haiku 5.5). It had no rate, so its usage was missing from the 30-day token count and cost. Haiku 5.5 charges 5x for a request whose prompt is over 100K tokens, and that is now applied.
- Fixed the cache-read rate of `claude-sonnet-5-5` to $0.10/MTok (0.05x input); it was computed at $0.20.
- Added rates for `claude-opus-4-5` and `claude-sonnet-4-5`.

## 0.2.2 (2026-10-03)

### Fixed

- Added the rate for Codex's new model `gpt-6.1-sol`. It had no rate, so its usage was missing from the 30-day token count and cost, and the cost carried a `+?`.
- Added the rate for Claude's new model `claude-sonnet-5-5` (Sonnet 5.5).
- Claude Code records Haiku 4.5 under its dated name (`claude-haiku-4-5-20251001`), so Haiku usage was missing from the 30-day token count and cost. Dated names now count as the same model.

## 0.2.1 (2026-09-27)

### Fixed

- In 0.2.0, the subagents a Codex session left behind after its main thread ended were each shown as a separate group. They are now shown together as one group.

### Known issues

- The Codex 0.157 daemon (`codex app-server`) sometimes keeps a session's main thread or subagents after its terminal has been closed. Until it lets go, the ended session keeps showing as `IDLE` or `DONE`. This is on the Codex side, so we are waiting for a Codex fix.

## 0.2.0 (2026-09-27)

### Changed

- Since Codex 0.157, a single daemon (`codex app-server`) runs every session. Separate sessions used to be shown together under one PID group; each session now gets its own group, with `app-server <PID>` in its header.

### Added

- `agents-live --version` (`-V`) prints the version.

### Known issues

- Since Codex 0.157, a session whose terminal has been closed keeps showing as `IDLE` for as long as the daemon holds its thread.

## 0.1.0 (2026-09-27)

- First public release.

The Japanese changelog ([CHANGELOG.ja.md](CHANGELOG.ja.md)) is the source document; this English version is a translation of it.
