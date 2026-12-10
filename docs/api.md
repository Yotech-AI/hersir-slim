# The program's local API

What the chat page (and anything else on this computer) uses to talk to `hersir-slim serve`. It listens on
`127.0.0.1` only. Every `/api` call needs `Authorization: Bearer <token>`, with two exceptions below. The token is
never in an address: `hersir-slim open` opens `http://127.0.0.1:<port>/#c=<code>`, the page trades that one-time
code for the token (`POST /api/enter`) and keeps it in `localStorage`. (`#t=<token>` in the address is still read,
for the mock and for tests.) A call with an `Origin` or `Host` that is not the program's own address is refused. Times are Unix milliseconds. Errors are
`{ "error": "<a plain sentence>" }` with a 4xx or 5xx status.

## State

`GET /api/state`

```jsonc
{
  "chief": { "busy": true, "provider": "claude", "model": null, "effort": null, "waiting": 0 },
  "providers": [
    { "id": "claude", "name": "Claude", "found": true, "usable": true, "note": null,
      "models": [ { "value": "opus", "name": "Opus 5.5", "description": "…", "efforts": ["low","medium","high"] } ] },
    { "id": "codex", "name": "Codex", "found": true, "usable": false, "note": "Not in this version yet", "models": [] }
  ],
  "projects": [
    { "id": 1, "name": "shop-web", "folder": "/home/me/Herd/shop-web", "repo": "git@github.com:acme/shop-web.git",
      "provider": "claude", "model": null, "effort": null,
      "status": "working",            // idle | working | checking | asks | waiting | review
      "job": { "id": 12, "title": "Add dark mode", "status": "working", "branch": "hersir/dark-mode",
               "commit": null, "round": 0, "since": 1765400000000,
               "question": null, "pr": null },                            // or null
      "progress": { "text": "Bash: npm test", "sub_agents": 3, "since": 1765400000000 },  // or null
      "switches": { "testing": true, "pentest": false, "sub_agents": true, "pull_requests": true,
                    "merge": false, "issues": false },
      "warnings": [] }
  ],
  "questions": [                      // a CLI's own permission question, waiting for an answer
    { "id": 3, "who": "shop-web", "tool": "Bash", "description": "rm -rf build", "can_always": true }
  ],
  "settings": { "check_every": 15, "working_at_once": 3, "projects_in": ["/home/me/Herd"] }
}
```

`job.status` is one of queued, working, checking, delivering, question, in_review, failed, no_result,
waiting_user; a job that is merged, done or stopped is not shown (`job` is `null`). `job.question` is what the
coordinator asks, `job.pr` the pull request's address, when there is one.

`model` and `effort` are `null` when the CLI's own default is used. `status` means: `working` the coordinator is
busy, `checking` a tester or pentester is, `asks` it has a question for the Chief or you, `waiting` it waits for you
(three failed rounds, a check that did not count, an interrupted job), `review` its work waits to be merged.

## The chat

`GET /api/messages?before=<id>&limit=50&q=<text>` → `{ "messages": [Message], "more": true }`, oldest first.
Without `before`, the newest `limit` messages. With `q`, only messages that contain the text.

```jsonc
// Message
{ "id": 41, "at": 1765400000000,
  "speaker": "user",                  // user | chief | note   (note: a quiet line from the program itself)
  "text": "@shop-web add dark mode",
  "attachments": [ { "id": "u7", "name": "mock.png", "kind": "image", "url": "/api/uploads/u7" } ],
  "streaming": false }                // true while the Chief is still writing it
```

`POST /api/messages` `{ "text": "…", "attachments": ["u7"] }` → `{ "message": Message }`. The Chief answers on the
event stream.

`POST /api/upload` (multipart, field `file`) → `{ "id": "u7", "name": "mock.png", "kind": "image", "url": "…" }`.
`GET /api/uploads/<id>` gives the file back. It needs no token: the id can't be guessed and is the file's own key,
because an `<img>` can't send a header.

`POST /api/chat/clear` empties the chat and starts fresh sessions → `{ "ok": true }`.

## Live events

`GET /api/events` is a `text/event-stream`. Each event is one `data:` line of JSON with a `type`:

| `type` | Fields | Meaning |
|---|---|---|
| `message` | `message` | A new message, or the final form of one that was streaming |
| `delta` | `id`, `add` | Text to append to message `id`, which is streaming |
| `state` | | Something in `/api/state` changed: fetch it again |
| `ping` | | Every 20 seconds |

## Actions

| Call | Body | Does |
|---|---|---|
| `POST /api/chief/stop` | | Stops the Chief's current turn |
| `POST /api/chief/warm` | | Has the Chief's CLI process ready for the next message (the page calls it when typing starts; opening the event stream does the same). Sends nothing to the model |
| `POST /api/chief/pick` | `{ "provider", "model", "effort" }` | What the Chief runs on; `null` for the CLI's default |
| `POST /api/projects` | `{ "folder", "repo"?, "create"? }` | Adds a project; `create` starts one from zero |
| `POST /api/projects/<id>/stop` | | Stops that coordinator's current turn |
| `GET /api/projects/<id>/activity` | | `{ "lines": [ { "at", "text" } ] }`, what the coordinator did lately, newest last |
| `POST /api/questions/<id>` | `{ "allow": true, "always": false }` | Answers a CLI's permission question |
| `GET /api/usage?from=<ms>&to=<ms>` | | See below |
| `POST /api/tool/<name>` | the tool's arguments | Calls one of the Chief's tools (used by `hersir-slim mcp`) → `{ "text" }` |
| `POST /api/quit` | | Stops the program (used by `hersir-slim stop`); answers `{ "ok": true, "pid": <its process> }`, and the event stream ends |
| `POST /api/door` | | A one-time code for the page's address, good for a minute: `{ "code": "…" }` |
| `POST /api/enter` | `{ "code": "…" }` | No token needed. Trades a code for `{ "token": "…" }`, once; 401 for a spent or unknown code |

`GET /api/usage` →

```jsonc
{ "rows": [ { "project": "shop-web",          // or "General"
              "role": "coordinator",          // chief | coordinator | sub-agents | tester | pentester
              "runs": 4, "minutes": 31, "input": 11000000, "output": 84000, "cached": 9800000,
              "cost": 4.12,                    // or null when the CLI gave none
              "measured": true } ],
  "totals": { "runs": 9, "minutes": 52, "input": 17100000, "output": 120000, "cached": 15000000, "cost": 7.9 } }
```

`input` is every token the model read; `cached` is the part of `input` that came from the provider's cache. For
`sub-agents`, `runs` is how many were started and `minutes` is `null`: their time is inside their coordinator's.
