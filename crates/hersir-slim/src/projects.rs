//! A project is a Git repository and the local folder it is checked out in.
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Result};
use rusqlite::{params, Row};
use serde::Serialize;

use crate::app::App;
use crate::db::Db;
use crate::git;
use crate::paths::{expand, now_ms};
use crate::switches;

#[derive(Clone, Debug, Serialize)]
pub struct Project {
    pub id: i64,
    pub name: String,
    pub folder: PathBuf,
    pub repo_url: Option<String>,
    pub provider: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub session_id: Option<String>,
    pub created_at: i64,
}

const COLS: &str = "id, name, folder, repo_url, provider, model, effort, session_id, created_at";

fn row(r: &Row) -> rusqlite::Result<Project> {
    Ok(Project {
        id: r.get(0)?,
        name: r.get(1)?,
        folder: PathBuf::from(r.get::<_, String>(2)?),
        repo_url: r.get(3)?,
        provider: r.get(4)?,
        model: r.get(5)?,
        effort: r.get(6)?,
        session_id: r.get(7)?,
        created_at: r.get(8)?,
    })
}

pub fn list(db: &Db) -> Vec<Project> {
    db.all(&format!("SELECT {COLS} FROM projects ORDER BY name COLLATE NOCASE"), [], row)
}

pub fn get(db: &Db, id: i64) -> Option<Project> {
    db.one(&format!("SELECT {COLS} FROM projects WHERE id = ?1"), [id], row)
}

/// By name (with or without `@`, any case), or by number.
pub fn find(db: &Db, name: &str) -> Option<Project> {
    let name = name.trim().trim_start_matches('@');
    db.one(&format!("SELECT {COLS} FROM projects WHERE name = ?1 COLLATE NOCASE"), [name], row)
        .or_else(|| name.parse::<i64>().ok().and_then(|id| get(db, id)))
}

pub fn need(db: &Db, name: &str) -> Result<Project> {
    find(db, name).ok_or_else(|| {
        let names: Vec<String> = list(db).into_iter().map(|p| p.name).collect();
        if names.is_empty() {
            anyhow!("There is no project \"{name}\". No projects have been added yet.")
        } else {
            anyhow!("There is no project \"{name}\". The projects are: {}.", names.join(", "))
        }
    })
}

fn by_folder(db: &Db, folder: &Path) -> Option<Project> {
    db.one(&format!("SELECT {COLS} FROM projects WHERE folder = ?1"), [folder.display().to_string()], row)
}

pub fn set_session(db: &Db, id: i64, session: Option<&str>) {
    db.exec("UPDATE projects SET session_id = ?2 WHERE id = ?1", params![id, session]);
}

pub fn set_pick(db: &Db, id: i64, provider: &str, model: Option<&str>, effort: Option<&str>) {
    db.exec("UPDATE projects SET provider = ?2, model = ?3, effort = ?4 WHERE id = ?1", params![id, provider, model, effort]);
}

/// `git@github.com:acme/shop.git` and `https://github.com/acme/shop` are the same repository.
pub fn same_repo(a: &str, b: &str) -> bool {
    fn norm(u: &str) -> String {
        let u = u.trim().trim_end_matches('/').trim_end_matches(".git").to_ascii_lowercase();
        let u = u.split_once("://").map(|(_, r)| r.to_string()).unwrap_or(u);
        let u = u.split_once('@').map(|(_, r)| r.to_string()).unwrap_or(u);
        u.replacen(':', "/", 1)
    }
    norm(a) == norm(b)
}

fn repo_name(repo: &str) -> String {
    let r = repo.trim().trim_end_matches('/').trim_end_matches(".git");
    r.rsplit(['/', ':']).next().unwrap_or("project").to_string()
}

pub struct Added {
    pub project: Project,
    /// What was done on the way, in plain sentences.
    pub notes: Vec<String>,
    pub existed: bool,
}

/// Adds a project: an existing checkout as it is, a repository to clone into a folder that isn't there yet, or with
/// `create` a project from zero (a new repository, connected to `repo` when given, with a first `hersir.md`).
pub fn add(app: &App, folder: &str, repo: Option<&str>, create: bool) -> Result<Added> {
    let repo = repo.map(str::trim).filter(|r| !r.is_empty());
    let folder = match (folder.trim(), repo) {
        ("", None) => bail!("Give a folder, a repository, or both."),
        ("", Some(r)) => {
            let base = switches::computer(&app.paths).projects_in.into_iter().next()
                .ok_or_else(|| anyhow!("Give a folder for {r} too: no `projects-in` folder is set to put it in."))?;
            base.join(repo_name(r))
        }
        (f, _) => {
            let f = expand(f);
            if f.is_absolute() { f } else { dirs::home_dir().unwrap_or_default().join(f) }
        }
    };
    let folder = folder.canonicalize().unwrap_or(folder);
    if let Some(p) = by_folder(&app.db, &folder) {
        return Ok(Added { project: p, notes: vec!["It was already added.".into()], existed: true });
    }
    let mut notes = Vec::new();
    let exists = folder.is_dir();
    let empty = exists && std::fs::read_dir(&folder).map(|mut d| d.next().is_none()).unwrap_or(false);
    if folder.exists() && !exists {
        bail!("{} is a file, not a folder.", folder.display());
    }
    if exists && git::is_checkout(&folder) {
        match (repo, git::origin_url(&folder)) {
            (Some(r), None) => {
                git::set_origin(&folder, r)?;
                notes.push(format!("Connected it to {r}."));
            }
            (Some(r), Some(o)) if !same_repo(&o, r) => bail!("{} is already connected to {o}, not to {r}.", folder.display()),
            _ => {}
        }
    } else if !exists || empty {
        match (repo, create) {
            (Some(r), _) => match git::clone(r, &folder) {
                Ok(()) => notes.push(format!("Cloned {r}.")),
                Err(e) if create => {
                    git::init(&folder)?;
                    git::set_origin(&folder, r)?;
                    notes.push(format!("{r} couldn't be cloned ({e}), so this is a new repository connected to it."));
                }
                Err(e) => bail!("{r} couldn't be cloned into {}: {e}", folder.display()),
            },
            (None, true) => {
                git::init(&folder)?;
                notes.push("Started a new Git repository.".into());
            }
            (None, false) => bail!("{} isn't there. Give a repository to clone into it, or start the project from zero.", folder.display()),
        }
    } else if create {
        if git::run(&folder, &["rev-parse", "--show-toplevel"]).is_ok() {
            bail!("{} is inside another Git repository.", folder.display());
        }
        git::init(&folder)?;
        notes.push("Made the folder a Git repository.".into());
        if let Some(r) = repo {
            git::set_origin(&folder, r)?;
            notes.push(format!("Connected it to {r}."));
        }
    } else {
        bail!("{} isn't a Git repository. Start the project from zero to make it one.", folder.display());
    }

    if create && !folder.join(switches::FILE).exists() {
        let defaults = switches::computer(&app.paths).defaults;
        std::fs::write(folder.join(switches::FILE), defaults.as_file())?;
        match git::commit_file(&folder, switches::FILE, "Add hersir.md") {
            Ok(()) => notes.push("Added hersir.md with the default switches and committed it.".into()),
            Err(e) => notes.push(format!("Added hersir.md with the default switches. It isn't committed yet: {e}")),
        }
    }

    let base: String = folder.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "project".into())
        .chars().map(|c| if c.is_whitespace() || c == '@' { '-' } else { c }).collect();
    let mut name = base.clone();
    let mut n = 2;
    while find(&app.db, &name).is_some() {
        name = format!("{base}-{n}");
        n += 1;
    }
    let (provider, model, effort) = app.chief_pick();
    let id = app.db.exec(
        "INSERT INTO projects(name, folder, repo_url, provider, model, effort, created_at, default_branch) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![name, folder.display().to_string(), git::origin_url(&folder), provider, model, effort, now_ms(), git::default_branch(&folder)],
    );
    let project = get(&app.db, id).ok_or_else(|| anyhow!("The project couldn't be saved."))?;
    app.state_changed();
    Ok(Added { project, notes, existed: false })
}

/// The project's default branch: decided when the project was added and kept. It is looked for again only when
/// that branch is gone (renamed), and then never taken from what happens to be checked out.
pub fn default_branch(db: &Db, p: &Project) -> String {
    let kept: Option<String> = db.one("SELECT default_branch FROM projects WHERE id = ?1", [p.id], |r| r.get::<_, Option<String>>(0)).flatten();
    let found = match &kept {
        Some(b) => {
            let there = ["refs/remotes/origin/", "refs/heads/"].iter().any(|at| git::rev(&p.folder, &format!("{at}{b}")).is_some());
            if there || git::head(&p.folder).is_none() {
                return b.clone();
            }
            match git::known_default_branch(&p.folder, false) {
                Some(now) => now,
                None => return b.clone(),
            }
        }
        // A project from before this was kept.
        None => git::default_branch(&p.folder).unwrap_or_else(|| "main".into()),
    };
    db.exec("UPDATE projects SET default_branch = ?1 WHERE id = ?2", params![found, p.id]);
    found
}

/// Adds every checkout with a `hersir.md` that sits directly in a `projects-in` folder and isn't a project yet.
pub fn scan(app: &App) -> Vec<Project> {
    let mut added = Vec::new();
    for base in switches::computer(&app.paths).projects_in {
        let Ok(entries) = std::fs::read_dir(&base) else { continue };
        for e in entries.flatten() {
            let folder = e.path();
            if !folder.join(switches::FILE).is_file() || !folder.join(".git").exists() {
                continue;
            }
            let folder = folder.canonicalize().unwrap_or(folder);
            if by_folder(&app.db, &folder).is_some() || !git::is_checkout(&folder) {
                continue;
            }
            if let Ok(a) = add(app, &folder.display().to_string(), None, false) {
                added.push(a.project);
            }
        }
    }
    added
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::Paths;

    fn app(dir: &Path) -> crate::app::AppRef {
        App::open(Paths::in_dir(&dir.join("home"))).unwrap()
    }

    #[test]
    fn the_same_repository_in_two_spellings() {
        assert!(same_repo("git@github.com:acme/shop.git", "https://github.com/Acme/shop"));
        assert!(same_repo("ssh://git@github.com/acme/shop", "git@github.com:acme/shop.git/"));
        assert!(!same_repo("git@github.com:acme/shop.git", "git@github.com:acme/shop-api.git"));
        assert_eq!(repo_name("git@github.com:acme/shop-web.git"), "shop-web");
    }

    #[test]
    fn adds_an_existing_checkout_once() {
        let dir = tempfile::tempdir().unwrap();
        let app = app(dir.path());
        let folder = git::testing::repo(dir.path(), "shop web", true);
        let a = add(&app, &folder.display().to_string(), None, false).unwrap();
        assert_eq!(a.project.name, "shop-web");
        assert!(a.project.repo_url.is_some() && !a.existed);
        assert!(!folder.join("hersir.md").exists(), "an existing project's files are left alone");
        assert!(add(&app, &folder.display().to_string(), None, false).unwrap().existed);
        assert_eq!(find(&app.db, "@SHOP-WEB").unwrap().id, a.project.id);
        assert!(need(&app.db, "nope").unwrap_err().to_string().contains("shop-web"));
    }

    #[test]
    fn clones_and_starts_from_zero() {
        let dir = tempfile::tempdir().unwrap();
        let app = app(dir.path());
        let origin = git::testing::repo(dir.path(), "origin", true);
        let bare = dir.path().join("origin.git").display().to_string();
        drop(origin);
        let a = add(&app, &dir.path().join("copy").display().to_string(), Some(&bare), false).unwrap();
        assert!(a.project.folder.join("README.md").exists());
        // from zero: a new repository with a first hersir.md
        let z = add(&app, &dir.path().join("fresh").display().to_string(), None, true).unwrap();
        assert!(z.project.folder.join("hersir.md").exists() && git::is_checkout(&z.project.folder));
        // refusals say what to do
        let e = add(&app, &dir.path().join("missing").display().to_string(), None, false).err().unwrap().to_string();
        assert!(e.contains("start the project from zero"), "{e}");
        std::fs::create_dir_all(dir.path().join("plain")).unwrap();
        std::fs::write(dir.path().join("plain/a.txt"), "x").unwrap();
        assert!(add(&app, &dir.path().join("plain").display().to_string(), None, false).is_err());
        let wrong = add(&app, &dir.path().join("copy2").display().to_string(), Some("/nowhere/x.git"), false).err().unwrap().to_string();
        assert!(wrong.contains("couldn't be cloned"), "{wrong}");
    }

    #[test]
    fn picks_up_folders_with_a_hersir_md() {
        let dir = tempfile::tempdir().unwrap();
        let app = app(dir.path());
        let herd = dir.path().join("herd");
        std::fs::create_dir_all(&herd).unwrap();
        let with = git::testing::repo(&herd, "with", false);
        git::testing::repo(&herd, "without", false);
        std::fs::write(with.join("hersir.md"), "- testing: off\n").unwrap();
        switches::set_computer_line(&app.paths, "projects-in", &herd.display().to_string()).unwrap();
        let found = scan(&app);
        assert_eq!(found.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), vec!["with"]);
        assert!(scan(&app).is_empty());
        assert!(!app.switches(&found[0], 0).0.testing);
    }
}
