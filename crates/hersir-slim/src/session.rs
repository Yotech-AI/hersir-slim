//! One turn of one session, with everything the program keeps about it: the run (time and tokens), what the
//! session is doing right now, its recent activity, and its CLI's own questions.
use rusqlite::params;
use tokio::sync::mpsc;

use crate::app::{AppRef, Progress, Turn};
use crate::paths::now_ms;
use crate::projects::Project;
use crate::provider::{self, claude, Outcome, TurnEvent, TurnSpec};

pub struct RunSpec {
    /// `chief`, or `project:<id>`. One turn at a time per key.
    pub key: String,
    /// chief | coordinator | tester | pentester
    pub role: &'static str,
    pub project: Option<Project>,
    pub job_id: Option<i64>,
    pub turn: TurnSpec,
}

pub fn project_key(id: i64) -> String {
    format!("project:{id}")
}

fn activity(app: &AppRef, project: i64, text: &str) {
    let text: String = text.trim().chars().take(600).collect();
    if text.is_empty() {
        return;
    }
    let id = app.db.exec("INSERT INTO activity(project_id, at, text) VALUES (?1, ?2, ?3)", params![project, now_ms(), text]);
    if id % 200 == 0 {
        app.db.exec("DELETE FROM activity WHERE project_id = ?1 AND id < ?2", params![project, id - 600]);
    }
}

fn note(app: &AppRef, spec: &RunSpec, who: &str, ev: &TurnEvent) {
    let pid = spec.project.as_ref().map(|p| p.id);
    let tag = if spec.role == "coordinator" || spec.role == "chief" { String::new() } else { format!("{} · ", spec.role) };
    match ev {
        TurnEvent::Tool { id, name, summary, sub } => {
            let Some(pid) = pid else { return };
            {
                let mut all = app.progress.lock().unwrap_or_else(|e| e.into_inner());
                let p = all.entry(pid).or_default();
                p.last_event = now_ms();
                if !sub {
                    p.text = summary.clone();
                    if claude::is_sub_agent_tool(name) {
                        p.sub_agents.push(id.clone());
                    }
                }
            }
            activity(app, pid, &format!("{tag}{}{summary}", if *sub { "sub-agent · " } else { "" }));
            app.state_changed();
        }
        TurnEvent::ToolDone { id } => {
            let Some(pid) = pid else { return };
            let mut all = app.progress.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(p) = all.get_mut(&pid) {
                p.last_event = now_ms();
                let before = p.sub_agents.len();
                p.sub_agents.retain(|s| s != id);
                if p.sub_agents.len() != before {
                    drop(all);
                    app.state_changed();
                }
            }
        }
        TurnEvent::Text(t) => {
            if let Some(pid) = pid {
                activity(app, pid, &format!("{tag}{}", crate::blocks::without_blocks(t)));
                if let Some(p) = app.progress.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&pid) {
                    p.last_event = now_ms();
                }
            }
        }
        TurnEvent::Question { request_id, tool, description, can_always } => {
            app.db.exec(
                "INSERT INTO questions(at, who, turn_key, request_id, tool, description, can_always) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![now_ms(), who, spec.key, request_id, tool, description, can_always],
            );
            app.update(&format!("{who}'s CLI asks permission: {description}"));
            app.state_changed();
        }
        TurnEvent::TextDelta(_) | TurnEvent::Started { .. } => {
            if let Some(pid) = pid {
                if let Some(p) = app.progress.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&pid) {
                    p.last_event = now_ms();
                }
            }
        }
    }
}

/// A turn that is registered as running. When it goes away, however it ends, the session is free again.
struct Running {
    app: AppRef,
    key: String,
    project: Option<i64>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.app.turns.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.key);
        if let Some(pid) = self.project {
            self.app.progress.lock().unwrap_or_else(|e| e.into_inner()).remove(&pid);
        }
        self.app.db.exec("UPDATE questions SET status = 'gone' WHERE turn_key = ?1 AND status = 'open'", [&self.key]);
        self.app.state_changed();
    }
}

/// Runs the turn to its end and records it. `on_event` sees every event as it happens.
pub async fn run(app: &AppRef, spec: RunSpec, mut on_event: impl FnMut(&TurnEvent) + Send) -> Outcome {
    let (ctl_tx, ctl_rx) = mpsc::unbounded_channel();
    {
        let mut turns = app.turns.lock().unwrap_or_else(|e| e.into_inner());
        if turns.contains_key(&spec.key) {
            return Outcome { error: Some("That session is busy with another turn.".into()), ..Outcome::default() };
        }
        turns.insert(spec.key.clone(), Turn { control: ctl_tx, since: now_ms() });
    }
    let pid = spec.project.as_ref().map(|p| p.id);
    let running = Running { app: app.clone(), key: spec.key.clone(), project: pid };
    let who = spec.project.as_ref().map(|p| p.name.clone()).unwrap_or_else(|| "Chief".to_string());
    let run_id = app.db.exec(
        "INSERT INTO runs(role, project_id, job_id, provider, model, session_id, started_at) VALUES (?1, ?2, ?3, 'claude', ?4, ?5, ?6)",
        params![spec.role, pid, spec.job_id, spec.turn.model, spec.turn.session_id, now_ms()],
    );
    if let Some(pid) = pid {
        let now = now_ms();
        app.progress.lock().unwrap_or_else(|e| e.into_inner()).insert(pid, Progress { text: "starting".into(), since: now, last_event: now, sub_agents: Vec::new() });
        activity(app, pid, &format!("— the {} starts —", spec.role));
    }
    app.state_changed();

    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel::<TurnEvent>();
    let bin = app.claude_bin.clone();
    let kept = app.live.lock().unwrap_or_else(|e| e.into_inner()).remove(&spec.key);
    let turn = provider::claude::run_turn(bin.as_deref(), spec.turn.clone(), ev_tx, ctl_rx, kept);
    let consume = async {
        while let Some(ev) = ev_rx.recv().await {
            note(app, &spec, &who, &ev);
            on_event(&ev);
        }
    };
    let ((outcome, live), ()) = tokio::join!(turn, consume);
    if let Some(live) = live {
        app.live.lock().unwrap_or_else(|e| e.into_inner()).insert(spec.key.clone(), live);
    }

    drop(running);
    let mut outcome = outcome;
    settle_usage(app, &mut outcome);
    let u = &outcome.usage;
    app.db.exec(
        "UPDATE runs SET ended_at = ?2, ok = ?3, model = COALESCE(?4, model), session_id = COALESCE(?5, session_id),
           input_tokens = ?6, output_tokens = ?7, cached_tokens = ?8, sub_input_tokens = ?9, sub_output_tokens = ?10,
           sub_cached_tokens = ?11, sub_agents = ?12, cost_usd = ?13, measured = ?14 WHERE id = ?1",
        params![run_id, now_ms(), outcome.ok, u.model, outcome.session_id, u.input, u.output, u.cached, u.sub_input, u.sub_output,
            u.sub_cached, u.sub_agents, u.cost, u.measured],
    );
    app.state_changed();
    outcome
}

/// Claude Code reports a turn's own tokens per turn, but its per-model totals and its cost for the session as a
/// whole: a continued session repeats what its earlier turns used. Sub-agents' tokens and the cost of this turn are
/// therefore the difference with what the session had reported before, which is kept per session.
fn settle_usage(app: &AppRef, outcome: &mut Outcome) {
    let u = &mut outcome.usage;
    if !u.measured {
        // The turn ended without figures (its process was ended, or it broke). What it used shows up in the
        // session's totals at the next turn; remember that those are then the role's own, not its sub-agents'.
        if let Some(session) = outcome.session_id.as_deref() {
            app.db.kv_set(&format!("usage.{session}.gap"), "1");
        }
        return;
    }
    let Some(session) = outcome.session_id.clone() else { return };
    let key = format!("usage.{session}");
    let before: (i64, i64, i64, f64) = app.db.kv_get(&key).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    let (all_in, all_out, all_cached) = u.session_total;
    let cost = u.cost.unwrap_or(0.0);
    app.db.kv_set(&key, &serde_json::json!([all_in, all_out, all_cached, cost]).to_string());
    // Totals that went down, or that grew by less than this turn used itself, are not running totals.
    let running = all_in >= before.0 && all_out >= before.1 && all_cached >= before.2 && cost >= before.3 && all_out - before.1 >= u.output;
    let (b_in, b_out, b_cached, b_cost) = if running { before } else { (0, 0, 0, 0.0) };
    u.sub_input = (all_in - b_in - u.input).max(0);
    u.sub_output = (all_out - b_out - u.output).max(0);
    u.sub_cached = (all_cached - b_cached - u.cached).max(0);
    if u.cost.is_some() {
        u.cost = Some((cost - b_cost).max(0.0));
    }
    let gap = format!("usage.{session}.gap");
    if running && app.db.kv_get(&gap).is_some() {
        app.db.kv_del(&gap);
        u.input += std::mem::take(&mut u.sub_input);
        u.output += std::mem::take(&mut u.sub_output);
        u.cached += std::mem::take(&mut u.sub_cached);
    }
}

/// True when the CLI says the session to continue isn't there (cleared, another computer, another account).
pub fn session_lost(outcome: &Outcome) -> bool {
    let e = outcome.error.as_deref().unwrap_or("").to_ascii_lowercase();
    !outcome.ok && !outcome.stopped && (e.contains("no conversation found") || e.contains("session") && e.contains("not found"))
}
