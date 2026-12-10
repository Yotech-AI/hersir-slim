# Hersir Slim

One chat with a Chief. The Chief hands your requests to a coordinator per project: a coding CLI session in that
project's folder that designs, builds and tests, with a tester that checks each finished commit. You talk to the
Chief only.

It adds no settings, rules or permissions of its own. Every session it starts is your own coding CLI with your own
setup: your MCP servers, skills, plugins, hooks, permission mode and rules.

> First version, built in one night (2026-12-10). It runs on Claude Code. See [What works](#what-works) and
> [What doesn't yet](#what-doesnt-yet) before you lean on it.

## Start

You need Rust, Node and `claude` (signed in) on your PATH.

```sh
cd ui && npm install && npm run build && cd ..   # the chat page, built into the program
cargo build --release
./target/release/hersir-slim open                # starts it in the background and opens the chat
```

`hersir-slim open` opens the chat in a window of its own when Chromium, Chrome, Brave or Edge is installed, and
otherwise as a tab in your browser (`--browser` forces the tab; `--print` only prints the address, which works once
and for a minute, after which the browser remembers the way in). To have `hersir-slim` on your PATH:
`cargo install --path crates/hersir-slim`.

Other commands: `hersir-slim status`, `hersir-slim add <folder> [--repo <address>] [--create]`,
`hersir-slim say <text>`, `hersir-slim stop`, `hersir-slim serve` (in the foreground, with its log).

## The first five minutes

1. **Add a project.** Tell the Chief: "add ~/Herd/shop-web". Or use "Add project" in the side strip, or
   `hersir-slim add ~/Herd/shop-web`. A project is a Git checkout; give a repository address too and it is cloned.
   "Start from zero" makes a new folder and repository with a first `hersir.md`.
2. **Ask for something.** `@shop-web add a dark mode switch to the header`. The `@` only tells the Chief which
   project you mean; you never talk to a coordinator yourself. Your words and attachments reach the coordinator
   exactly as you wrote them, next to what the Chief adds.
3. **Watch or walk away.** A line above the text box shows each project that is working; open it to see what its
   coordinator does, or stop it. The Chief tells you when the work is finished and checked, when a coordinator asks
   something, and when something failed.

To pick up every project in a folder at once, tell the Chief "pick up projects from ~/Herd": every checkout there
that has a `hersir.md` becomes a project.

**The coordinator works in the project's folder itself.** It makes a branch per job (`hersir/<name>`) from the
up-to-date default branch, whatever branch the folder was on, commits there and leaves the folder on that branch.
Don't work in the same folder while it does. A new job is refused when the folder holds uncommitted changes, until
you say what to do with them. A project works on one job at a time: what you ask while its coordinator is busy joins
the job in progress.

The default branch is found once, when the project is added: what the remote says, else `main` or `master`, else the
branch the folder is on at that moment. So add a project while it is on its default branch if it has no remote and
calls that branch something else.

## hersir.md

A project's switches live in `hersir.md` in its repository. Only `- key: value` lines are read; the rest of the
file is yours.

| Key | Default | On means |
|---|---|---|
| `testing` | on | A tester checks each finished commit |
| `pentest` | off | A pentester checks each finished commit |
| `sub-agents` | on | The coordinator may use its CLI's sub-agents |
| `pull-requests` | on | After the checks, the coordinator pushes the branch and opens a pull request |
| `merge` | off | After the checks, the coordinator merges its work into the default branch itself |
| `issues` | off | The coordinator may read the repository's issues |

```markdown
- testing: on
- pentest: off
- pull-requests: on
- merge: off
```

The file is read from the remote's default branch as last fetched, else the local default branch. The file in the
folder counts only before the first commit, or while the default branch is checked out. A work branch can therefore
not switch its own checks off: a switch changes when the commit that changes it is merged. Without the file, the
defaults apply.

This computer has a file in the same format, `~/.config/hersir-slim/hersir.md`:

```markdown
- check-every: 15          minutes between the Chief's timed checks (5 to 1440, or off)
- working-at-once: 3       how many coordinators and testers may work at the same time
- projects-in: ~/Herd      checkouts here with a hersir.md are picked up as projects
- pentest: on              a switch here is the default for projects that don't set it
```

At a timed check the Chief looks at where things stand: every time while work is under way, and once for what only
waits for you (a question, a failure), until that changes. With nothing under way or waiting it isn't woken.

## How a job goes

1. The Chief hands the coordinator the request. One job is one branch.
2. The coordinator works and ends with a result: finished (with the commit), a question, or failed.
3. With `testing` on, a tester (a fresh session, same folder) checks the finished commit; with `pentest` on, a
   pentester after it. A check counts only when the folder ends as it started: the same commit, no tracked file
   changed (a checker that left something changed is asked once to put it back). Findings go back to the
   coordinator. After three failed rounds the job waits for you. New files that are in no commit are asked about
   once before the checks, so that what is checked is what gets pushed.
4. After the checks the coordinator pushes and opens a pull request, or merges, as `hersir.md` says. Hersir Slim
   itself only reads from a remote: `git fetch`, and when a project is added `git clone` or a question about the
   default branch. Those calls use your own Git and ssh setup, never ask for a password, and give up after a while.
5. The Chief tells you. When the pull request is merged, the next timed check sees it.

A question from a coordinator goes to the Chief, who answers it from what you said earlier or asks you.

Stop (in the working line, or "stop shop-web") ends the coordinator's or checker's CLI and everything it started,
also when the job was still waiting for a free place. A line in the chat says where the half-done work was left.
`hersir-slim stop` stops the sessions that are working and then the program; their jobs wait, and the Chief is told
at the next start.

## In another app, over MCP

Everything the Chief can do is a tool of the MCP server `hersir-slim mcp`. Add it to Claude Desktop, Claude Code or
any MCP client and talk to it there:

```sh
claude mcp add hersir-slim -- /path/to/hersir-slim mcp
```

It starts the program when it isn't running. An outside client isn't woken when a coordinator finishes; it asks with
`get_updates`. The Chief in the chat window always acts on what happens, whichever client asked for the work.

These tools are the Chief's. With `hersir-slim mcp` among your own servers, a coordinator's or checker's session is
given none of them.

## Your CLI's setup is left alone

- Sessions are started with the unmodified `claude` from your PATH, signed in as you. They run with the environment
  of the shell you started Hersir Slim from, so with more than one account (`CLAUDE_CONFIG_DIR`), start it from the
  shell that has the account you want.
- Hersir Slim never passes a permission mode, never narrows your MCP servers or settings, and never skips a check.
  It adds: its own tools for the Chief (`--mcp-config`, on top of your servers, and `--allowedTools` for those tools
  only, so the Chief's own tools don't ask), each role's instructions (`--append-system-prompt`), the folder with
  your attachments (`--add-dir`), the model and effort you picked, and `--permission-prompt-tool stdio`, which sends
  the questions your CLI would ask in a terminal to the chat instead.
- When your CLI asks permission for something, the question appears in the chat with Allow, Always allow and Deny.
  The answer goes back to your CLI; Hersir Slim keeps no rules. You can also answer in words; the Chief then passes
  your answer on for that one time. It can't answer for you, and "always" is only yours to click.
- Your hooks, skills and plugins run in these sessions as they do in your terminal. Nobody sits in a coordinator's
  session, so it is told to decide for itself where a skill would wait for a person's approval, and to say what it
  decided.
- The Chief has a memory of Markdown notes (`~/.local/share/hersir-slim/memory/`). Coordinators use your CLI's own
  memory. A note that looks like a key or password is refused.

## Time and tokens

"Usage" in the side strip shows minutes, tokens and cost per project and per role (Chief, coordinator, sub-agents,
tester, pentester), as your CLI reports them. Cost is the CLI's own figure at API prices; on a subscription it is
not what you pay. Ask the Chief for it too: "what did shop-web cost this week?"

## Where things are

| What | Where |
|---|---|
| The chat, jobs, usage (SQLite) | `~/.local/share/hersir-slim/hersir-slim.db` |
| The Chief's memory | `~/.local/share/hersir-slim/memory/` |
| Attachments | `~/.local/share/hersir-slim/uploads/` |
| The log | `~/.local/share/hersir-slim/logs/serve.log` |
| This computer's settings | `~/.config/hersir-slim/hersir.md` |

`HERSIR_SLIM_HOME=<folder>` puts all of it in one folder, for a second copy or a test. One program runs per data
folder; a second start is refused.

The program listens on `127.0.0.1` only, and its data folder is readable by you alone. Every call needs a token
that never appears in an address or on a command line: `hersir-slim open` puts a code in the address that works once,
and the page trades it for the token. An attachment's address is its own key. Calls from another website's page are
refused.

## What works

Checked by automated tests against a stand-in for Claude Code (`cargo test`, 49 tests; `npm run check` in `ui/`,
30 checks of the page), and with the real Claude Code on throwaway repositories, through the real page in a headless
browser: a first run from an empty data folder, jobs with a failed and a passed check, a coordinator's question
answered through the Chief, a merge to a local remote, two projects at once, stop, a picture, and the timed check.
Not tried for real: a pull request on GitHub (`gh pr create` is the coordinator's own doing), a real permission
question from the CLI (the stand-in's is tested), and `hersir-slim open` putting a window on a screen.

A second reader went through the whole program at the end and found 19 things, from a `stop` that didn't stop while
the page was open to a work branch that could switch its own checks off. They are fixed, with a test each where one
could be written; the ones that are not are in the list below.

- One chat with the Chief: streaming answers, attachments, `@project`, stop, search, clear. The Chief's CLI
  process is kept between messages and started when the page opens, so an answer begins in about a second.
- Projects: add an existing checkout, clone, start from zero, pick up by `hersir.md`.
- The job loop: coordinator, tester, pentester, three rounds, questions and answers, follow-ups while busy,
  push and pull request or merge as `hersir.md` says, merged seen on fetch.
- All six switches, read from the merged copy of `hersir.md`.
- The CLI's own permission questions, answered from the chat.
- Model and effort picker for the Chief, from the list your Claude Code gives.
- Time, tokens and cost per project and role, sub-agents apart.
- The Chief's memory; the timed check; picking up after a restart.
- `hersir-slim mcp` for other apps.

## What doesn't yet

- **Only Claude Code.** Codex, Grok Build and OpenCode are listed in the picker when installed, greyed out.
  Antigravity is not in this version.
- **No phone, no Hersir Cloud.** Parked.
- **One folder per project.** The coordinator works in your checkout, not in a separate worktree.
- **The window is a browser window**, not a native one (Tauri is the plan).
- **Linux only so far.** Nothing is known to be Linux-only, but nothing else was tried.
- **One job at a time per project.** A request for a project that is busy joins the job in progress instead of
  waiting in line as a job of its own.
- Work counts as merged when the checked commit is in the default branch (a squash or rebase of it too). A branch
  that grew after its check and was then squashed stays "in review"; checking a branch again when it moves isn't
  built.
- Every coordinator and checker can read the whole attachments folder, not only the files of its own project.
- A session that waits for your answer to a permission question keeps its working place (`working-at-once`).
- A CLI that goes silent keeps its turn until you stop it.
- Messages that were still waiting for the Chief when the program stopped aren't answered after the restart; send
  them again.
- The chat's history is kept forever; a long Chief session relies on your CLI's own compaction.
- A coordinator's model is set when its project is added (the Chief's at that moment) and changed by telling the
  Chief; there is no picker per project.

## Working on it

```sh
cargo test                      # unit tests, and the whole loop against tests/fake_claude.py
cd ui && npm run dev            # the page against a mock of the API
```

`docs/api.md` is the local API the page uses. `docs/superpowers/specs/` has the design,
`docs/superpowers/plans/` the plan this version was built from.
