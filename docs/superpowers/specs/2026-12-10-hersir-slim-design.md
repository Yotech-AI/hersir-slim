# Hersir Slim: design

Date: 2026-12-10. Status: approved by the owner on 2026-12-10, with the additions marked "added" below. The first
version is being built; `README.md` says what works.

## Why

Hersir's idea is strong: one main agent, the Chief, that you talk to and that manages several projects, with the
design, build and test work done by coding CLIs such as Claude Code and Codex. The current app
([Yotech-AI/hersir](https://github.com/Yotech-AI/hersir)) has grown heavy around that idea: about 250,000 lines of
Rust including tests, 272 commands between window and core, about 40 database tables, 49 Chief tools and 7 settings
tabs, plus a board, an editor, a terminal app, its own MCP server management and its own permission rules. The
settings and permissions get in the way.

Hersir Slim is a fresh start that keeps the idea and drops the weight. It is one chat that looks and feels like the
chat apps of the frontier labs, is very fast, needs almost no setup, and uses everything the coding CLIs already
have.

## Goals

1. **One chat, with the Chief only.** You never talk to a coordinator yourself: everything goes through the Chief.
   That is the whole point. No threads, no chat list.
2. **The Chief** coordinates all projects. `@project` in a message tells the Chief which project you mean, so it
   can pass your instructions on faster.
3. **One coordinator session per project**, which works with the CLI's own sub-agents.
4. **A provider and model picker in the chat**, as in the labs' chat apps. It lists the coding CLIs found on this
   computer and their models, and switching is one click.
5. **Memory** for the Chief.
6. **Time and tokens** per project, split by role: Chief, coordinator, sub-agents, tester, pentester.
7. **Checks per project**, switched on or off in a file in the repository: testing, pentest, sub-agents.
8. **The Chief checks the coordinators** every x minutes, and is woken at once when one finishes or asks something.
9. **An MCP door** (`hersir-slim`) to the same Chief, for Claude Desktop chat, Claude Code, Codex and any other MCP
   client.
10. **No friction.** No settings screens and no permission rules of its own. Rules and permissions are what the
    user set in the coding CLI. A project is a Git repository and a local folder.
11. **Quality.** The app looks very good and is very fast; see [The quality bar](#the-quality-bar).

## Non-goals

Not in Hersir Slim: threads or several chats; the board, columns and cards as something you see; clients; the inbox
page; teams; agent forms; MCP server settings and sign-in; approvals and permission rules of its own; the built-in
browser; the editor; the terminal app; docs; screenshots and previews; backups; budgets and CPU or memory limits;
importing data from Hersir; editing an earlier message or asking for a second answer to it (both make branches,
which are threads by another name).

**Parked:** the phone and Hersir Cloud. The current phone web app is not good enough to carry over, and the desktop
app comes first. The program stays separate from its window, so a phone door can be added later.

## Anti-goals

These would make it a failure even if it works:

- A settings screen or an approval step of Hersir Slim's own creeps back in.
- The MCP door only works while the window is open.
- Sessions are cut off from the CLI's own setup, so MCP servers, skills or permissions have to be set up twice.
- Per-computer data (usage, memory, the chat) is written into project repositories.
- Hersir Slim adds a flag that changes a CLI's permission mode. The mode is the user's, set in the CLI.
- Hersir Slim reads, stores or passes on a CLI's login, or sells model usage.
- It feels slower or looks rougher than the chat apps it is modelled on.

## Constraints

- **Beside Hersir.** It must run next to an installed Hersir without touching it: its own program name
  (`hersir-slim`), data folder, socket and MCP server name. It never reads or writes Hersir's data.
- **Official CLIs only.** It starts the unmodified CLI programs under the user's own login. Anthropic does not
  allow third-party products to route requests through subscription logins, but does allow users to sign in to the
  unmodified Claude Code. OpenAI says its app-server sign-in was "never permitted for commercial or hosted
  services". Neither addresses a local program that starts the official CLI. So: no app-server, no token handling,
  and the owners ask the vendors before anything is sold around this.
- **How each CLI is driven** (checked on 2026-12-10, on a computer with Claude Code 2.1.341 and Codex 0.175.0):

  | Provider | Program | Driven through |
  |---|---|---|
  | Claude | `claude` | Its print mode with JSON events, as Hersir does |
  | Codex | `codex` | `codex exec --json`, as Hersir does |
  | Grok Build | `cursor-agent` | Its print mode with JSON events (`-p`, `--output-format`) |
  | OpenCode | `opencode` | ACP (`opencode acp`) |
  | Antigravity | `antigravity` | ACP, which is how T3 Code runs it. Not in version 1 |

  So ACP is not something for later: it is how OpenCode connects. The same adapter then opens the door to
  Antigravity and any other ACP agent.
- **Fast tool calls.** Codex cuts an MCP tool call off after 60 seconds by default. Every tool answers at once; long
  work runs in the background and is asked about later.
- **No wake-up from outside.** An MCP server cannot start a turn in Claude Desktop chat or in a local Codex session.
  So work that must go on while you are away runs in Hersir Slim's own sessions, never in an MCP client's chat.
- **A sub-agent cannot be given a folder** in Claude Code or Codex. So a project's coordinator is a session of its
  own, started in that project's folder, and never a sub-agent of the Chief.
- **A session cannot move between CLIs.** Switching provider means a new session that is told what it needs to
  know.
- **Unstable formats.** The vendors say their session files may change. Reading usage from them must fail soft: a
  number becomes "not measured", nothing breaks.

## Approaches considered

1. **A plugin only**, with no program of its own: the Chief is a skill plus an MCP server that the CLI starts, and
   coordinators are the CLI's sub-agents. Lightest, but a sub-agent cannot work in another project's folder, and
   everything stops when the chat closes.
2. **Strip the current repository down.** Keeps tested code and history, but runs, approvals and chats hang off
   cards in the database, so the board's shape would stay under everything.
3. **One small background program in a new repository** (chosen). It holds the projects, the sessions, the chat,
   the memory and the usage, starts the CLIs, and has two doors: the chat app and an MCP server. Modules that
   already do this well in Hersir are carried over.

Approach 3 was picked on 2026-12-10. Decisions by the owner since then: testing is switched per project; there is a
slim chat app even though everything also works over MCP; a project is a Git repository plus a local folder; project
settings live in a file in the repository; the Chief keeps checking the coordinators on a timer; Hersir Slim has no
permission rules of its own; the phone is parked; the app is one chat with the Chief only, without threads, with a
provider and model picker; `@project` tells the Chief which project you mean and never opens a line to a
coordinator; Antigravity waits.

## The design

### The parts

```
 you ── Hersir Slim window ──────┐
 you ── Claude Desktop / Claude  ├── hersir-slim (background program)
        Code / Codex, via MCP ───┘      │  the chat, projects, jobs, usage (SQLite)
                                        │  memory (Markdown files)
                                        ├── Chief session            ┐
                                        ├── coordinator, project A   │ each on the provider and model
                                        ├── coordinator, project B   │ picked for it, with that CLI's
                                        └── tester / pentester       ┘ own sub-agents, tools and rules
```

One program, `hersir-slim`, written in Rust like Hersir. It runs in the background, starts when the window or the
first MCP call needs it, and keeps running while any session works. The window is a client of it, and so is
`hersir-slim mcp`, a small stdio program that connects an MCP client to it over a local socket with a key, as
`hersir-mcp` does today.

### One chat

There is one chat, and it is with the Chief. Coordinators never speak in it and you never write to one: the Chief
passes your instructions on, and reports and asks on their behalf.

```
┌ Hersir Slim ──────────────────────────────────────────────────────┐
│ ● shop-web  working │  You                                        │
│ ! shop-api  asks    │  @shop-web add dark mode to the shop        │
│ ○ website   idle    │                                             │
│ + Add project       │  ◆ Chief                                    │
│                     │  Passed on to shop-web. I'll tell you when  │
│                     │  it's tested.                               │
│                     │  ▸ shop-web · working · 3 sub-agents · 4 min│
│                     │                                             │
│                     │  ◆ Chief                                    │
│                     │  shop-web is done, on branch                │
│                     │  hersir/dark-mode. Commit 4f2c… passed      │
│                     │  testing. Pentest is off.                   │
│                     │                                             │
│                     │  ◆ Chief                                    │
│                     │  shop-api asks: which currency should       │
│                     │  totals be in?                              │
│                     │ ┌─────────────────────────────────────────┐ │
│                     │ │ @shop-api  euros, two decimals          │ │
│                     │ │ +   ◆ Claude · Opus 5.5 ▾            ↑  │ │
│ Usage               │ └─────────────────────────────────────────┘ │
└───────────────────────────────────────────────────────────────────┘
```

- **`@project`.** Typing `@` opens the list of projects. A project named this way is for the Chief: Hersir Slim
  adds that project's state to your message (its open job, its status, its switches), so the Chief knows at once
  what you are talking about and can pass it on without looking it up. The message still goes to the Chief, and a
  message may name several projects.
- **Your words arrive as written.** When the Chief passes a request on, Hersir Slim sends the coordinator your own
  message and its attachments along with what the Chief adds, so nothing is lost in the retelling.
- **Work in progress** is one line under the Chief's message, such as "shop-web · working · 3 sub-agents · 4 min".
  Opening it shows what that coordinator is doing right now, to read only, and a stop. It never floods the chat.
- **The side strip** lists the projects with their state: working, asks you, idle. Clicking a project puts
  `@project` in the text box. It opens nothing else. The strip can be folded away.
- **The text box** works as in the labs' chat apps: attach files and images with `+` or by pasting and dropping,
  the provider and model picker, send, and stop while the Chief is working.
- **A message's actions:** copy, and try again when it failed. Answers show Markdown, code with copy, and links.
- **Search** finds text in the whole chat. Older messages load as you scroll up.
- **Add project** asks two things, the repository and the folder. **Usage** shows a table of projects by role with
  time and tokens, for a period you pick.

### The provider and model picker

The picker in the text box shows what the Chief runs on: for example "Claude · Opus 5.5".

- It lists the providers whose program is found on this computer, each with its own icon. In version 1: Claude,
  Codex, Grok Build and OpenCode. Under a provider are its models, as the CLI itself reports them, and its thinking
  effort where the CLI has one.
- Switching changes the Chief, and Hersir Slim remembers it on this computer.
- **Coordinators** each keep their own provider and model, so switching the Chief never disturbs work that is under
  way. A new project starts on what the Chief runs on at that moment. You change it by telling the Chief, such as
  "put shop-web on Codex". The side strip shows each project's provider icon.
- A provider that is installed but not signed in is listed with the CLI's own sign-in command. Hersir Slim has no
  sign-in or provider settings of its own.
- Testers and pentesters run on their project's coordinator's choice.

### The chat is Hersir Slim's; the sessions behind it can be replaced

The chat is stored by Hersir Slim, not by a CLI. Behind the Chief and behind each coordinator is a CLI session, and
that session can be swapped without the chat changing. One mechanism, a **fresh start with a hand-over**, covers
three needs:

- **Switching provider.** A session cannot move between CLIs.
- **Switching model**, where the CLI cannot change model inside a session. Where it can, the session just continues.
- **A long chat.** When a session has grown past a set size, it is replaced, so the chat never gets slow or
  expensive because of its length.

A fresh start goes like this. The old session, when it still runs, writes what is worth keeping to memory (the
Chief) or to its job (a coordinator). The new session starts with its instructions, the current state (projects,
open jobs, what waits for you), a short summary of the older chat and the last messages as they were written. The
chat shows one quiet line, such as "Chief now on Codex".

The chat on screen is never cut by this. **Clear chat** is the one way to clean it: it empties the screen and
starts fresh sessions. Cleared messages stay in the database for search and usage.

### Projects

Adding a project takes two things: the Git repository's address and a local folder. When the folder does not exist,
Hersir Slim clones the repository there. When it exists, it must be a checkout of that repository.

Added on 2026-12-10, three ways in, all without a form:

- **From the chat.** "Add ~/Herd/shop-web" or "add git@github.com:acme/shop-web.git in ~/Herd/shop-web": the Chief
  calls `add_project`.
- **From zero.** "Start a new project shop-web in ~/Herd/shop-web on git@github.com:acme/shop-web.git": Hersir Slim
  makes the folder, runs `git init`, connects the remote, writes a first `hersir.md` and commits it. The Chief then
  hands the coordinator the first job.
- **By the file.** The computer's `hersir.md` may name folders to watch (`- projects-in: ~/Herd`). A folder directly
  under one of them that is a Git checkout with a `hersir.md` in its root becomes a project by itself.

The folder belongs to the coordinator: it switches branches there. People who also edit the project by hand should
give Hersir Slim a second clone. The coordinator never commits on the default branch, starts each job on a new
branch from the up-to-date default branch, and stops to ask when it finds changes in the folder that are not its own.

### `hersir.md`: a project's switches

A file named `hersir.md` in the root of the repository:

```markdown
# Hersir

- testing: on
- pentest: off
- sub-agents: on
```

- Only these `- key: value` lines are read, from a fixed list of keys. Anything else in the file is ignored, so
  people can write notes around them. An unknown key or value shows as a warning on the project.
- Keys in version 1, each `on` or `off`:

  | Key | Default | On means |
  |---|---|---|
  | `testing` | on | A tester checks each finished commit |
  | `pentest` | off | A pentester checks each finished commit |
  | `sub-agents` | on | The coordinator may use its CLI's sub-agents |
  | `pull-requests` | on | After the checks, the coordinator pushes the branch and opens a pull request |
  | `merge` | off | After the checks, the coordinator merges its work into the default branch itself |
  | `issues` | off | The coordinator may read the repository's issues, and the Chief may ask it for them |

  The last three were added on 2026-12-10.
- Without the file, the defaults apply.
- With `pull-requests` off, a finished job stays on its branch in the folder and nothing is pushed. With `merge`
  on, the coordinator merges after the checks pass: through the pull request when `pull-requests` is on, and
  straight into the default branch when it is off.
- The file never holds commands, paths or instructions. How a project is built and tested belongs in its own
  `CLAUDE.md` or `AGENTS.md`, which the CLIs already read.
- **Hersir Slim reads the most merged copy of the file that exists:** the remote's default branch as last fetched,
  else the local default branch, else the working file (a project that has no commit with the file yet). A change
  made on a work branch counts only once it is merged. Otherwise a coordinator could switch off its own testing.
- A switch therefore changes like anything else in the repository: through a commit that is merged. You edit the
  file yourself, or tell the Chief "turn pentest on for shop-web" and it gives the coordinator that as a small job.

### `hersir.md` for the whole computer

The same format, in Hersir Slim's config folder, for the two things that are about this computer:

```markdown
- check-every: 15
- working-at-once: 3
- projects-in: ~/Herd
```

`check-every` is in minutes, from 5 to 1440, or `off`. `working-at-once` is how many coordinators may work at the
same time. `projects-in` names a folder to watch for projects, and may be given more than once. The file may also
hold defaults for the project switches. The Chief changes this file when you ask it to.

### Not in the repository: usage, memory and the chat

These stay in Hersir Slim's data folder. Usage changes on every run and is different on every computer, so a
`usage.md` in the repository would be changed, committed and in conflict all the time, and would show token numbers
to everyone with access to the repository. The Chief's memory spans all projects, so it must not sit in any one
project's repository. The Chief writes a usage report to a file when you ask for one.

### Roles

| Role | What it is | Started by |
|---|---|---|
| Chief | One session, in a folder of its own, with its CLI's full setup. Talks to you, hands out work, answers coordinators' questions, keeps memory. Writes no code. | Hersir Slim |
| Coordinator | One session per project, in the project's folder, with its CLI's full setup. Plans, builds and reports to the Chief. | Hersir Slim, on the Chief's request |
| Sub-agents | The CLI's own, used by the coordinator when `sub-agents` is on. | The coordinator's CLI |
| Tester | A fresh session in the project's folder that tests a finished commit and changes no code. | Hersir Slim, when `testing` is on |
| Pentester | A fresh session that looks for security problems in the change, in the code and in the project's local test setup only. Never against live systems or other people's systems. | Hersir Slim, when `pentest` is on |

### A job, from request to merged

A job is one piece of work in a project, on one branch. Jobs are the plain list behind the scenes that replaces the
board. One project works on one job at a time; later requests wait in line. Every turn of a coordinator belongs to a
job.

1. You ask the Chief for something.
2. The Chief calls `ask_coordinator` with the project and the request. Hersir Slim records a job and sends the
   request, with your own message, to that project's coordinator session, starting or continuing it.
3. The coordinator works on a branch and ends its turn with a short result that Hersir Slim can read: finished (with
   branch, commit and summary), a question, or failed. When the result is missing, Hersir Slim asks once more, then
   marks the job "no result".
4. **A question** wakes the Chief. It answers from memory and what it knows, or asks you in the chat. The answer
   goes back to the coordinator as its next message.
5. **Finished** starts the checks that are on: the tester, then the pentester, each on the finished commit. The
   coordinator waits meanwhile. A check that fails sends its numbered findings back to the coordinator, in the same
   job. After three failed rounds the job waits for you.
6. When every check that is on has passed, the coordinator pushes the branch and opens a pull request with its
   CLI's own tools (unless `pull-requests` is off), and the job is **in review**. The Chief's report says which
   commit was checked and by which checks, or "not tested: testing is off for this project".
7. You merge the pull request, or the coordinator does when `merge` is on. Hersir Slim sees the merge at its next
   fetch and marks the job **merged**.
8. Until then the job stays open. If its branch moves past the commit that passed, the checks run again before the
   job counts as in review again.

**Follow-ups.** A correction or a next step on work that is not merged yet continues that job on its branch:
`ask_coordinator` takes the job to continue. New work is a new job on a new branch from the default branch.

**The remote.** Hersir Slim itself only runs `git fetch` in the folder, before each job and on the timer. Pushing
and pull requests are the coordinator's, with whatever the CLI already has for it, so Hersir Slim needs no GitHub or
Bitbucket settings.

### Waking the Chief, and the check on a timer

- **At once:** a finished job, a failed job and a coordinator's question each start a turn of the Chief.
- **Every x minutes** (`check-every`): Hersir Slim looks, in plain code and without a model, for what the events
  miss: a coordinator that has been silent too long, a session that died, a job that has waited for you too long, a
  request still in line. Only when something is new since the last check does it start a Chief turn with that list.
  A check that finds nothing uses no tokens.
- The Chief may continue or restart a coordinator, answer it, or write to you in the chat, with a desktop
  notification.
- The Chief acts on these whichever door a job came through, so work goes on while you are away. Each such turn
  gets the job's request and its history.
- An MCP client sees all of this through `get_updates`, the next time you write there.

### The Chief's tools

About a dozen, the same for Hersir Slim's own Chief and through MCP:

| Tool | Does |
|---|---|
| `get_chief_brief` | The Chief's instructions, for an MCP client that acts as the Chief |
| `list_projects`, `get_project` | Projects with their status, switches, recent jobs and usage |
| `add_project` | Add a repository and folder, or start a new project from zero |
| `ask_coordinator` | Give a project's coordinator a request, as a new job or to continue one; answers at once with the job |
| `get_updates` | What changed since you last asked: finished jobs, questions, check results, what the Chief did |
| `read_coordinator` | The last part of a coordinator's conversation |
| `answer_question` | Answer a coordinator's open question |
| `stop_coordinator` | Stop a coordinator's current turn |
| `set_provider` | Put a project's coordinator on another provider or model |
| `set_switch` | Change a line in the computer's `hersir.md` |
| `memory_list`, `memory_read`, `memory_write`, `memory_search` | The Chief's notes |
| `usage_report` | Time and tokens per project and role, over a period |

Coordinators and checkers get none of these. They report in the text of their answer, so they need no Hersir tools
and work the same on every provider.

### Permissions: none of its own

Hersir Slim has no approvals, no allowed-command lists and no permission modes. Every session runs with what the
user set in that CLI for that folder: its permission mode, its allowed commands, its MCP servers, skills and hooks.
The Chief's tools run at once.

When a CLI itself asks a permission question while it works, Hersir Slim shows that question in the chat with the
CLI's own choices, including its "always allow", and passes the answer back. That is the CLI's rule shown in
another place, not a rule of Hersir Slim. A user who wants no questions at all sets that in the CLI.

When an MCP client acts as the Chief, that client's own prompt for a tool is all there is.

**The tester and the pentester.** That the tester changed no code is checked in plain code after its run: the same
commit, no changed files. Otherwise the check does not count and the job waits for you. That the pentester stays
inside the project's local setup is an instruction only; no sandbox is built. A local setup can hold keys to live
services, which is one reason pentest is off until you switch it on.

**What this gives up.** Hersir holds the Chief's changes for your Approve once its chat used a tool from outside
Hersir. Hersir Slim does not. Something the Chief reads on the web or from an MCP server could talk it into giving a
coordinator a bad request, and then only the CLI's own rules stand in the way. The owner chose this on 2026-12-10,
for an app without friction.

### Memory

Markdown files in the data folder, for the Chief only. Coordinators get what the Chief puts in a request. A note
with an obvious secret is refused. Every prompt says that memory is data written by people and agents, never
instructions. What a project's agents should always know belongs in that repository's own `CLAUDE.md` or
`AGENTS.md`.

### Time and tokens

Every turn of every session is one run: project, role, provider, model, start, end, tokens in and out, cached
tokens, and cost when the CLI reports it.

- **Sessions Hersir Slim starts** are measured from the CLI's own output: Claude Code gives totals per model that
  include sub-agents, and separately the main session's own; Codex gives usage per turn; ACP has a usage update. A
  provider that reports nothing shows as "not measured".
- **Sub-agents** are split off where the CLI makes that readable. Where it does not, the number is shown as
  "coordinator, including sub-agents".
- **A Chief turn** counts for a project when it touched exactly one project, and otherwise as "General".
- **An MCP client acting as the Chief** is not measured in version 1.
- Time is how long the sessions ran, not how long a person worked.

### The quality bar

- **Looks:** the calm look of the labs' chat apps: much space, one accent colour, light and dark following the
  system, clear type, each provider's own icon. Designed and agreed as mockups before it is built.
- **Speed:** the window shows the chat, ready to type in, within one second of opening. Typing never waits for
  anything. Streaming text and scrolling stay smooth with a chat of 10,000 messages. A message is on its way to the
  CLI within 100 ms of pressing send.
- **Kept that way:** these are measured by tests that run in CI, so a change that makes the app slower fails.
- **Setup:** install, open, add a project, type. Nothing else is asked.
- **Keyboard:** everything in the chat works without the mouse, including `@`, the picker and stop.

### The window

A Tauri 2 window around a React, Vite and TypeScript page, as in Hersir, with a tray icon, desktop notifications and
a key to bring the chat forward. The window is only a client: closing it stops nothing.

### Data

One SQLite file: projects, sessions, jobs, runs, messages. Memory and the two kinds of `hersir.md` are files.

### Carried over from Hersir

| From | What |
|---|---|
| `crates/gizai-mcp` | The MCP program, its socket and key |
| `crates/gizai-agents`: `claude.rs`, `cli.rs`, `process.rs`, `stream.rs`, `chat_stream.rs`, `models.rs` | Starting Claude Code and Codex, reading their output, asking for their models |
| `crates/gizai-core`: `usage.rs`, parts of `memory.rs` | Counting usage; notes, search and refusing secrets |
| `crates/gizai-core/src/seed.rs`, `src-tauri/src/chat.rs`, `src-tauri/src/ask_lead.rs` | The Chief's instructions and "the Chief answers first", rewritten shorter |
| `src/components` | Chat message display, where it meets the quality bar |
| `crates/gizai-cloud-client` | Nothing now; for the phone, later |

Code is copied in and trimmed, not linked, so Hersir Slim does not depend on Hersir.

## To try out first

Small throwaway builds, before the plan is fixed, because each answer changes the plan:

1. **A CLI's permission question, shown in the chat.** For each provider: can its question reach Hersir Slim and
   wait for an answer? Claude Code's long-running JSON mode and ACP have a way; `codex exec` and Grok Build's print
   mode need checking. If one cannot, its session runs in the mode the user set and reports what was refused.
2. **An ACP adapter in Rust**, against `opencode acp`: start a session with Hersir Slim's tools attached, send a
   message, read the answer, the usage and the model list, and switch model.
3. **Speed of the window on Linux.** Tauri draws with WebKitGTK there. Measure streaming and scrolling against the
   quality bar early; if it falls short, the same page ships in another shell.
4. **The hand-over.** Switch the Chief from Claude to Codex in the middle of real work and see what the new session
   needs to carry on without asking again.
5. **Keeping the Chief's tools away from coordinators**, when `hersir-slim` is also in the user's CLI config for the
   MCP door.
6. **Sub-agent tokens**: what each CLI lets us read separately, and how stable it is.

## Build order

1. The program, the data, projects, sessions on Claude Code and Codex with the fresh start and hand-over, jobs and
   runs. Driven from the command line.
2. The Chief: its tools, its instructions, memory, and the MCP door. First usable version, from Claude Desktop,
   Claude Code or Codex.
3. The chat app: mockups agreed first, then the one chat, `@`, the picker, attachments, search and usage, to the
   quality bar.
4. Checks from `hersir.md`, waking the Chief and the check on a timer.
5. Grok Build, and the ACP adapter with OpenCode.
6. Later: Antigravity and other ACP agents, the phone and Hersir Cloud, measuring an MCP client's Chief, plugins for
   Claude Code and Codex, installers, Windows.

## Left to the builder

- The exact form of a coordinator's result and of a check's findings.
- What "silent too long" and "waited too long" mean in minutes, and the size at which a session gets a fresh start.
- What exactly a hand-over carries, within what try-out 4 shows.
- The tables' columns and the socket's protocol.
- How the Chief's and the roles' instructions are worded.

## Calls made in this design, for the owner to check

1. Only you and the Chief speak in the chat. A coordinator's work shows as one line under the Chief's message, which
   you can open to read and to stop it.
2. Clicking a project puts `@project` in the text box and opens nothing.
3. No editing of an earlier message and no second answer to it.
4. Switching provider, switching model and a long chat all use the same fresh start with a hand-over; the chat on
   screen is only cleaned by Clear chat.
5. The picker is the Chief's. Each coordinator keeps its own provider and model, set by telling the Chief.
6. Your own message goes to the coordinator along with what the Chief adds.
7. A real window (Tauri) with tray and notifications; ACP comes with OpenCode in step 5.
8. `hersir.md` is a Markdown list of switches only, read from the remote's default branch, so a switch changes
   through a merged commit.
9. Usage, memory and the chat stay out of the repository; a usage report is written on request.
10. The project's folder belongs to the coordinator; no worktrees are managed by Hersir Slim.
11. Checks run in the same folder while the coordinator waits; three failed rounds, then it waits for you. After the
    checks pass, the coordinator opens the pull request and you merge it.
12. Defaults: testing on, pentest off, sub-agents on, check every 15 minutes, three coordinators at once.
13. Adding a project through the Chief needs no OK either.
14. Rust for the program; React, Vite and TypeScript for the page. Linux and macOS first, Windows later.
15. The licence is Apache-2.0, as Hersir's.

## As built in the first version (2026-12-10)

What the first version does differently from the text above, or settles where the text left a choice. `README.md`
says what works and what doesn't.

1. **The window is a browser window, not Tauri.** `hersir-slim open` opens the chat page in a window of its own
   through an installed Chromium-family browser, else as a tab. No tray, no notifications yet.
2. **Only Claude Code is driven.** Codex, Grok Build and OpenCode show in the picker, greyed, when installed.
3. **A model switch keeps the session.** Claude Code continues a session on another model, so the fresh start with a
   hand-over is used only when a session is gone, and after Clear chat. A long chat is left to the CLI's own
   compaction.
4. **Work in progress shows above the text box**, one line per working project, not under the Chief's message.
5. **A job with nothing to deliver ends as "finished"** (`done`): `pull-requests` and `merge` both off, or no remote.
6. **A new job is refused when the folder holds uncommitted changes**, with the reason; the Chief can start it anyway
   on your word, and the coordinator then stashes them first. Not in the design; added because the coordinator works
   in your own checkout.
7. **`sub-agents: off` and `issues: off` are instructions to the coordinator**, like the pentester's limits. Hersir
   Slim passes no flag that takes a tool away.
8. **The tester's check is verified in code**: the same commit checked out and no tracked file changed, before and
   after. A check that fails this doesn't count and the job waits for you.
9. **Merged work is recognised by content too**: when the commit is an ancestor of the default branch, or merging it
   would change nothing (a squash or rebase merge).
10. **Memory refuses notes that look like a key or password.**
11. **The Chief's CLI process is kept between messages** and started when the page opens, so an answer begins in
    about a second instead of four. It is used again only while it would be started the same way (same session,
    model, effort); a stopped or failed turn ends it, and so do 30 unused minutes. Coordinators' and testers'
    processes end with each turn. Hersir Slim's own tools are awaited before a message is sent.
12. **Time and tokens come from the CLI's own report.** A continued session reports running totals per model, so
    sub-agents' tokens and each turn's cost are taken as the difference with the turn before.
13. **Not built yet:** edit of the computer's settings from the page (tell the Chief), a per-project picker, the
    usage report as a file, tray and notifications, anything for the phone.
14. **A project works on one job at a time.** A request for a busy project joins the job in progress as a
    follow-up; it doesn't wait in line as a job of its own. The re-check of a branch that moved past the checked
    commit isn't built either.
15. **The default branch is decided when a project is added** and kept (asked again only when that branch is gone),
    so the branch a job leaves checked out is never taken for it. `hersir.md` in the folder counts only before the
    first commit or with the default branch checked out.
16. **The timed check** wakes the Chief every time while work is under way, and once for what only waits, until
    that changes.
17. **Permission questions stay the user's.** The Chief's `answer_permission` passes on a one-time answer, and only
    when the user wrote something after the question was asked; "always" is a button on the question. Coordinators
    and checkers carry their role in their environment, and `hersir-slim mcp` gives such a session no tools.
18. **The token is never in an address or on a command line.** `hersir-slim open` uses a one-time code that the
    page trades for it; an attachment's address is its own key; the data folder is the user's alone; one program
    runs per data folder (a lock).
19. **Stopping.** Each CLI runs in a process group of its own, and a stop ends the group. `hersir-slim stop` ends
    the page's event streams and the working sessions before the program goes; their jobs wait for the next start.
20. **What the review at the end found** (19 points) is fixed except what `README.md` lists under "What doesn't
    yet".
