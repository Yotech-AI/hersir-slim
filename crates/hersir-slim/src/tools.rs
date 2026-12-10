//! The Chief's tools. The Chief in the chat reaches them through `hersir-slim mcp`; so does any other MCP client
//! (Claude Desktop, the Codex app) that the user adds `hersir-slim mcp` to. Every tool answers at once.
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

use crate::app::AppRef;
use crate::provider::Control;
use crate::{chat, chief, jobs, memory, projects, state, switches, usage};

struct Tool {
    name: &'static str,
    about: &'static str,
    /// name, type, required, about
    args: &'static [(&'static str, &'static str, bool, &'static str)],
}

const TOOLS: &[Tool] = &[
    Tool { name: "get_chief_brief", about: "Where everything stands: every project with its switches and latest job, open questions, this computer's settings, and the list of memory notes. Start here in a new session.", args: &[] },
    Tool { name: "list_projects", about: "The projects, one line each: name, folder, what its coordinator is doing.", args: &[] },
    Tool { name: "get_project", about: "One project in detail: its switches, its recent jobs with their branches, checks and pull requests.", args: &[("project", "string", true, "The project's name.")] },
    Tool { name: "add_project", about: "Adds a project. Give a folder that is a Git checkout; or a repository to clone (into the folder, or into the first projects-in folder when no folder is given); or with create: true, start a project from zero: a new folder and Git repository, connected to the repository when one is given, with a first hersir.md.", args: &[
        ("folder", "string", false, "The local folder, absolute or starting with ~."),
        ("repo", "string", false, "The Git repository's address."),
        ("create", "boolean", false, "Start the project from zero."),
    ] },
    Tool { name: "ask_coordinator", about: "Hands a project's coordinator its instructions and returns at once; the work runs in the background and you are told when it finishes, asks something or fails. In the Hersir Slim chat the user's current message and attachments are passed along word for word automatically, so give only what you add. If the coordinator is busy, it gets this when its current step ends.", args: &[
        ("project", "string", true, "The project's name."),
        ("instructions", "string", true, "What you add for the coordinator: what to do first, what done means, context from earlier."),
        ("job", "string", true, "\"new\" starts a separate job on a new branch. \"continue\" is a follow-up, correction or answer on the job in progress (or the one in review)."),
        ("title", "string", false, "A short title for a new job."),
        ("user_message", "string", false, "Only when you are not the Chief inside the Hersir Slim chat (for example in Claude Desktop): the user's own words, exactly as written."),
        ("with_changes", "boolean", false, "Start a new job although the folder holds uncommitted changes. Only after the tool refused for that reason and the user said to go on."),
    ] },
    Tool { name: "answer_question", about: "Answers the question a project's coordinator asked, so it goes on with its job.", args: &[
        ("project", "string", true, "The project's name."),
        ("answer", "string", true, "The answer."),
    ] },
    Tool { name: "read_coordinator", about: "What a project's coordinator did lately (tool calls and notes, newest last) and its last summary. Read-only.", args: &[
        ("project", "string", true, "The project's name."),
        ("lines", "integer", false, "How many lines, 40 when left out."),
    ] },
    Tool { name: "stop_coordinator", about: "Stops what a project's coordinator (or its tester) is doing right now. Its job stays, stopped, and can be continued.", args: &[("project", "string", true, "The project's name.")] },
    Tool { name: "get_updates", about: "What happened since you last asked: coordinators that finished, asked or failed, permission questions. For MCP clients outside the Hersir Slim chat, which are not woken by the program.", args: &[] },
    Tool { name: "answer_permission", about: "Passes on the user's answer, for this one time, to a permission question their coding CLI asked (listed in the brief). It works only after the user answered that question in the chat; you can't decide it for them. \"Always\" is theirs to click on the question itself.", args: &[
        ("id", "integer", true, "The question's number."),
        ("allow", "boolean", true, "Allow it this once, or not."),
    ] },
    Tool { name: "set_provider", about: "Sets which model (and effort) a project's coordinator runs on, or with no project, which the Chief runs on. Leave model and effort out for the CLI's own default.", args: &[
        ("project", "string", false, "The project's name; leave out for the Chief."),
        ("model", "string", false, "A model the CLI knows, for example opus or sonnet."),
        ("effort", "string", false, "An effort level the model has, for example high."),
    ] },
    Tool { name: "set_switch", about: "Changes one of this computer's own settings in its hersir.md: check-every (minutes between timed checks, 5 to 1440, or off), working-at-once (1 to 16), projects-in (adds a folder whose checkouts with a hersir.md are picked up as projects), or a default for a project switch (testing, pentest, sub-agents, pull-requests, merge, issues: on or off). A project's own switches change through a commit to its hersir.md, which you ask its coordinator for.", args: &[
        ("key", "string", true, "The setting."),
        ("value", "string", true, "Its new value."),
    ] },
    Tool { name: "memory_list", about: "Your memory notes, each with its first line.", args: &[] },
    Tool { name: "memory_read", about: "One memory note in full.", args: &[("name", "string", true, "The note's name.")] },
    Tool { name: "memory_write", about: "Writes a memory note in full, replacing what it held. Use it for lasting facts about the user and their projects. Empty content removes the note.", args: &[
        ("name", "string", true, "A short name, like user-preferences or shop-web."),
        ("content", "string", true, "The whole note, in Markdown. Make the first line say what it is."),
    ] },
    Tool { name: "memory_search", about: "The lines in your memory notes that contain a word or phrase.", args: &[("query", "string", true, "What to look for.")] },
    Tool { name: "usage_report", about: "Time spent and tokens used per project and role (chief, coordinator, sub-agents, tester, pentester).", args: &[("days", "integer", false, "How many days back; 7 when left out, 0 for all time.")] },
];

/// The tools as an MCP `tools/list` answer wants them.
pub fn definitions() -> Vec<Value> {
    TOOLS.iter().map(|t| {
        let props: serde_json::Map<String, Value> = t.args.iter().map(|(n, ty, _, about)| (n.to_string(), json!({ "type": ty, "description": about }))).collect();
        let required: Vec<&str> = t.args.iter().filter(|a| a.2).map(|a| a.0).collect();
        json!({ "name": t.name, "description": t.about, "inputSchema": { "type": "object", "properties": props, "required": required } })
    }).collect()
}

fn text<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

fn need<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    text(args, key).ok_or_else(|| anyhow!("`{key}` is missing."))
}

fn flag(args: &Value, key: &str) -> bool {
    match args.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => matches!(s.to_ascii_lowercase().as_str(), "true" | "yes" | "on"),
        _ => false,
    }
}

fn number(args: &Value, key: &str) -> Option<i64> {
    match args.get(key) {
        Some(Value::Number(n)) => n.as_i64(),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    }
}

/// What `ask_coordinator` carries along from the chat: the user's words in the Chief's current turn, and their files.
/// Words that name another project with `@`, and not this one, are not for this project's coordinator.
fn from_the_chat(app: &AppRef, project: &projects::Project) -> (Option<String>, Vec<std::path::PathBuf>) {
    let ids = app.chief.current_user.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let messages: Vec<chat::Message> = ids.iter().filter_map(|id| chat::get(&app.db, *id))
        .filter(|m| {
            let named = chief::mentioned(app, &m.text);
            named.is_empty() || named.iter().any(|n| n.id == project.id)
        })
        .collect();
    let words: Vec<&str> = messages.iter().map(|m| m.text.as_str()).filter(|t| !t.trim().is_empty()).collect();
    let files = messages.iter().flat_map(|m| m.attachments.iter()).filter_map(|a| chat::upload(&app.db, a)).map(|u| u.path).collect();
    ((!words.is_empty()).then(|| words.join("\n\n")), files)
}

pub fn call(app: &AppRef, name: &str, args: &Value) -> Result<String> {
    Ok(match name {
        "get_chief_brief" => state::brief(app),
        "list_projects" => {
            let all = projects::list(&app.db);
            if all.is_empty() {
                "No projects have been added yet.".to_string()
            } else {
                all.iter().map(|p| {
                    let job = jobs::latest(&app.db, p.id);
                    format!("- {} ({}): {}{}", p.name, p.folder.display(), state::status(job.as_ref()),
                        job.map(|j| format!(", job #{} \"{}\" {}", j.id, j.title, j.status)).unwrap_or_default())
                }).collect::<Vec<_>>().join("\n")
            }
        }
        "get_project" => {
            let p = projects::need(&app.db, need(args, "project")?)?;
            let mut out = state::project_brief(app, &p);
            out.push_str(&format!("\nRepository: {}. Runs on: {}{}.", p.repo_url.as_deref().unwrap_or("no remote"),
                p.model.as_deref().unwrap_or("the CLI's default model"), p.effort.as_deref().map(|e| format!(", effort {e}")).unwrap_or_default()));
            let recent = jobs::recent(&app.db, p.id, 8);
            if !recent.is_empty() {
                out.push_str("\n\nRecent jobs, newest first:");
            }
            for j in recent {
                out.push_str(&format!("\n\n#{} \"{}\": {}", j.id, j.title, j.status));
                if let Some(b) = &j.branch { out.push_str(&format!(", branch `{b}`")); }
                if let Some(c) = &j.commit_sha { out.push_str(&format!(", commit {}", jobs::short(c))); }
                if let Some(u) = &j.pr_url { out.push_str(&format!(", {u}")); }
                if !j.checks.is_empty() { out.push_str(&format!("\nChecks: {}", j.checks.trim().replace('\n', "; "))); }
                if let Some(s) = j.summary.as_deref().filter(|s| !s.is_empty()) { out.push_str(&format!("\nSummary: {}", s.chars().take(600).collect::<String>())); }
            }
            out
        }
        "add_project" => {
            let added = projects::add(app, text(args, "folder").unwrap_or(""), text(args, "repo"), flag(args, "create"))?;
            let p = &added.project;
            format!("{} `{}` at {}. {}{}", if added.existed { "The project is" } else { "Added the project" }, p.name, p.folder.display(),
                added.notes.join(" "), if added.existed { "" } else { " Name it with @ in the chat, or ask its coordinator something." })
        }
        "ask_coordinator" => {
            let p = projects::need(&app.db, need(args, "project")?)?;
            let new_job = match text(args, "job").map(str::to_ascii_lowercase).as_deref() {
                Some("new") => true,
                Some("continue") | None => false,
                Some(other) => bail!("`job` is \"new\" or \"continue\", not \"{other}\"."),
            };
            // An outside client passes the user's words itself; the chat's own message is for the Chief in the chat.
            let (user_message, files) = match text(args, "user_message") {
                Some(words) => (Some(words.to_string()), Vec::new()),
                None => from_the_chat(app, &p),
            };
            jobs::ask(app, &p, jobs::Ask {
                instructions: text(args, "instructions").unwrap_or("").to_string(),
                user_message,
                attachments: files,
                new_job,
                title: text(args, "title").map(str::to_string),
                with_changes: flag(args, "with_changes"),
            })?
        }
        "answer_question" => {
            let p = projects::need(&app.db, need(args, "project")?)?;
            let job = jobs::latest(&app.db, p.id).filter(|j| j.status == "question")
                .ok_or_else(|| anyhow!("{}'s coordinator has no question open.", p.name))?;
            let (chat_words, files) = from_the_chat(app, &p);
            let _ = job;
            jobs::ask(app, &p, jobs::Ask { instructions: need(args, "answer")?.to_string(), user_message: chat_words, attachments: files, new_job: false, title: None, with_changes: false })?
        }
        "read_coordinator" => {
            let p = projects::need(&app.db, need(args, "project")?)?;
            let n = number(args, "lines").unwrap_or(40).clamp(1, 300);
            let mut lines = app.db.all("SELECT text FROM activity WHERE project_id = ?1 ORDER BY id DESC LIMIT ?2", [p.id, n], |r| r.get::<_, String>(0));
            lines.reverse();
            let mut out = if lines.is_empty() { format!("{}'s coordinator hasn't done anything yet.", p.name) } else { lines.join("\n") };
            if let Some(j) = jobs::latest(&app.db, p.id) {
                out.push_str(&format!("\n\nJob #{} \"{}\" is {}.", j.id, j.title, j.status));
                if let Some(s) = j.summary.filter(|s| !s.is_empty()) { out.push_str(&format!(" Its last summary:\n{s}")); }
            }
            out
        }
        "stop_coordinator" => {
            let p = projects::need(&app.db, need(args, "project")?)?;
            if jobs::stop(app, &p) { format!("Stopping {}'s coordinator.", p.name) } else { format!("{}'s coordinator isn't doing anything right now.", p.name) }
        }
        "get_updates" => {
            let rows = app.db.all("SELECT id, text FROM updates ORDER BY id", [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)));
            if let Some((last, _)) = rows.last() {
                app.db.exec("DELETE FROM updates WHERE id <= ?1", [*last]);
            }
            if rows.is_empty() { "Nothing new.".to_string() } else { rows.into_iter().map(|(_, t)| format!("- {t}")).collect::<Vec<_>>().join("\n\n") }
        }
        "answer_permission" => {
            let id = number(args, "id").ok_or_else(|| anyhow!("`id` is missing."))?;
            if flag(args, "always") {
                bail!("\"Always\" changes the user's own CLI rules, so only they can give it: with the button on the question in the chat. Pass on a one-time answer, or ask them to click.");
            }
            // In the chat the answer has to be the user's: something they wrote after the question was asked. A turn
            // that the program started (a job's report, a timed check) carries no word of theirs.
            if app.chief.busy.load(std::sync::atomic::Ordering::Relaxed) {
                let asked: i64 = app.db.one("SELECT at FROM questions WHERE id = ?1 AND status = 'open'", [id], |r| r.get(0))
                    .ok_or_else(|| anyhow!("That question isn't open any more."))?;
                let ids = app.chief.current_user.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if !ids.iter().filter_map(|m| chat::get(&app.db, *m)).any(|m| m.at >= asked) {
                    bail!("The user hasn't said anything since this question was asked, and it is theirs to answer. Tell them what is asked and wait for their word; they can also answer it with the buttons on the question in the chat.");
                }
            }
            answer_permission(app, id, flag(args, "allow"), false)?;
            "Passed on.".to_string()
        }
        "set_provider" => {
            let (model, effort) = (text(args, "model"), text(args, "effort"));
            match text(args, "project") {
                Some(name) => {
                    let p = projects::need(&app.db, name)?;
                    projects::set_pick(&app.db, p.id, "claude", model, effort);
                    app.state_changed();
                    format!("{}'s coordinator runs on {} from its next turn.", p.name, model.unwrap_or("the CLI's default model"))
                }
                None => {
                    set_chief_pick(app, "claude", model, effort)?;
                    format!("The Chief runs on {} from its next turn.", model.unwrap_or("the CLI's default model"))
                }
            }
        }
        "set_switch" => {
            let (key, value) = (need(args, "key")?, need(args, "value")?);
            let c = switches::set_computer_line(&app.paths, key, value)?;
            app.switch_cache.lock().unwrap_or_else(|e| e.into_inner()).clear();
            let found = if key.to_ascii_lowercase().replace('_', "-") == "projects-in" {
                let names: Vec<String> = projects::scan(app).into_iter().map(|p| p.name).collect();
                if names.is_empty() { " No new projects were found there (a project needs a hersir.md in a Git checkout).".to_string() } else { format!(" Picked up: {}.", names.join(", ")) }
            } else {
                String::new()
            };
            app.state_changed();
            format!("Set {key} to {value}.{found} Timed check: {}; working at once: {} (a change takes effect at the next start).",
                c.check_every.map(|m| format!("every {m} min")).unwrap_or_else(|| "off".into()), c.working_at_once)
        }
        "memory_list" => {
            let notes = memory::list(&app.paths);
            if notes.is_empty() { "Your memory is empty.".to_string() } else { notes.into_iter().map(|(n, f)| format!("- {n}: {f}")).collect::<Vec<_>>().join("\n") }
        }
        "memory_read" => memory::read(&app.paths, need(args, "name")?)?,
        "memory_write" => memory::write(&app.paths, need(args, "name")?, args.get("content").and_then(Value::as_str).unwrap_or(""))?,
        "memory_search" => {
            let hits = memory::search(&app.paths, need(args, "query")?);
            if hits.is_empty() { "Nothing in memory matches.".to_string() } else { hits.into_iter().map(|(n, l)| format!("- {n}: {l}")).collect::<Vec<_>>().join("\n") }
        }
        "usage_report" => usage::text(&app.db, number(args, "days").unwrap_or(7)),
        other => bail!("There is no tool called {other}."),
    })
}

/// Sends the answer to a CLI's permission question back into the turn that asked.
pub fn answer_permission(app: &AppRef, id: i64, allow: bool, always: bool) -> Result<()> {
    let (turn, request) = app.db.one("SELECT turn_key, request_id FROM questions WHERE id = ?1 AND status = 'open'", [id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .ok_or_else(|| anyhow!("That question isn't open any more."))?;
    let sent = app.control(&turn, Control::Answer { request_id: request, allow, always });
    app.db.exec("UPDATE questions SET status = ?2 WHERE id = ?1", rusqlite::params![id, if !sent { "gone" } else if allow { "allowed" } else { "denied" }]);
    app.state_changed();
    if !sent {
        bail!("The session that asked isn't running any more.");
    }
    Ok(())
}

/// What the Chief runs on from its next turn. A model the CLI doesn't list is refused, with the ones it does.
pub fn set_chief_pick(app: &AppRef, provider: &str, model: Option<&str>, effort: Option<&str>) -> Result<()> {
    if provider != "claude" {
        bail!("Only Claude can be used in this version.");
    }
    let known = app.models.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(m) = model {
        if !known.is_empty() && !known.iter().any(|k| k.value == m) {
            bail!("Claude Code doesn't list a model `{m}`. It lists: {}.", known.iter().map(|k| k.value.as_str()).collect::<Vec<_>>().join(", "));
        }
    }
    app.db.kv_set("chief.provider", provider);
    app.db.kv_set("chief.model", model.unwrap_or(""));
    app.db.kv_set("chief.effort", effort.unwrap_or(""));
    app.state_changed();
    Ok(())
}

/// Starts a turn for the Chief from outside the chat page (the `say` command).
pub fn say(app: &AppRef, text: &str) -> chat::Message {
    chief::say(app, text, &[])
}
