//! A job is one piece of work in one project, on one branch: from the Chief's request, through the coordinator and
//! the checks, to a pull request or a merge. This list is what replaced the board; the user never sees it as one.
use std::path::PathBuf;

use anyhow::Result;
use futures::FutureExt;
use rusqlite::{params, Row};
use serde::Serialize;

use crate::app::AppRef;
use crate::blocks::{self, Status};
use crate::chief;
use crate::db::Db;
use crate::git;
use crate::paths::now_ms;
use crate::projects::{self, Project};
use crate::prompts;
use crate::provider::{Outcome, TurnSpec};
use crate::session::{self, project_key, RunSpec};
use crate::switches::Switches;

/// A job's status is one of:
/// queued (waits for a free place), working, checking, delivering (pushing, pull request, merge), question (the
/// coordinator asks), in_review (a pull request waits), merged, done (finished, nothing to deliver), failed,
/// no_result (the coordinator gave no result block twice), waiting_user (three failed rounds, a check that didn't
/// count, interrupted), stopped.
#[derive(Clone, Debug, Serialize)]
pub struct Job {
    pub id: i64,
    pub project_id: i64,
    pub title: String,
    pub request: String,
    pub status: String,
    pub branch: Option<String>,
    pub commit_sha: Option<String>,
    pub tested_sha: Option<String>,
    pub checks: String,
    pub rounds: i64,
    pub nudged: bool,
    pub question: Option<String>,
    pub summary: Option<String>,
    pub pr_url: Option<String>,
    pub pending: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

const COLS: &str = "id, project_id, title, request, status, branch, commit_sha, tested_sha, checks, rounds, nudged, question, summary, pr_url, pending, created_at, updated_at";
/// After three rounds that didn't pass, the job waits for the user.
const MAX_ROUNDS: i64 = 3;

fn row(r: &Row) -> rusqlite::Result<Job> {
    Ok(Job {
        id: r.get(0)?, project_id: r.get(1)?, title: r.get(2)?, request: r.get(3)?, status: r.get(4)?, branch: r.get(5)?,
        commit_sha: r.get(6)?, tested_sha: r.get(7)?, checks: r.get(8)?, rounds: r.get(9)?, nudged: r.get(10)?,
        question: r.get(11)?, summary: r.get(12)?, pr_url: r.get(13)?, pending: r.get(14)?, created_at: r.get(15)?, updated_at: r.get(16)?,
    })
}

pub fn get(db: &Db, id: i64) -> Option<Job> {
    db.one(&format!("SELECT {COLS} FROM jobs WHERE id = ?1"), [id], row)
}

pub fn latest(db: &Db, project: i64) -> Option<Job> {
    db.one(&format!("SELECT {COLS} FROM jobs WHERE project_id = ?1 ORDER BY id DESC LIMIT 1"), [project], row)
}

pub fn recent(db: &Db, project: i64, n: i64) -> Vec<Job> {
    db.all(&format!("SELECT {COLS} FROM jobs WHERE project_id = ?1 ORDER BY id DESC LIMIT ?2"), [project, n], row)
}

/// Nothing more happens to a closed job; a new request starts a new one.
pub fn is_closed(status: &str) -> bool {
    matches!(status, "merged" | "done")
}

fn set_status(app: &AppRef, id: i64, status: &str) {
    app.db.exec("UPDATE jobs SET status = ?2, updated_at = ?3 WHERE id = ?1", params![id, status, now_ms()]);
    app.state_changed();
}

/// The first ten characters. What a coordinator calls a commit need not be one, nor plain ASCII.
pub fn short(sha: &str) -> &str {
    sha.char_indices().nth(10).map_or(sha, |(i, _)| &sha[..i])
}

fn label(project: &Project, job: &Job) -> String {
    format!("{} · job #{} \"{}\"", project.name, job.id, job.title)
}

/// The job comes to rest in `status`, and the Chief hears why.
/// A job that was stopped says so in the chat, and where its work so far was left. The Chief isn't woken: whoever
/// stopped it knows, and the Chief sees it in the project's state.
fn stopped(app: &AppRef, job_id: i64) {
    set_status(app, job_id, "stopped");
    let Some(job) = get(&app.db, job_id) else { return };
    let Some(project) = projects::get(&app.db, job.project_id) else { return };
    let branch = git::current_branch(&project.folder).map(|b| format!(", on branch `{b}`")).unwrap_or_default();
    let loose = match git::changes(&project.folder, 500).len() {
        0 => String::new(),
        1 => ", with one file changed or added that isn't committed".to_string(),
        n => format!(", with {n} files changed or added that aren't committed"),
    };
    let text = format!("Stopped {}'s job #{} \"{}\". What it had done so far is in the folder{branch}{loose}.", project.name, job.id, job.title);
    crate::chat::post(app, "note", &text, &[], false);
    app.update(&text);
}

fn rest(app: &AppRef, job_id: i64, status: &str, tell: &str) {
    set_status(app, job_id, status);
    chief::event(app, tell);
}

pub struct Ask {
    /// What the Chief adds.
    pub instructions: String,
    /// The user's own words, passed on as written.
    pub user_message: Option<String>,
    pub attachments: Vec<PathBuf>,
    pub new_job: bool,
    pub title: Option<String>,
    /// Start a new job even though the folder holds changes nobody committed.
    pub with_changes: bool,
}

fn compose(ask: &Ask) -> String {
    let mut out = String::new();
    if !ask.instructions.trim().is_empty() {
        out.push_str(&format!("[From the Chief]\n{}", ask.instructions.trim()));
    }
    if let Some(u) = ask.user_message.as_deref().filter(|u| !u.trim().is_empty()) {
        out.push_str(&format!("\n\n[The user's own words, as written]\n{u}"));
    }
    if !ask.attachments.is_empty() {
        let files: Vec<String> = ask.attachments.iter().map(|p| format!("- {}", p.display())).collect();
        out.push_str(&format!("\n\n[Files the user attached; read them]\n{}", files.join("\n")));
    }
    out.trim().to_string()
}

/// Hands a project's coordinator a request: a new job, a follow-up or an answer on the job in progress, or (when the
/// coordinator is busy) something it gets as soon as its current step ends. Returns at once with what happened.
pub fn ask(app: &AppRef, project: &Project, ask: Ask) -> Result<String> {
    let message = compose(&ask);
    if message.is_empty() {
        anyhow::bail!("There is nothing to pass on: give instructions.");
    }
    // Everything from here to the start of the driving happens under this lock: two requests at the same moment
    // can't both start a job, and the job loop's end (which takes the lock too) can't miss what is parked here.
    let mut driving = app.driving.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(job) = driving.get(&project.id).and_then(|id| get(&app.db, *id)) {
        let pending = match job.pending.as_deref() {
            Some(p) if !p.is_empty() => format!("{p}\n\n---\n\n{message}"),
            _ => message,
        };
        app.db.exec("UPDATE jobs SET pending = ?2 WHERE id = ?1", params![job.id, pending]);
        return Ok(format!(
            "{}'s coordinator is busy with job #{} (\"{}\"). It gets this as soon as its current step ends, as a follow-up on that job{}.",
            project.name, job.id, job.title, if ask.new_job { " (not as a job of its own: a project works on one job at a time)" } else { "" }
        ));
    }
    let last = latest(&app.db, project.id);
    let (job_id, prompt, said) = match last.filter(|j| !ask.new_job && !is_closed(&j.status)) {
        Some(job) => {
            let answer = job.status == "question";
            // What was parked for this job and never passed on (the program stopped, the job waited) goes along now.
            let message = match job.pending.as_deref().filter(|p| !p.trim().is_empty()) {
                Some(p) => {
                    app.db.exec("UPDATE jobs SET pending = NULL WHERE id = ?1", [job.id]);
                    format!("{p}\n\n---\n\n{message}")
                }
                None => message,
            };
            app.db.exec(
                "UPDATE jobs SET nudged = 0, rounds = 0, question = NULL, request = request || ?2, updated_at = ?3 WHERE id = ?1",
                params![job.id, format!("\n\n--- {} ---\n\n{message}", if answer { "Answer" } else { "Follow-up" }), now_ms()],
            );
            let branch = job.branch.as_deref().map(|b| format!(", branch `{b}`")).unwrap_or_default();
            let lead = if answer { "The answer to your question on" } else { "A follow-up on" };
            (
                job.id,
                format!("{lead} job #{} (\"{}\"{branch}). Go on with that job on its branch.\n\n{message}", job.id, job.title),
                format!("Passed on to {}'s coordinator as {} job #{} (\"{}\").", project.name, if answer { "the answer on" } else { "a follow-up on" }, job.id, job.title),
            )
        }
        None => {
            // A new job starts a new branch. Work in the folder that isn't committed is somebody's; don't sweep it along.
            let loose = git::changes(&project.folder, 6).into_iter().filter(|l| !l.starts_with("??")).collect::<Vec<_>>();
            if !loose.is_empty() && !ask.with_changes {
                anyhow::bail!(
                    "{} has changes that aren't committed ({}), and a new job starts a new branch. Ask the user whether to commit or stash them first; to start anyway and have the coordinator deal with them, call again with with_changes: true.",
                    project.name, loose.join(", "));
            }
            let message = if loose.is_empty() { message } else {
                format!("{message}\n\n[From the program] The folder holds uncommitted changes that are not yours ({}). Before anything else, put them aside with `git stash push -m \"before this Hersir job\"`, so they are not lost and not mixed into your commits, and say in your summary that the user gets them back with `git stash pop`.", loose.join(", "))
            };
            let title = ask.title.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string).unwrap_or_else(|| {
                let from = ask.user_message.as_deref().filter(|u| !u.trim().is_empty()).unwrap_or(&ask.instructions);
                from.trim().lines().next().unwrap_or("Job").chars().take(70).collect()
            });
            let now = now_ms();
            let id = app.db.exec(
                "INSERT INTO jobs(project_id, title, request, status, created_at, updated_at) VALUES (?1, ?2, ?3, 'queued', ?4, ?4)",
                params![project.id, title, message, now],
            );
            if id <= 0 {
                anyhow::bail!("The job couldn't be saved (the program's log says why). Nothing was started.");
            }
            (
                id,
                format!("New job #{id}: \"{title}\". Start a new branch for it from the up-to-date default branch.\n\n{message}"),
                format!("{}'s coordinator started on job #{id} (\"{title}\"). You hear when it finishes, asks something or fails.", project.name),
            )
        }
    };
    driving.insert(project.id, job_id);
    drop(driving);
    app.stop_asked.lock().unwrap_or_else(|e| e.into_inner()).remove(&project.id);
    set_status(app, job_id, "queued");
    let busy = Driving { app: app.clone(), project: project.id };
    let (app, name) = (app.clone(), project.name.clone());
    tokio::spawn(async move {
        let _busy = busy;
        // A fault in the program itself must not leave the job looking busy for ever.
        if std::panic::AssertUnwindSafe(drive(&app, job_id, prompt)).catch_unwind().await.is_err() {
            rest(&app, job_id, "failed", &format!("{name} · job #{job_id}: Hersir Slim itself hit a fault while driving this job (its log has the details). The work so far is in the project's folder. Tell the user."));
        }
    });
    Ok(said)
}

/// Marks a project as having its job driven. When it goes away, however the driving ends, the project is free again.
struct Driving {
    app: AppRef,
    project: i64,
}

impl Drop for Driving {
    fn drop(&mut self) {
        self.app.driving.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.project);
        self.app.stop_asked.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.project);
        self.app.switch_cache.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.project);
        self.app.state_changed();
    }
}

fn take_pending(app: &AppRef, job_id: i64) -> Option<String> {
    let p = get(&app.db, job_id)?.pending.filter(|p| !p.trim().is_empty())?;
    app.db.exec("UPDATE jobs SET pending = NULL, rounds = 0, request = request || ?2 WHERE id = ?1", params![job_id, format!("\n\n--- Follow-up ---\n\n{p}")]);
    Some(format!("This came in for the same job while you were working. Take it into account, then report again.\n\n{p}"))
}

/// What a coordinator that starts a fresh session is told about the project's earlier jobs.
fn earlier_jobs(app: &AppRef, project: &Project, current: i64) -> String {
    let jobs: Vec<String> = recent(&app.db, project.id, 6).into_iter().filter(|j| j.id != current).map(|j| {
        format!("- #{} \"{}\": {}{}{}", j.id, j.title, j.status,
            j.branch.map(|b| format!(", branch `{b}`")).unwrap_or_default(),
            j.pr_url.map(|u| format!(", {u}")).unwrap_or_default())
    }).collect();
    if jobs.is_empty() { String::new() } else { format!("[Earlier jobs in this project, newest first, for your orientation]\n{}\n\n", jobs.join("\n")) }
}

/// Waits for a place to work (`working-at-once`). The job shows as queued while it waits and as `then` once it has
/// the place. `None` when it was told to stop, or the program stops, before a place came free.
async fn place(app: &AppRef, job: &Job, then: &str) -> Option<tokio::sync::OwnedSemaphorePermit> {
    let mut waited = false;
    loop {
        if app.stop_asked.lock().unwrap_or_else(|e| e.into_inner()).remove(&job.project_id) || app.quit.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        if let Ok(place) = app.slots.clone().try_acquire_owned() {
            set_status(app, job.id, then);
            return Some(place);
        }
        if !waited {
            set_status(app, job.id, "queued");
            waited = true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
}

async fn coordinator_turn(app: &AppRef, job: &Job, prompt: &str, switches: &Switches, default_branch: &str, status: &str) -> Outcome {
    let Some(_place) = place(app, job, status).await else { return Outcome { stopped: true, ..Outcome::default() } };
    let mut outcome = Outcome::default();
    for attempt in 0..2 {
        let Some(project) = projects::get(&app.db, job.project_id) else { break };
        let fresh = project.session_id.is_none();
        let spec = RunSpec {
            key: project_key(project.id),
            role: "coordinator",
            job_id: Some(job.id),
            turn: TurnSpec {
                cwd: project.folder.clone(),
                session_id: project.session_id.clone().unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
                resume: !fresh,
                prompt: if fresh { format!("{}{prompt}", earlier_jobs(app, &project, job.id)) } else { prompt.to_string() },
                system: Some(prompts::coordinator(&project.name, default_branch, switches, git::origin_url(&project.folder).is_some())),
                model: project.model.clone(),
                effort: project.effort.clone(),
                add_dirs: vec![app.paths.uploads()],
                env: app.session_env_as("coordinator"),
                ..TurnSpec::default()
            },
            project: Some(project.clone()),
        };
        outcome = session::run(app, spec, |_| {}).await;
        if attempt == 0 && !fresh && session::session_lost(&outcome) {
            projects::set_session(&app.db, project.id, None);
            continue;
        }
        if let Some(id) = outcome.session_id.as_deref().filter(|s| !s.is_empty()) {
            projects::set_session(&app.db, project.id, Some(id));
        }
        break;
    }
    outcome
}

enum Checked {
    Pass,
    Fail(String),
    /// The check ran but can't be trusted, or couldn't run.
    NotCounted(String),
    Stopped,
}

/// A fresh session checks the finished commit in the project's folder. It counts only when the folder ends as it
/// started: the same commit checked out, no tracked file changed.
async fn check(app: &AppRef, project: &Project, job: &Job, role: &'static str, commit: &str, default_branch: &str) -> Checked {
    let Some(_place) = place(app, job, "checking").await else { return Checked::Stopped };
    let base = if git::rev(&project.folder, &format!("origin/{default_branch}")).is_some() { format!("origin/{default_branch}") } else { default_branch.to_string() };
    let branch = job.branch.clone().or_else(|| git::current_branch(&project.folder)).unwrap_or_else(|| "(no branch)".into());
    let system = match role {
        "pentester" => prompts::pentester(&project.name, commit, &branch, &base),
        _ => prompts::tester(&project.name, commit, &branch, &base),
    };
    // The checker gets one chance to put right a check that can't count: files it left changed, a commit it left,
    // an answer without a verdict. The same session goes on, so it knows what it did.
    let session_id = uuid::Uuid::new_v4().to_string();
    let mut prompt = format!("What was asked (job #{}, \"{}\"):\n\n{}\n\nWhat the coordinator says it did:\n\n{}",
        job.id, job.title, job.request, job.summary.as_deref().unwrap_or("(no summary)"));
    for attempt in 0..2 {
        let spec = RunSpec {
            key: project_key(project.id),
            role,
            project: Some(project.clone()),
            job_id: Some(job.id),
            turn: TurnSpec {
                cwd: project.folder.clone(),
                session_id: session_id.clone(),
                resume: attempt > 0,
                prompt: prompt.clone(),
                system: Some(system.clone()),
                model: project.model.clone(),
                effort: project.effort.clone(),
                add_dirs: vec![app.paths.uploads()],
                env: app.session_env_as(role),
                ..TurnSpec::default()
            },
        };
        let out = session::run(app, spec, |_| {}).await;
        if out.stopped {
            return Checked::Stopped;
        }
        if !out.ok {
            return Checked::NotCounted(format!("The {role} couldn't run. {}", out.error.unwrap_or_default()));
        }
        let verdict = blocks::check(&out.text);
        let (why, put_right) = if git::head(&project.folder).as_deref() != Some(commit) {
            (format!("The {role} left the folder at another commit than the one it had to check, so its check doesn't count."),
             format!("The folder is no longer at the commit you had to check. Check out `{branch}` again so that HEAD is {commit}, change nothing else, and end with your verdict block again."))
        } else if !git::tracked_clean(&project.folder) {
            // `git status` lines without their two status letters
            let files = git::changes(&project.folder, 5).iter().map(|l| l.get(3..).unwrap_or(l).trim().to_string()).collect::<Vec<_>>().join(", ");
            (format!("The {role} changed files in the folder ({files}), so its check doesn't count."),
             format!("Your check left tracked files changed: {files}. It only counts when the folder is as you found it. Put those files back as they were (for example `git checkout -- <file>`), leave everything else alone, and end with your verdict block again."))
        } else {
            match verdict {
                Some(c) if c.pass => return Checked::Pass,
                Some(c) => return Checked::Fail(if c.findings.is_empty() { blocks::without_blocks(&out.text) } else { c.findings }),
                None => (format!("The {role} gave no verdict."),
                         "Your answer has no verdict block. End with the <hersir-check> block as described: the verdict, pass or fail, and your findings.".to_string()),
            }
        };
        if attempt > 0 {
            return Checked::NotCounted(why);
        }
        prompt = put_right;
    }
    Checked::NotCounted(format!("The {role} gave no verdict."))
}

fn add_check(app: &AppRef, job_id: i64, line: &str) {
    app.db.exec("UPDATE jobs SET checks = checks || ?2 WHERE id = ?1", params![job_id, format!("{line}\n")]);
}

/// Takes a job from where it is to where it next has to wait: for the user, for a review, or for nothing. Whatever
/// way the steps end, something that came in for the job meanwhile is not left behind.
async fn drive(app: &AppRef, job_id: i64, first: String) {
    let mut prompt = first;
    loop {
        steps(app, job_id, prompt).await;
        // Under the lock that `ask` parks things under: after this look, a new request starts the driving itself.
        let mut driving = app.driving.lock().unwrap_or_else(|e| e.into_inner());
        let job = get(&app.db, job_id);
        let parked = job.as_ref().and_then(|j| j.pending.clone()).filter(|p| !p.trim().is_empty());
        let quitting = app.quit.load(std::sync::atomic::Ordering::Relaxed);
        match (job, parked) {
            (Some(job), Some(parked)) if !quitting && job.status == "stopped" => {
                // The user stopped the job; what waited for it doesn't start it again.
                app.db.exec("UPDATE jobs SET pending = NULL WHERE id = ?1", [job_id]);
                driving.remove(&job.project_id);
                drop(driving);
                let first: String = parked.chars().take(300).collect();
                crate::chat::post(app, "note", &format!("A follow-up that waited for job #{job_id} was not passed on, because the job was stopped:\n\n{first}"), &[], false);
                return;
            }
            (Some(_), Some(_)) if !quitting => {
                drop(driving);
                match take_pending(app, job_id) {
                    Some(p) => prompt = p,
                    None => return,
                }
            }
            (job, _) => {
                if let Some(job) = job {
                    driving.remove(&job.project_id);
                }
                return;
            }
        }
    }
}

async fn steps(app: &AppRef, job_id: i64, first: String) {
    let mut prompt = first;
    let mut delivering = false;
    // Files Git doesn't know that were here before this job's work: they are not the job's to commit.
    let mut untracked_before: Option<std::collections::HashSet<String>> = None;
    let mut asked_about_new_files = false;
    loop {
        let (Some(job), Some(project)) = (get(&app.db, job_id), get(&app.db, job_id).and_then(|j| projects::get(&app.db, j.project_id))) else { return };
        let (switches, _) = app.switches(&project, 0);
        let default_branch = projects::default_branch(&app.db, &project);
        let who = label(&project, &job);
        if untracked_before.is_none() {
            untracked_before = Some(git::untracked(&project.folder, 5000).into_iter().collect());
        }

        let out = coordinator_turn(app, &job, &prompt, &switches, &default_branch, if delivering { "delivering" } else { "working" }).await;
        if out.stopped {
            if app.quit.load(std::sync::atomic::Ordering::Relaxed) {
                return; // the program is stopping: the job keeps its state, and the next start picks it up
            }
            return stopped(app, job_id);
        }
        if !out.ok {
            let why = out.error.unwrap_or_else(|| "The coordinator's session ended without an answer.".into());
            app.db.exec("UPDATE jobs SET summary = ?2 WHERE id = ?1", params![job_id, why]);
            return rest(app, job_id, "failed", &format!("{who}: the coordinator's session failed. {why}"));
        }
        if let Some(p) = take_pending(app, job_id) {
            prompt = p;
            delivering = false;
            continue;
        }
        let Some(r) = blocks::result(&out.text) else {
            if !job.nudged {
                app.db.exec("UPDATE jobs SET nudged = 1 WHERE id = ?1", [job_id]);
                prompt = prompts::NUDGE.to_string();
                continue;
            }
            let said: String = blocks::without_blocks(&out.text).chars().rev().take(1500).collect::<Vec<_>>().into_iter().rev().collect();
            app.db.exec("UPDATE jobs SET summary = ?2 WHERE id = ?1", params![job_id, said]);
            return rest(app, job_id, "no_result", &format!(
                "{who}: the coordinator ended twice without saying where the job stands. The end of its last answer:\n\n{said}\n\nAsk it to go on (ask_coordinator) or tell the user."));
        };
        app.db.exec(
            "UPDATE jobs SET nudged = 0, summary = ?2, branch = COALESCE(?3, branch), pr_url = COALESCE(?4, pr_url), question = ?5 WHERE id = ?1",
            params![job_id, r.summary, r.branch, r.pr, (!r.question.is_empty()).then_some(&r.question)],
        );
        match r.status {
            Some(Status::Question) => {
                let q = if r.question.is_empty() { r.summary.clone() } else { r.question.clone() };
                return rest(app, job_id, "question", &format!(
                    "{who}: the coordinator asks:\n\n{q}\n\nAnswer it yourself with answer_question when the user's words or your memory settle it; otherwise ask the user."));
            }
            Some(Status::Failed) | None => {
                return rest(app, job_id, "failed", &format!("{who}: the coordinator says it couldn't do it.\n\n{}", r.summary));
            }
            Some(Status::Finished) => {}
        }
        let commit = r.commit.as_deref().and_then(|c| git::rev(&project.folder, c));

        if delivering {
            return delivered(app, &project, job_id, &switches, &default_branch, r.summary.as_str());
        }

        // The finished commit has to be what is checked out, with nothing left uncommitted: that is what gets checked.
        let head = git::head(&project.folder);
        let problem = match (&commit, &head) {
            (None, _) => Some("Your result names no commit that exists in this repository. Commit the work and report again with the full hash in `commit:`.".to_string()),
            (Some(c), Some(h)) if c != h => Some(format!(
                "Your result names commit {}, but the folder is at {}. The checks run on what is checked out: check out the job's branch at the finished commit and report again.", short(c), short(h))),
            _ if !git::tracked_clean(&project.folder) => Some(format!(
                "There are uncommitted changes to tracked files ({}). Commit them or undo them, then report again with the commit.", git::changes(&project.folder, 5).join(", "))),
            _ => None,
        };
        // New files that are in no commit would be there for the checker and missing from what gets pushed. The
        // coordinator is asked about them once; files that were here before the job are left out of it.
        let new_files: Vec<String> = if problem.is_none() && !asked_about_new_files {
            let before = untracked_before.clone().unwrap_or_default();
            git::untracked(&project.folder, 5000).into_iter().filter(|f| !before.contains(f)).take(8).collect()
        } else {
            Vec::new()
        };
        if !new_files.is_empty() {
            asked_about_new_files = true;
            prompt = format!(
                "These files are new in the folder but in no commit: {}. If they belong to the work, commit them and report again with the new commit. If they don't (a test's output, a build), leave them and report again as you did.",
                new_files.join(", "));
            continue;
        }
        if let Some(p) = problem {
            if job.rounds + 1 >= MAX_ROUNDS {
                return rest(app, job_id, "waiting_user", &format!("{who}: the coordinator reported finished {MAX_ROUNDS} times without a clean commit to check. The last problem: {p}"));
            }
            app.db.exec("UPDATE jobs SET rounds = rounds + 1 WHERE id = ?1", [job_id]);
            prompt = p;
            continue;
        }
        let commit = commit.unwrap_or_default();
        app.db.exec("UPDATE jobs SET commit_sha = ?2 WHERE id = ?1", params![job_id, commit]);
        let job = get(&app.db, job_id).unwrap_or(job);

        let mut failed: Option<(&str, String)> = None;
        for (on, role) in [(switches.testing, "tester"), (switches.pentest, "pentester")] {
            if !on {
                continue;
            }
            match check(app, &project, &job, role, &commit, &default_branch).await {
                Checked::Pass => add_check(app, job_id, &format!("{role}: pass on {}", short(&commit))),
                Checked::Fail(findings) => {
                    add_check(app, job_id, &format!("{role}: fail on {}", short(&commit)));
                    failed = Some((role, findings));
                    break;
                }
                Checked::NotCounted(why) => {
                    add_check(app, job_id, &format!("{role}: didn't count on {}", short(&commit)));
                    return rest(app, job_id, "waiting_user", &format!("{who}: {why} The work is at commit {} on branch `{}`. Tell the user, or ask the coordinator to report again to run the checks once more.",
                        short(&commit), job.branch.as_deref().unwrap_or("?")));
                }
                Checked::Stopped if app.quit.load(std::sync::atomic::Ordering::Relaxed) => return,
                Checked::Stopped => return stopped(app, job_id),
            }
        }
        if let Some((role, findings)) = failed {
            if job.rounds + 1 >= MAX_ROUNDS {
                return rest(app, job_id, "waiting_user", &format!(
                    "{who}: the {role} failed it {MAX_ROUNDS} times in a row, so it waits for the user now. The last findings:\n\n{findings}\n\nTell the user what is wrong and ask how to go on."));
            }
            app.db.exec("UPDATE jobs SET rounds = rounds + 1 WHERE id = ?1", [job_id]);
            prompt = format!("The {role} checked commit {} and found:\n\n{findings}\n\nFix this on the same branch, commit, and report again with the result block.", short(&commit));
            continue;
        }
        app.db.exec("UPDATE jobs SET tested_sha = ?2, rounds = 0 WHERE id = ?1", params![job_id, commit]);
        if let Some(p) = take_pending(app, job_id) {
            prompt = p;
            continue;
        }
        let has_remote = git::origin_url(&project.folder).is_some();
        match prompts::deliver(&commit, &default_branch, &switches, has_remote) {
            Some(p) => {
                delivering = true;
                prompt = p;
            }
            None => {
                let job = get(&app.db, job_id).unwrap_or(job);
                let why = if has_remote { "pull-requests and merge are off in its hersir.md" } else { "the project has no remote" };
                return rest(app, job_id, "done", &format!(
                    "{who} is finished{}. The work is at commit {} on branch `{}`; nothing was pushed ({why}).\n\nThe coordinator's summary:\n{}",
                    checks_said(&job), short(&commit), job.branch.as_deref().unwrap_or("?"), job.summary.as_deref().unwrap_or("")));
            }
        }
    }
}

fn checks_said(job: &Job) -> String {
    // Only the checks of the commit that passed: an earlier round's failure isn't what was finished.
    let on = job.tested_sha.as_deref().map(|c| format!(" on {}", short(c)));
    let last: Vec<&str> = job.checks.lines().rev().filter(|l| on.as_deref().is_none_or(|on| l.ends_with(on))).take(2).collect();
    if last.is_empty() { " (no checks: testing and pentest are off)".to_string() } else { format!(" and checked ({})", last.into_iter().rev().collect::<Vec<_>>().join("; ")) }
}

/// After the coordinator pushed, opened the pull request or merged: where the job rests now.
fn delivered(app: &AppRef, project: &Project, job_id: i64, switches: &Switches, default_branch: &str, summary: &str) {
    let Some(job) = get(&app.db, job_id) else { return };
    let who = label(project, &job);
    let tested = job.tested_sha.clone().unwrap_or_default();
    // Asking the remote can take a while; the other sessions go on meanwhile.
    let fetched = tokio::task::block_in_place(|| git::fetch(&project.folder));
    let target = if git::rev(&project.folder, &format!("origin/{default_branch}")).is_some() { format!("origin/{default_branch}") } else { default_branch.to_string() };
    let merged = !tested.is_empty() && git::merged_into(&project.folder, &tested, &target);
    let pr = job.pr_url.as_deref().map(|u| format!(" Pull request: {u}.")).unwrap_or_default();
    let unreached = match &fetched {
        Err(e) if !merged => format!(" The remote couldn't be asked just now ({}), so this goes by the copy in the folder.", e.to_string().lines().next().unwrap_or("no answer")),
        _ => String::new(),
    };
    let tail = format!("{pr}{unreached}\n\nThe coordinator's summary:\n{summary}");
    if merged {
        rest(app, job_id, "merged", &format!("{who} is finished{} and merged into `{default_branch}`.{tail}", checks_said(&job)));
    } else if switches.merge {
        rest(app, job_id, "in_review", &format!("{who} is finished{}, but it isn't merged into `{default_branch}` yet although merge is on.{tail}", checks_said(&job)));
    } else if job.pr_url.is_some() {
        rest(app, job_id, "in_review", &format!("{who} is finished{} and waits for review.{tail}", checks_said(&job)));
    } else {
        rest(app, job_id, "in_review", &format!("{who} is finished{}. The coordinator gave no pull request address; ask it for one if the user needs it.{tail}", checks_said(&job)));
    }
}

/// For jobs whose pull request waits: fetch, and see whether the work got merged.
pub fn look_for_merges(app: &AppRef) {
    let waiting = app.db.all(&format!("SELECT {COLS} FROM jobs WHERE status = 'in_review'"), [], row);
    for job in waiting {
        let Some(project) = projects::get(&app.db, job.project_id) else { continue };
        let Some(tested) = job.tested_sha.clone() else { continue };
        if app.driving.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&project.id) || git::fetch(&project.folder).is_err() {
            continue;
        }
        let default_branch = projects::default_branch(&app.db, &project);
        let target = if git::rev(&project.folder, &format!("origin/{default_branch}")).is_some() { format!("origin/{default_branch}") } else { default_branch.clone() };
        if git::merged_into(&project.folder, &tested, &target) {
            rest(app, job.id, "merged", &format!("{} was merged into `{default_branch}`.", label(&project, &job)));
        }
    }
}

/// Jobs that were under way when the program last stopped can't still be: they wait for a word to go on.
pub fn recover(app: &AppRef) {
    let lost = app.db.all(&format!("SELECT {COLS} FROM jobs WHERE status IN ('queued', 'working', 'checking', 'delivering')"), [], row);
    for job in &lost {
        set_status(app, job.id, "waiting_user");
    }
    if !lost.is_empty() {
        let names: Vec<String> = lost.iter().filter_map(|j| projects::get(&app.db, j.project_id).map(|p| label(&p, j))).collect();
        chief::event(app, &format!(
            "The program was restarted while work was under way: {}. Nothing is lost, but it stopped. Ask each coordinator to go on (ask_coordinator, job \"continue\") unless the user said otherwise.",
            names.join("; ")));
    }
}

/// Stops what a project's coordinator (or its checker) is doing. False when nothing was running.
pub fn stop(app: &AppRef, project: &Project) -> bool {
    if app.control(&project_key(project.id), crate::provider::Control::Stop) {
        return true;
    }
    // No session runs, but its job may be waiting for a place to work: that wait is given up.
    let waits = app.driving.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&project.id);
    if waits {
        app.stop_asked.lock().unwrap_or_else(|e| e.into_inner()).insert(project.id);
    }
    waits
}
