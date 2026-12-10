//! The running program's shared state.
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::time::Instant;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc, Semaphore};

use crate::db::Db;
use crate::paths::{now_ms, Paths};
use crate::provider::{Control, ModelOption};
use crate::switches::Switches;

pub type AppRef = Arc<App>;

/// A turn that is running now: how to stop it and how to answer its CLI's questions.
pub struct Turn {
    pub control: mpsc::UnboundedSender<Control>,
    pub since: i64,
}

/// What a project's coordinator (or checker) is doing right now.
#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub text: String,
    pub since: i64,
    /// Sub-agents that were started and have not answered yet.
    pub sub_agents: Vec<String>,
    pub last_event: i64,
}

pub struct App {
    pub paths: Paths,
    pub db: Db,
    pub bus: broadcast::Sender<Value>,
    pub token: String,
    pub port: AtomicU16,
    /// Running turns by key: `chief`, or `project:<id>`.
    pub turns: Mutex<HashMap<String, Turn>>,
    pub progress: Mutex<HashMap<i64, Progress>>,
    pub chief: crate::chief::Chief,
    /// How many coordinators and checkers may work at once.
    pub slots: Arc<Semaphore>,
    /// The `claude` to start; tests point this at a fake.
    pub claude_bin: Option<PathBuf>,
    /// Projects whose job is being driven right now.
    /// The projects whose job is being driven, each with that job's id.
    pub driving: Mutex<HashMap<i64, i64>>,
    /// One-time codes that `hersir-slim open` puts in the page's address; the page trades one for the token.
    pub codes: Mutex<HashMap<String, Instant>>,
    /// What waited for the user at the last timed check that woke the Chief; it isn't woken twice for the same.
    pub timer_seen: Mutex<String>,
    /// Projects whose job was told to stop while it waited for a place to work.
    pub stop_asked: Mutex<HashSet<i64>>,
    /// Claude Code's models, as it last listed them.
    pub models: Mutex<Vec<ModelOption>>,
    /// Projects' switches, read at most every few seconds.
    pub switch_cache: Mutex<HashMap<i64, (Instant, Switches, Vec<String>)>>,
    /// CLI processes kept between a session's turns, by the session's key (the Chief's, so it answers fast).
    pub live: Mutex<HashMap<String, crate::provider::claude::Live>>,
    /// This program's own file, as it was when the program started (a later rebuild must not change it).
    pub exe: PathBuf,
    /// Set when the program is asked to stop.
    pub quit: AtomicBool,
    dirty: AtomicBool,
}

impl App {
    pub fn open(paths: Paths) -> Result<AppRef> {
        let claude_bin = std::env::var_os("HERSIR_SLIM_CLAUDE_BIN").filter(|v| !v.is_empty()).map(PathBuf::from);
        App::open_with(paths, claude_bin)
    }

    /// `claude_bin` is the program to start in place of `claude` from PATH.
    pub fn open_with(paths: Paths, claude_bin: Option<PathBuf>) -> Result<AppRef> {
        paths.ensure()?;
        let db = Db::open(&paths.db())?;
        let token = match std::fs::read_to_string(paths.token_file()) {
            Ok(t) if t.trim().len() >= 32 => t.trim().to_string(),
            _ => {
                let t: String = (0..32).map(|_| format!("{:02x}", rand::random::<u8>())).collect();
                write_private(&paths.token_file(), &t)?;
                t
            }
        };
        let (bus, _) = broadcast::channel(1024);
        let computer = crate::switches::computer(&paths);
        let app = Arc::new(App {
            paths,
            db,
            bus,
            token,
            port: AtomicU16::new(0),
            turns: Mutex::new(HashMap::new()),
            progress: Mutex::new(HashMap::new()),
            chief: crate::chief::Chief::new(),
            slots: Arc::new(Semaphore::new(computer.working_at_once)),
            claude_bin,
            driving: Mutex::new(HashMap::new()),
            stop_asked: Mutex::new(HashSet::new()),
            timer_seen: Mutex::new(String::new()),
            codes: Mutex::new(HashMap::new()),
            models: Mutex::new(Vec::new()),
            switch_cache: Mutex::new(HashMap::new()),
            live: Mutex::new(HashMap::new()),
            exe: own_exe(),
            quit: AtomicBool::new(false),
            dirty: AtomicBool::new(false),
        });
        // Many small changes in a burst become one "state" event.
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            let weak = Arc::downgrade(&app);
            rt.spawn(async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                    let Some(app) = weak.upgrade() else { break };
                    if app.dirty.swap(false, Ordering::Relaxed) {
                        let _ = app.bus.send(json!({ "type": "state" }));
                    }
                }
            });
        }
        Ok(app)
    }

    pub fn port(&self) -> u16 {
        self.port.load(Ordering::Relaxed)
    }

    /// Tells every open page that `/api/state` changed.
    pub fn state_changed(&self) {
        self.dirty.store(true, Ordering::Relaxed);
    }

    /// A project's switches and the warnings about its file. Read again after `max_age_secs`.
    pub fn switches(&self, project: &crate::projects::Project, max_age_secs: u64) -> (Switches, Vec<String>) {
        if let Some((at, s, w)) = self.switch_cache.lock().unwrap_or_else(|e| e.into_inner()).get(&project.id) {
            if at.elapsed().as_secs() < max_age_secs {
                return (*s, w.clone());
            }
        }
        let defaults = crate::switches::computer(&self.paths).defaults;
        let (s, w, _) = crate::switches::for_project(&project.folder, &crate::projects::default_branch(&self.db, project), defaults);
        self.switch_cache.lock().unwrap_or_else(|e| e.into_inner()).insert(project.id, (Instant::now(), s, w.clone()));
        (s, w)
    }

    /// The Chief's provider, model and effort; `None` is the CLI's own default.
    pub fn chief_pick(&self) -> (String, Option<String>, Option<String>) {
        let get = |k: &str| self.db.kv_get(k).filter(|v| !v.is_empty());
        (get("chief.provider").unwrap_or_else(|| "claude".into()), get("chief.model"), get("chief.effort"))
    }

    /// What a session Hersir Slim starts needs to find this same program again.
    pub fn session_env(&self) -> Vec<(String, String)> {
        self.paths.home_override().map(|h| vec![("HERSIR_SLIM_HOME".to_string(), h.display().to_string())]).unwrap_or_default()
    }

    /// The environment of a session that is not the Chief's: it carries its role, so that `hersir-slim mcp` (when the
    /// user has that among their own MCP servers) doesn't hand it the Chief's tools.
    pub fn session_env_as(&self, role: &str) -> Vec<(String, String)> {
        let mut env = self.session_env();
        env.push((crate::mcp::ROLE.to_string(), role.to_string()));
        env
    }

    pub fn publish(&self, event: Value) {
        let _ = self.bus.send(event);
    }

    /// A line for `get_updates`: what an MCP client should hear the next time it asks.
    pub fn update(&self, text: &str) {
        let id = self.db.exec("INSERT INTO updates(at, text) VALUES (?1, ?2)", rusqlite::params![now_ms(), text]);
        // Nobody may ever ask; keep only the latest.
        if id % 50 == 0 {
            self.db.exec("DELETE FROM updates WHERE id <= ?1", [id - 200]);
        }
    }

    pub fn turn_running(&self, key: &str) -> bool {
        self.turns.lock().unwrap_or_else(|e| e.into_inner()).contains_key(key)
    }

    /// Sends `control` to the running turn `key`. False when no such turn runs.
    pub fn control(&self, key: &str, control: Control) -> bool {
        self.turns.lock().unwrap_or_else(|e| e.into_inner()).get(key).is_some_and(|t| t.control.send(control).is_ok())
    }
}

/// Where this program's file is. Linux adds " (deleted)" when the file was replaced after the start; the new file
/// at the same place is the one to run then.
fn own_exe() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("hersir-slim"));
    match exe.to_str().and_then(|s| s.strip_suffix(" (deleted)")) {
        Some(clean) => PathBuf::from(clean),
        None => exe,
    }
}

/// Writes a file only its owner can read.
pub fn write_private(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    std::fs::write(path, text)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}
