# Hersir Slim first version: implementation plan

> **For agentic workers:** this plan is executed natively in one session, task by task, with a fresh reviewer at the
> end. Steps use checkbox (`- [ ]`) syntax for tracking; tick them as they land.

**Goal:** a working first version of Hersir Slim on Claude Code: one chat with the Chief, one coordinator per
project, checks from `hersir.md`, memory, usage, the timed check and the MCP door.

**Architecture:** one Rust program, `hersir-slim`. `serve` runs the background program: SQLite, an HTTP API with a
live event stream on 127.0.0.1, and the orchestrator that starts Claude Code sessions. `mcp` is a stdio MCP server
that forwards tool calls to it. The chat page (React) is built into the program and served by it.

**Tech stack:** Rust (tokio, axum, rusqlite bundled, serde, clap, rust-embed); React 19, Vite, TypeScript;
Playwright for screenshots; a fake `claude` in Python for tests.

**Spec:** `docs/superpowers/specs/2026-12-10-hersir-slim-design.md`

## Global constraints

- Program name `hersir-slim`; MCP server name `hersir-slim`; data in `$HERSIR_SLIM_HOME`, else
  `~/.local/share/hersir-slim`; config in `~/.config/hersir-slim`. Never read or write Hersir's own data.
- Start only the unmodified `claude` from `PATH` (or `$HERSIR_SLIM_CLAUDE_BIN`, for tests). Never read or store a
  login. Never pass `--permission-mode`, `--strict-mcp-config`, `--setting-sources` or a flag that skips checks.
- The only things added to a session: `--mcp-config` with Hersir Slim's own server and `--allowedTools` for its own
  tools (Chief only), `--append-system-prompt` with the role's instructions, `--add-dir` for the uploads folder,
  `--permission-prompt-tool stdio` so the CLI's own questions reach the chat, and `--model`/`--effort` when picked.
- Clear `CLAUDECODE`, `CLAUDE_CODE_*` (except the sign-in ones), `CLAUDE_PID` and `CLAUDE_EFFORT` from a session's
  environment; keep `CLAUDE_CONFIG_DIR`.
- The HTTP server binds 127.0.0.1 only, wants a token on every `/api` call, and refuses a foreign `Origin`.
- Every tool call answers at once; long work runs in the background.
- No approvals, allowed-command lists or permission modes of Hersir Slim's own.
- Tests never start the real `claude`; real runs are separate, on throwaway repositories only.

## How Claude Code is driven (checked on 2.1.341)

```
claude -p --input-format stream-json --output-format stream-json --verbose --include-partial-messages
       --permission-prompt-tool stdio (--session-id <uuid> | --resume <uuid>) [--model m] [--effort e] ...
stdin  {"type":"control_request","request_id":"init","request":{"subtype":"initialize"}}
stdin  {"type":"user","message":{"role":"user","content":[{"type":"text","text":"..."}]}}
stdout system/init, stream_event (text deltas), assistant, user (tool results), system/*, result
stdout {"type":"control_request","request_id":R,"request":{"subtype":"can_use_tool","tool_name","input","description","permission_suggestions"}}
stdin  {"type":"control_response","response":{"subtype":"success","request_id":R,"response":{"behavior":"allow","updatedInput":{...}}}}   (or {"behavior":"deny","message":"..."})
stdin  {"type":"control_request","request_id":"stop","request":{"subtype":"interrupt"}}          to stop a turn
```

The `result` line carries `result`, `session_id`, `usage` (main session), `modelUsage` (per model, with sub-agents),
`total_cost_usd`, `duration_ms`, `subagent_stats`, `permission_denials`. Stdin is closed after `result`.

## Review focus

1. A coordinator's answer without a result block: one nudge, then "no result"; never a hang.
2. Claude Code missing, not signed in, or exiting with an error: the chat says so in plain words.
3. The program restarted while sessions were working: those jobs are marked interrupted and the Chief is told.
4. A project folder with changes that are not the coordinator's, or not a Git checkout: refused with the reason.
5. Two Chief turns at once (a message while a wake runs): they queue, in order, and none is lost.

## Files

```
Cargo.toml                       workspace
crates/hersir-slim/
  src/main.rs                    command line: serve, mcp, open, status, add, say
  src/lib.rs, app.rs             wiring: App { db, bus, paths, settings }
  src/paths.rs                   data, config, token, port, uploads, memory, chief folder
  src/db.rs                      open, migrate, small typed queries
  src/switches.rs                hersir.md and the computer's hersir.md
  src/git.rs                     default branch, show at ref, fetch, head, ancestors, init, clone
  src/projects.rs                add, start from zero, scan projects-in
  src/provider/{mod.rs,claude.rs}  detect, models, run one turn, events, control protocol
  src/blocks.rs                  <hersir-result> and <hersir-check>
  src/prompts.rs                 the Chief's brief, role instructions, hand-over, wake texts
  src/session.rs                 one turn of a role: run it, record the run, publish activity
  src/chief.rs                   the Chief's queue, @project, turns, streaming to the chat
  src/jobs.rs                    the job state machine: ask, result, checks, deliver, merged
  src/tools.rs                   the Chief's tools: definitions and what each does
  src/mcp.rs                     stdio MCP server that forwards to the program
  src/memory.rs, usage.rs, timer.rs, events.rs, http.rs
  tests/                         integration tests with tests/fake_claude.py
ui/                              the chat page (Vite, React, TypeScript), built into ui/dist
```

## Tasks

- [x] **0. Probe Claude Code** (flags, events, permission questions, nested runs).
- [x] **1. Skeleton.** Workspace, crate, `paths`, `db` with all tables, `events`, `app`. Test: a fresh data folder
  migrates and reopens.
- [x] **2. Switches and Git.** `switches::parse(text) -> (Switches, Vec<String>)`, `ComputerSettings`,
  `git::*`, `switches::for_project(folder)` in the order remote default, local default, working file. Tests: every
  key, unknown key warns, defaults, the read order on a temp repository.
- [x] **3. Projects.** `projects::add(folder, repo)`, `projects::create(folder, repo)`, `projects::scan()`. Tests:
  add an existing checkout, refuse a non-checkout, create from zero writes and commits `hersir.md`, scan finds a
  folder with `hersir.md`.
- [x] **4. Claude provider.** `provider::claude::run_turn(TurnSpec, on_event) -> TurnOutcome`, the event parser,
  the environment, questions and stop. `tests/fake_claude.py` plays scripted answers. Tests: text deltas, the
  result with usage and sub-agent split, a question answered, a stop, a missing program, a failing exit.
- [x] **5. Blocks and prompts.** `blocks::parse_result`, `blocks::parse_check`, the role texts. Tests: each status,
  a missing block, a block with other text around it.
- [x] **6. Sessions, runs and usage.** `session::run(role, project, job, prompt)` records a run with tokens split by
  role; `usage::report(from, to)`. Tests on the fake.
- [x] **7. Tools and the MCP door.** `tools::list()`, `tools::call(app, name, args)`, `mcp` over stdio. Tests:
  initialize, tools/list, tools/call through a running program.
- [x] **8. The Chief.** Queue, `@project` state, a turn that streams into the chat, your message carried to
  `ask_coordinator`, uploads. Tests: a message makes a Chief answer; a second message queues.
- [x] **9. Jobs.** Ask, result, question and answer, checks with rounds, deliver (pull request, merge), merged on
  fetch, restart recovery. Tests: each path on the fake, with a temp repository.
- [x] **10. Wake and timer.** Events wake the Chief; the timed check finds silence, dead sessions and waiting jobs,
  and says nothing when nothing is new.
- [x] **11. Memory.** List, read, write, search, refuse a secret.
- [x] **12. HTTP API and events.** State, messages, send, upload, stop, usage, add project, picker, questions, clear
  chat, the event stream; token and origin checks. Tests with the fake.
- [x] **13. The chat page.** One chat, `@`, the side strip, work in progress with open and stop, the picker,
  attachments, questions, usage, add project, search. Checked by screenshots against the fake.
- [x] **14. Real runs.** Two throwaway repositories with local remotes: a job from chat to tested branch on real
  Claude Code; a question; a failing check; usage numbers. Fix what breaks.
- [x] **15. README and review.** How to start, what works, what does not. A fresh reviewer on the whole branch
  (19 findings; fixed, or listed in the README under "What doesn't yet").
- [ ] **Stretch.** Codex as a provider; a Tauri window. (Not done. Done instead, for speed: the Chief's CLI
  process is kept between messages and started when the page opens.)
