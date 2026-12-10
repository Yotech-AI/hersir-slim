//! The Chief: the one session the user talks to. Its turns run one after another; what arrives meanwhile waits
//! and goes into the next turn together.
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use futures::FutureExt;
use serde_json::json;
use tokio::sync::mpsc;

use crate::app::AppRef;
use crate::chat;
use crate::prompts::{self, FROM_PROGRAM, QUIET};
use crate::projects;
use crate::provider::{Outcome, TurnEvent, TurnSpec};
use crate::session::{self, RunSpec};

pub enum Input {
    /// A message the user sent, by id.
    User(i64),
    /// Something the program has to tell: a coordinator finished or asks, a timed check.
    Event(String),
    /// Nothing to say: have the Chief's CLI process ready for the next message.
    Warm,
}

pub struct Chief {
    tx: mpsc::UnboundedSender<Input>,
    rx: Mutex<Option<mpsc::UnboundedReceiver<Input>>>,
    pub busy: AtomicBool,
    pub waiting: AtomicUsize,
    /// The user's messages in the turn that runs now: what `ask_coordinator` carries along, word for word.
    pub current_user: Mutex<Vec<i64>>,
    /// Goes up when the chat is cleared: a turn that began before belongs to the old chat and leaves nothing behind.
    pub generation: std::sync::atomic::AtomicU64,
}

impl Default for Chief {
    fn default() -> Self {
        Chief::new()
    }
}

impl Chief {
    pub fn new() -> Chief {
        let (tx, rx) = mpsc::unbounded_channel();
        Chief { tx, rx: Mutex::new(Some(rx)), busy: AtomicBool::new(false), waiting: AtomicUsize::new(0), current_user: Mutex::new(Vec::new()), generation: std::sync::atomic::AtomicU64::new(0) }
    }

    fn send(&self, input: Input) {
        self.waiting.fetch_add(1, Ordering::Relaxed);
        let _ = self.tx.send(input);
    }
}

/// The user says something. It is in the chat at once; the Chief answers when its turn comes.
pub fn say(app: &AppRef, text: &str, attachments: &[String]) -> chat::Message {
    let m = chat::post(app, "user", text, attachments, false);
    app.chief.send(Input::User(m.id));
    app.state_changed();
    m
}

/// The program tells the Chief something, and keeps it for MCP clients that ask for updates.
pub fn event(app: &AppRef, text: &str) {
    app.update(text);
    app.chief.send(Input::Event(text.to_string()));
    app.state_changed();
}

/// Has the Chief's CLI process started ahead of the next message (the page was opened, or the user starts typing),
/// so that message is answered as fast as the ones after it. Costs no tokens: nothing is sent to the model.
pub fn warm_up(app: &AppRef) {
    let _ = app.chief.tx.send(Input::Warm);
}

/// What every turn of the Chief is started with. A kept process is used again only while this stays the same.
fn base_spec(app: &AppRef) -> TurnSpec {
    let (_provider, model, effort) = app.chief_pick();
    TurnSpec {
        cwd: app.paths.chief_dir(),
        system: Some(prompts::chief()),
        model,
        effort,
        mcp_config: Some(mcp_config(app)),
        wait_for_mcp: Some("hersir-slim".into()),
        allowed_tools: vec!["mcp__hersir-slim".into()],
        add_dirs: vec![app.paths.uploads()],
        env: app.session_env(),
        keep: true,
        ..TurnSpec::default()
    }
}

async fn warm(app: &AppRef) {
    // A new session starts with its first message; there is nothing to have ready before it.
    let Some(session) = app.db.kv_get("chief.session").filter(|s| !s.is_empty()) else { return };
    let spec = TurnSpec { session_id: session, resume: true, ..base_spec(app) };
    let bin = app.claude_bin.clone();
    let stale = {
        let mut live = app.live.lock().unwrap_or_else(|e| e.into_inner());
        match live.get_mut("chief").map(|l| l.fits(bin.as_deref(), &spec)) {
            Some(true) => return,
            Some(false) => live.remove("chief"),
            None => None,
        }
    };
    if let Some(stale) = stale {
        stale.close(false).await;
    }
    if let Some(ready) = crate::provider::claude::warm(bin.as_deref(), &spec).await {
        app.live.lock().unwrap_or_else(|e| e.into_inner()).insert("chief".into(), ready);
    }
}

/// Starts the Chief's loop. Once per program.
pub fn start(app: &AppRef) {
    let Some(mut rx) = app.chief.rx.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    let app = app.clone();
    tokio::spawn(async move {
        while let Some(first) = rx.recv().await {
            if matches!(first, Input::Event(_)) {
                // Events tend to come in bursts; one turn for the lot.
                tokio::time::sleep(Duration::from_millis(400)).await;
            }
            let mut inputs = vec![first];
            while let Ok(more) = rx.try_recv() {
                inputs.push(more);
            }
            inputs.retain(|i| !matches!(i, Input::Warm));
            if inputs.is_empty() {
                warm(&app).await;
                continue;
            }
            app.chief.waiting.fetch_sub(inputs.len(), Ordering::Relaxed);
            app.chief.busy.store(true, Ordering::Relaxed);
            app.state_changed();
            // A fault in the program itself must not leave the Chief looking busy for ever.
            if std::panic::AssertUnwindSafe(turn(&app, inputs)).catch_unwind().await.is_err() {
                app.db.exec("UPDATE messages SET streaming = 0 WHERE streaming = 1", []);
                chat::post(&app, "note", "Something went wrong inside Hersir Slim while the Chief was answering; its log has the details. Your message is in the chat: send it again.", &[], false);
            }
            app.chief.current_user.lock().unwrap_or_else(|e| e.into_inner()).clear();
            app.chief.busy.store(false, Ordering::Relaxed);
            app.state_changed();
        }
    });
}

/// The file that tells the Chief's CLI where Hersir Slim's own tools are. It adds to the user's MCP servers.
pub fn mcp_config(app: &AppRef) -> PathBuf {
    let exe = app.exe.display().to_string();
    let env: serde_json::Map<String, serde_json::Value> = app.session_env().into_iter().map(|(k, v)| (k, json!(v))).collect();
    let config = json!({ "mcpServers": { "hersir-slim": { "command": exe, "args": ["mcp"], "env": env } } });
    let path = app.paths.mcp_config();
    let text = config.to_string();
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        let _ = std::fs::write(&path, text);
    }
    path
}

/// A user message as the Chief reads it: the words as written, then what the program adds.
fn user_part(app: &AppRef, id: i64) -> String {
    let Some(m) = chat::get(&app.db, id) else { return String::new() };
    let mut out = m.text.clone();
    let files: Vec<String> = m.attachments.iter().filter_map(|a| chat::upload(&app.db, a))
        .map(|u| format!("- {} ({})", u.path.display(), u.name)).collect();
    if !files.is_empty() {
        out.push_str(&format!("\n\n[Attached files, added by the program. They go to a coordinator together with the message.]\n{}", files.join("\n")));
    }
    for p in mentioned(app, &m.text) {
        out.push_str(&format!("\n\n[State of @{}, added by the program]\n{}", p.name, crate::state::project_brief(app, &p)));
    }
    out
}

/// The projects a text names with `@name`.
pub fn mentioned(app: &AppRef, text: &str) -> Vec<projects::Project> {
    let mut found: Vec<projects::Project> = Vec::new();
    let all = projects::list(&app.db);
    for (i, _) in text.match_indices('@') {
        if i > 0 && text[..i].chars().next_back().is_some_and(|c| c.is_alphanumeric()) {
            continue; // an e-mail address
        }
        let rest = &text[i + 1..];
        // the longest project name that the text goes on with
        let hit = all.iter().filter(|p| {
            rest.len() >= p.name.len()
                && rest.is_char_boundary(p.name.len())
                && rest[..p.name.len()].eq_ignore_ascii_case(&p.name)
                && !rest[p.name.len()..].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '-' || c == '_')
        }).max_by_key(|p| p.name.len());
        if let Some(p) = hit {
            if !found.iter().any(|f| f.id == p.id) {
                found.push(p.clone());
            }
        }
    }
    found
}

/// What a fresh session is told first, so the chat can go on where it was.
fn handover(app: &AppRef) -> String {
    let tail = chat::tail(&app.db, 12_000);
    let chat_part = if tail.is_empty() {
        "The chat is empty so far.".to_string()
    } else {
        format!("The chat so far (the end of it, oldest first):\n\n{tail}")
    };
    format!(
        "{FROM_PROGRAM} You start a fresh session here; for the user the chat simply goes on. Where things stand:\n\n{}\n\n{chat_part}\n\n{FROM_PROGRAM} End of the hand-over. What follows is new.",
        crate::state::brief(app)
    )
}

/// The Chief's answer as it grows: one chat message per turn, written to as the text arrives.
struct Stream {
    app: AppRef,
    /// Shown while it is written. Turns the user didn't start are shown only when they end, if at all.
    live: bool,
    id: Option<i64>,
    done: String,
    current: String,
    saved: Instant,
}

impl Stream {
    fn text(&self) -> String {
        match (self.done.is_empty(), self.current.is_empty()) {
            (_, true) => self.done.clone(),
            (true, false) => self.current.clone(),
            (false, false) => format!("{}\n\n{}", self.done, self.current),
        }
    }

    fn on(&mut self, ev: &TurnEvent) {
        match ev {
            TurnEvent::TextDelta(d) => {
                let sep = if self.current.is_empty() && !self.done.is_empty() { "\n\n" } else { "" };
                self.current.push_str(d);
                self.emit(&format!("{sep}{d}"));
            }
            TurnEvent::Text(t) => {
                if self.current.is_empty() {
                    // no partial text came for this block
                    let sep = if self.done.is_empty() { "" } else { "\n\n" };
                    self.current = t.clone();
                    self.emit(&format!("{sep}{t}"));
                }
                self.done = self.text();
                self.current.clear();
                if let Some(id) = self.id {
                    chat::save_text(&self.app.db, id, &self.done);
                    self.saved = Instant::now();
                }
            }
            _ => {}
        }
    }

    fn emit(&mut self, add: &str) {
        if !self.live {
            return;
        }
        match self.id {
            None => self.id = Some(chat::post(&self.app, "chief", &self.text(), &[], true).id),
            Some(id) => {
                self.app.publish(json!({ "type": "delta", "id": id, "add": add }));
                if self.saved.elapsed() > Duration::from_millis(400) {
                    chat::save_text(&self.app.db, id, &self.text());
                    self.saved = Instant::now();
                }
            }
        }
    }

    fn finish(self, outcome: &Outcome) {
        let mut text = self.text();
        if text.trim().is_empty() {
            text = outcome.text.clone();
        }
        let quiet = text.contains(QUIET);
        let text = text.replace(QUIET, "").trim().to_string();
        match self.id {
            Some(id) => chat::finish(&self.app, id, &text),
            None if !text.is_empty() && !(quiet && text.len() < 40) => {
                chat::post(&self.app, "chief", &text, &[], false);
            }
            None => {}
        }
        if outcome.stopped {
            chat::post(&self.app, "note", "Stopped.", &[], false);
        } else if let Some(e) = outcome.error.as_deref().filter(|_| !outcome.ok) {
            chat::post(&self.app, "note", &format!("The Chief couldn't finish its answer. {e}"), &[], false);
        }
    }

    /// Drops what was shown of a turn that is going to be run again.
    fn discard(self) {
        if let Some(id) = self.id {
            chat::finish(&self.app, id, "");
            self.app.db.exec("UPDATE messages SET cleared = 1 WHERE id = ?1", [id]);
            self.app.state_changed();
        }
    }
}

async fn turn(app: &AppRef, inputs: Vec<Input>) {
    let user_ids: Vec<i64> = inputs.iter().filter_map(|i| if let Input::User(id) = i { Some(*id) } else { None }).collect();
    let live = !user_ids.is_empty();
    *app.chief.current_user.lock().unwrap_or_else(|e| e.into_inner()) = user_ids;
    let parts: Vec<String> = inputs.iter().map(|i| match i {
        Input::User(id) => user_part(app, *id),
        Input::Event(t) => format!("{FROM_PROGRAM} {t}"),
        Input::Warm => String::new(),
    }).filter(|p| !p.trim().is_empty()).collect();
    if parts.is_empty() {
        return;
    }
    let prompt = parts.join("\n\n");
    let generation = app.chief.generation.load(Ordering::Relaxed);

    for attempt in 0..2 {
        let session = app.db.kv_get("chief.session").filter(|s| !s.is_empty());
        let fresh = session.is_none();
        let spec = RunSpec {
            key: "chief".into(),
            role: "chief",
            project: None,
            job_id: None,
            turn: TurnSpec {
                session_id: session.unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
                resume: !fresh,
                prompt: if fresh { format!("{}\n\n{prompt}", handover(app)) } else { prompt.clone() },
                ..base_spec(app)
            },
        };
        let mut stream = Stream { app: app.clone(), live, id: None, done: String::new(), current: String::new(), saved: Instant::now() };
        let outcome = session::run(app, spec, |ev| stream.on(ev)).await;
        if attempt == 0 && !fresh && session::session_lost(&outcome) {
            app.db.kv_del("chief.session");
            stream.discard();
            continue;
        }
        if app.chief.generation.load(Ordering::Relaxed) != generation {
            // The chat was cleared while this was answered: nothing of it stays, and its session isn't gone on with.
            stream.discard();
            break;
        }
        if let Some(id) = outcome.session_id.as_deref().filter(|s| !s.is_empty()) {
            app.db.kv_set("chief.session", id);
        }
        stream.finish(&outcome);
        if !outcome.ok || outcome.stopped {
            // What the program had to report went into a turn that didn't end well. It isn't lost: it goes into the
            // chat as it is, where the user reads it and the Chief finds it again.
            let news: Vec<&str> = inputs.iter().filter_map(|i| if let Input::Event(t) = i { Some(t.as_str()) } else { None })
                .filter(|t| !t.starts_with("Timed check")).collect();
            if !news.is_empty() {
                chat::post(app, "note", &format!("The Chief didn't get to pass this on, so here it is as the program reported it:\n\n{}", news.join("\n\n")), &[], false);
            }
        }
        break;
    }
}

/// Makes the Chief's next turn start a fresh session (after "Clear chat", or when its provider changes).
/// The chat was cleared: the Chief's next turn starts a session that knows nothing of the old one. An answer that
/// is being written right now is stopped; it belonged to the chat that is gone.
pub fn fresh_session(app: &AppRef) {
    app.chief.generation.fetch_add(1, Ordering::Relaxed);
    app.db.kv_del("chief.session");
    app.control("chief", crate::provider::Control::Stop);
    let kept = app.live.lock().unwrap_or_else(|e| e.into_inner()).remove("chief");
    if let Some(kept) = kept {
        tokio::spawn(async move {
            kept.close(false).await;
        });
    }
}
