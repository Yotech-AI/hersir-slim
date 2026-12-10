//! Where everything stands: as JSON for the chat page, and as plain text for the Chief.
use std::sync::atomic::Ordering;

use serde_json::{json, Value};

use crate::app::AppRef;
use crate::jobs::{self, Job};
use crate::paths::now_ms;
use crate::projects::{self, Project};
use crate::provider;
use crate::switches;

/// How a project shows on the page: idle | working | checking | asks | waiting | review.
pub fn status(job: Option<&Job>) -> &'static str {
    match job.map(|j| j.status.as_str()) {
        Some("queued" | "working" | "delivering") => "working",
        Some("checking") => "checking",
        Some("question") => "asks",
        Some("waiting_user" | "failed" | "no_result") => "waiting",
        Some("in_review") => "review",
        _ => "idle",
    }
}

fn status_words(status: &str) -> &'static str {
    match status {
        "queued" => "waits for a free place to start",
        "working" => "the coordinator is working",
        "checking" => "being checked",
        "delivering" => "the coordinator is pushing it",
        "question" => "the coordinator asks something",
        "in_review" => "waits for review",
        "merged" => "merged",
        "done" => "finished",
        "failed" => "failed",
        "no_result" => "ended without a result",
        "waiting_user" => "waits for the user",
        "stopped" => "stopped",
        _ => "unknown",
    }
}

pub fn questions(app: &AppRef) -> Vec<Value> {
    app.db.all("SELECT id, who, tool, description, can_always FROM questions WHERE status = 'open' ORDER BY id", [], |r| {
        Ok(json!({ "id": r.get::<_, i64>(0)?, "who": r.get::<_, String>(1)?, "tool": r.get::<_, String>(2)?,
                   "description": r.get::<_, String>(3)?, "can_always": r.get::<_, bool>(4)? }))
    })
}

pub fn json(app: &AppRef) -> Value {
    let (provider, model, effort) = app.chief_pick();
    let computer = switches::computer(&app.paths);
    let projects: Vec<Value> = projects::list(&app.db).iter().map(|p| {
        let job = jobs::latest(&app.db, p.id);
        let (s, warnings) = app.switches(p, 20);
        let progress = app.progress.lock().unwrap_or_else(|e| e.into_inner()).get(&p.id).cloned();
        json!({
            "id": p.id, "name": p.name, "folder": p.folder, "repo": p.repo_url,
            "provider": p.provider, "model": p.model, "effort": p.effort,
            "status": status(job.as_ref()),
            "job": job.as_ref().filter(|j| !jobs::is_closed(&j.status) && j.status != "stopped").map(|j| json!({
                "id": j.id, "title": j.title, "status": j.status, "branch": j.branch, "commit": j.commit_sha,
                "round": j.rounds, "since": j.updated_at, "question": j.question, "pr": j.pr_url })),
            "progress": progress.map(|g| json!({ "text": g.text, "sub_agents": g.sub_agents.len(), "since": g.since })),
            "switches": s, "warnings": warnings,
        })
    }).collect();
    let models = app.models.lock().unwrap_or_else(|e| e.into_inner()).clone();
    json!({
        "chief": { "busy": app.chief.busy.load(Ordering::Relaxed), "provider": provider, "model": model, "effort": effort,
                   "waiting": app.chief.waiting.load(Ordering::Relaxed) },
        "providers": provider::list(app.claude_bin.as_deref(), models),
        "projects": projects,
        "questions": questions(app),
        "settings": { "check_every": computer.check_every, "working_at_once": computer.working_at_once, "projects_in": computer.projects_in },
    })
}

fn ago(at: i64) -> String {
    let min = ((now_ms() - at) / 60_000).max(0);
    match min {
        0 => "just now".into(),
        1..=89 => format!("{min} min ago"),
        90..=2879 => format!("{} hours ago", min / 60),
        _ => format!("{} days ago", min / 1440),
    }
}

/// One project in a few lines, for the Chief.
pub fn project_brief(app: &AppRef, p: &Project) -> String {
    let (s, warnings) = app.switches(p, 20);
    let on = |b: bool| if b { "on" } else { "off" };
    let mut out = format!(
        "{} — {}\nSwitches: testing {}, pentest {}, sub-agents {}, pull-requests {}, merge {}, issues {}.",
        p.name, p.folder.display(), on(s.testing), on(s.pentest), on(s.sub_agents), on(s.pull_requests), on(s.merge), on(s.issues)
    );
    if crate::git::origin_url(&p.folder).is_none() {
        out.push_str("\nNo remote: finished work stays on its branch in the folder; nothing is pushed and no pull request is opened.");
    }
    for w in warnings {
        out.push_str(&format!("\nWarning: {w}"));
    }
    match jobs::latest(&app.db, p.id) {
        None => out.push_str("\nNo jobs yet."),
        Some(j) => {
            out.push_str(&format!("\nLatest job #{} \"{}\": {} ({})", j.id, j.title, status_words(&j.status), ago(j.updated_at)));
            if let Some(b) = &j.branch {
                out.push_str(&format!(", branch `{b}`"));
            }
            if let Some(u) = &j.pr_url {
                out.push_str(&format!(", {u}"));
            }
            out.push('.');
            if let Some(g) = app.progress.lock().unwrap_or_else(|e| e.into_inner()).get(&p.id) {
                let quiet = (now_ms() - g.last_event) / 60_000;
                out.push_str(&format!(" Right now: {}{}{}.", g.text,
                    if g.sub_agents.is_empty() { String::new() } else { format!(", {} sub-agents busy", g.sub_agents.len()) },
                    if quiet >= 10 { format!(", nothing heard for {quiet} min") } else { String::new() }));
            }
            if let Some(q) = j.question.as_deref().filter(|_| j.status == "question") {
                out.push_str(&format!("\nIt asks: {q}"));
            }
            if let Some(pending) = j.pending.as_deref().filter(|p| !p.is_empty()) {
                out.push_str(&format!("\nWaiting to be passed on: {}", pending.chars().take(200).collect::<String>()));
            }
        }
    }
    out
}

/// Everything, for the Chief: the projects, open questions, the settings, what is in memory.
pub fn brief(app: &AppRef) -> String {
    let all = projects::list(&app.db);
    let mut out = String::new();
    if all.is_empty() {
        out.push_str("No projects have been added yet.");
    } else {
        out.push_str(&format!("Projects ({}):\n\n", all.len()));
        out.push_str(&all.iter().map(|p| project_brief(app, p)).collect::<Vec<_>>().join("\n\n"));
    }
    let qs = questions(app);
    if !qs.is_empty() {
        out.push_str("\n\nPermission questions from a CLI, waiting for the user (they see them in the chat and answer there; when they answer one in words, pass that on with answer_permission):");
        for q in qs {
            out.push_str(&format!("\n- #{} {}: {}", q["id"], q["who"].as_str().unwrap_or(""), q["description"].as_str().unwrap_or("")));
        }
    }
    let c = switches::computer(&app.paths);
    out.push_str(&format!(
        "\n\nThis computer: timed check {}, {} working at once, projects are picked up from {}.",
        c.check_every.map(|m| format!("every {m} min")).unwrap_or_else(|| "off".into()),
        c.working_at_once,
        if c.projects_in.is_empty() { "nowhere (projects-in is not set)".to_string() } else { c.projects_in.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ") }
    ));
    let memory = crate::memory::list(&app.paths);
    if memory.is_empty() {
        out.push_str("\n\nYour memory is empty.");
    } else {
        out.push_str("\n\nYour memory (memory_read for the whole note):");
        for (name, first) in memory {
            out.push_str(&format!("\n- {name}: {first}"));
        }
    }
    out
}
