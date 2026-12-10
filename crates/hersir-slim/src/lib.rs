//! Hersir Slim: one chat with a Chief that coordinates coding CLIs across projects.
pub mod app;
pub mod blocks;
pub mod chat;
pub mod chief;
pub mod client;
pub mod db;
pub mod git;
pub mod http;
pub mod jobs;
pub mod mcp;
pub mod memory;
pub mod paths;
pub mod procs;
pub mod projects;
pub mod prompts;
pub mod provider;
pub mod session;
pub mod state;
pub mod switches;
pub mod timer;
pub mod tools;
pub mod usage;

use std::sync::atomic::Ordering;

/// Runs the program until it is asked to stop: the Chief, the timer, the local API and the chat page.
pub async fn serve(paths: paths::Paths, port: u16) -> anyhow::Result<()> {
    if let Some(running) = tokio::task::spawn_blocking({
        let paths = paths.clone();
        move || client::Client::find(&paths)
    }).await? {
        anyhow::bail!("Hersir Slim is already running at http://127.0.0.1:{}/", running.port);
    }
    // One program per data folder: the lock is held for as long as this one runs.
    paths.ensure()?;
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(paths.data.join("lock"))?;
    if lock.try_lock().is_err() {
        anyhow::bail!("Hersir Slim is already running, or starting, on this data folder ({}).", paths.data.display());
    }
    let app = app::App::open(paths)?;
    let (port, listener) = http::listen(&app, port).await?;
    app::write_private(&app.paths.port_file(), &port.to_string())?;
    chat::close_open(&app.db);
    // What a program that was killed left open: nobody waits for those questions any more, and those runs ended.
    app.db.exec("UPDATE questions SET status = 'gone' WHERE status = 'open'", []);
    app.db.exec("UPDATE runs SET ended_at = started_at WHERE ended_at IS NULL", []);
    chief::start(&app);
    jobs::recover(&app);
    timer::start(&app);
    refresh_models(&app);
    {
        let app = app.clone();
        tokio::task::spawn_blocking(move || projects::scan(&app));
    }
    tracing::info!("Hersir Slim listens on http://127.0.0.1:{port}/");
    let watch = app.clone();
    tokio::spawn(async move {
        // Ctrl-C or a polite kill stops it cleanly. A closed terminal doesn't stop it: `open` starts it from one.
        #[cfg(unix)]
        {
            use tokio::signal::unix::{signal, SignalKind};
            if let (Ok(mut term), Ok(mut hup)) = (signal(SignalKind::terminate()), signal(SignalKind::hangup())) {
                loop {
                    tokio::select! {
                        _ = tokio::signal::ctrl_c() => break,
                        _ = term.recv() => break,
                        _ = hup.recv() => {}
                    }
                }
                watch.quit.store(true, Ordering::Relaxed);
                return;
            }
        }
        let _ = tokio::signal::ctrl_c().await;
        watch.quit.store(true, Ordering::Relaxed);
    });
    let port_file = app.paths.port_file();
    let result = http::serve(app.clone(), listener).await;
    app.quit.store(true, Ordering::Relaxed);
    // Sessions that are working are stopped, so nothing goes on in a project's folder after the program is gone.
    // Their jobs keep their state: the next start finds them and tells the Chief.
    let working: Vec<String> = app.turns.lock().unwrap_or_else(|e| e.into_inner()).keys().cloned().collect();
    for key in &working {
        app.control(key, provider::Control::Stop);
    }
    for _ in 0..60 {
        if app.turns.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    // Let the kept CLI processes end by themselves before the program goes.
    let kept: Vec<_> = app.live.lock().unwrap_or_else(|e| e.into_inner()).drain().map(|(_, live)| live).collect();
    for live in kept {
        live.close(false).await;
    }
    // The port file is this program's only while it still names this program's port.
    if std::fs::read_to_string(&port_file).is_ok_and(|p| p.trim() == port.to_string()) {
        let _ = std::fs::remove_file(port_file);
    }
    drop(lock);
    result
}

/// Asks Claude Code which models it has, in the background. It costs no tokens.
pub fn refresh_models(app: &app::AppRef) {
    let app = app.clone();
    tokio::spawn(async move {
        let found = provider::claude::models(app.claude_bin.as_deref(), &app.paths.chief_dir()).await;
        if !found.is_empty() {
            *app.models.lock().unwrap_or_else(|e| e.into_inner()) = found;
            app.state_changed();
        }
    });
}
