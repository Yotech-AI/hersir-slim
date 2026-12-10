//! The timed check: every `check-every` minutes the program looks for merged work and new projects, and when
//! something is under way or waiting, has the Chief look at where things stand.
use std::time::Duration;

use crate::app::AppRef;
use crate::paths::now_ms;
use crate::{chief, jobs, projects, state, switches};

/// What the Chief is told at a timed check, or `None` when nothing is under way or waiting.
pub fn check_text(app: &AppRef) -> Option<String> {
    let all = projects::list(&app.db);
    let active: Vec<&projects::Project> = all.iter().filter(|p| {
        matches!(state::status(jobs::latest(&app.db, p.id).as_ref()), "working" | "checking" | "asks" | "waiting")
    }).collect();
    if active.is_empty() && state::questions(app).is_empty() {
        return None;
    }
    let mut text = String::from("Timed check. These projects have work under way or waiting:\n\n");
    text.push_str(&active.iter().map(|p| state::project_brief(app, p)).collect::<Vec<_>>().join("\n\n"));
    let qs = state::questions(app);
    if !qs.is_empty() {
        text.push_str(&format!("\n\n{} permission question(s) from a CLI wait for the user in the chat.", qs.len()));
    }
    text.push_str("\n\nLook only for what needs doing: a coordinator that has been silent for long (read_coordinator), a question you can answer, something the user should hear now. If nothing does, answer with exactly <quiet/>.");
    Some(text)
}

/// One round of the timer's work. Returns whether the Chief was woken.
pub async fn round(app: &AppRef) -> bool {
    let a = app.clone();
    let _ = tokio::task::spawn_blocking(move || {
        jobs::look_for_merges(&a);
        let found = projects::scan(&a);
        if !found.is_empty() {
            let names: Vec<String> = found.iter().map(|p| p.name.clone()).collect();
            chief::event(&a, &format!("New project(s) picked up from the projects-in folder: {}. Tell the user in a line.", names.join(", ")));
        }
    }).await;
    match check_text(app) {
        Some(text) if !app.chief.busy.load(std::sync::atomic::Ordering::Relaxed) => {
            chief::event(app, &text);
            true
        }
        _ => false,
    }
}

/// How long a kept CLI process may sit unused before it is ended; the next turn then starts one again.
const KEEP_IDLE: Duration = Duration::from_secs(30 * 60);

pub fn start(app: &AppRef) {
    let app = app.clone();
    tokio::spawn(async move {
        let mut last = now_ms();
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
            let idle: Vec<_> = {
                let mut live = app.live.lock().unwrap_or_else(|e| e.into_inner());
                let keys: Vec<String> = live.iter().filter(|(_, l)| l.idle() > KEEP_IDLE).map(|(k, _)| k.clone()).collect();
                keys.iter().filter_map(|k| live.remove(k)).collect()
            };
            for l in idle {
                l.close(false).await;
            }
            let Some(every) = switches::computer(&app.paths).check_every else {
                last = now_ms();
                continue;
            };
            if now_ms() - last >= every as i64 * 60_000 {
                last = now_ms();
                round(&app).await;
            }
        }
    });
}
