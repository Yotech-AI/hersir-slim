//! The few Git questions Hersir Slim asks itself. It fetches and reads; pushing and pull requests are the
//! coordinator's, with its CLI's own tools.
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{anyhow, bail, Result};

/// `git -C <folder> <args>`: its output, or its error text. Never asks for a password.
pub fn run(folder: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git")
        .arg("-C").arg(folder)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| anyhow!("git could not be started: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        bail!("{}", if err.is_empty() { format!("git {} failed", args.join(" ")) } else { err });
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

fn ok(folder: &Path, args: &[&str]) -> bool {
    run(folder, args).is_ok()
}

/// Whether `folder` is the top of a Git checkout.
pub fn is_checkout(folder: &Path) -> bool {
    let Ok(top) = run(folder, &["rev-parse", "--show-toplevel"]) else { return false };
    let same = |a: &Path, b: &Path| a.canonicalize().ok() == b.canonicalize().ok();
    same(Path::new(&top), folder)
}

pub fn origin_url(folder: &Path) -> Option<String> {
    run(folder, &["remote", "get-url", "origin"]).ok().filter(|s| !s.is_empty())
}

pub fn current_branch(folder: &Path) -> Option<String> {
    run(folder, &["symbolic-ref", "--short", "-q", "HEAD"]).ok().filter(|s| !s.is_empty())
}

pub fn rev(folder: &Path, what: &str) -> Option<String> {
    // Names come from outside too (a coordinator's answer); one that starts with a dash would be read as an option.
    if what.is_empty() || what.starts_with('-') {
        return None;
    }
    run(folder, &["rev-parse", "--verify", "-q", &format!("{what}^{{commit}}")]).ok().filter(|s| !s.is_empty())
}

pub fn head(folder: &Path) -> Option<String> {
    rev(folder, "HEAD")
}

/// The default branch's name: what the remote says, else `main` or `master` when one exists, else the branch the
/// folder is on (a new repository without commits).
pub fn default_branch(folder: &Path) -> Option<String> {
    if let Ok(r) = run(folder, &["symbolic-ref", "--short", "-q", "refs/remotes/origin/HEAD"]) {
        if let Some(b) = r.strip_prefix("origin/") {
            return Some(b.to_string());
        }
    }
    for b in ["main", "master"] {
        if rev(folder, &format!("refs/remotes/origin/{b}")).is_some() || rev(folder, &format!("refs/heads/{b}")).is_some() {
            return Some(b.to_string());
        }
    }
    current_branch(folder)
}

/// A file's text as committed at `at` (a branch, `origin/main`, a commit).
pub fn show(folder: &Path, at: &str, file: &str) -> Option<String> {
    run(folder, &["show", &format!("{at}:{file}")]).ok()
}

pub fn is_ancestor(folder: &Path, older: &str, newer: &str) -> bool {
    ok(folder, &["merge-base", "--is-ancestor", older, newer])
}

/// Whether `commit`'s work is in `target`: it is an ancestor, or (a squash or rebase merge) merging it would change
/// nothing.
pub fn merged_into(folder: &Path, commit: &str, target: &str) -> bool {
    if is_ancestor(folder, commit, target) {
        return true;
    }
    let merged = run(folder, &["merge-tree", "--write-tree", target, commit]);
    let tree = run(folder, &["rev-parse", &format!("{target}^{{tree}}")]);
    matches!((merged, tree), (Ok(m), Ok(t)) if m.lines().next() == Some(t.as_str()))
}

/// No tracked file differs from the last commit. Files Git doesn't know (a test's output) don't count.
pub fn tracked_clean(folder: &Path) -> bool {
    ok(folder, &["diff", "--quiet", "HEAD"])
}

/// `git status --porcelain`, at most `max` lines.
pub fn changes(folder: &Path, max: usize) -> Vec<String> {
    run(folder, &["status", "--porcelain"]).unwrap_or_default().lines().take(max).map(str::to_string).collect()
}

pub fn fetch(folder: &Path) -> Result<()> {
    if origin_url(folder).is_none() {
        return Ok(());
    }
    run(folder, &["fetch", "--prune", "--quiet", "origin"]).map(|_| ())
}

pub fn clone(url: &str, folder: &Path) -> Result<()> {
    let parent = folder.parent().ok_or_else(|| anyhow!("{} has no parent folder", folder.display()))?;
    std::fs::create_dir_all(parent)?;
    let name = folder.file_name().ok_or_else(|| anyhow!("{} has no name", folder.display()))?.to_string_lossy().to_string();
    if url.starts_with('-') {
        bail!("{url} is not a repository address.");
    }
    run(parent, &["clone", "--quiet", "--", url, &name]).map(|_| ())
}

pub fn init(folder: &Path) -> Result<()> {
    std::fs::create_dir_all(folder)?;
    run(folder, &["init", "--quiet", "-b", "main"]).map(|_| ())
}

pub fn set_origin(folder: &Path, url: &str) -> Result<()> {
    if url.starts_with('-') {
        bail!("{url} is not a repository address.");
    }
    if origin_url(folder).is_some() {
        run(folder, &["remote", "set-url", "origin", url]).map(|_| ())
    } else {
        run(folder, &["remote", "add", "origin", url]).map(|_| ())
    }
}

/// Commits just `file`, as the person whose Git this is. Says so plainly when Git has no name and e-mail yet.
pub fn commit_file(folder: &Path, file: &str, message: &str) -> Result<()> {
    run(folder, &["add", "--", file])?;
    run(folder, &["commit", "--quiet", "-m", message, "--", file]).map(|_| ())
}

#[cfg(test)]
pub mod testing {
    use super::*;
    use std::path::PathBuf;

    /// A repository with one commit on `main` and, when `with_remote`, a bare remote beside it that has that commit.
    pub fn repo(dir: &Path, name: &str, with_remote: bool) -> PathBuf {
        let folder = dir.join(name);
        init(&folder).unwrap();
        for (k, v) in [("user.name", "Test"), ("user.email", "test@example.com"), ("commit.gpgsign", "false")] {
            run(&folder, &["config", k, v]).unwrap();
        }
        std::fs::write(folder.join("README.md"), "# test\n").unwrap();
        commit_file(&folder, "README.md", "first").unwrap();
        if with_remote {
            let bare = dir.join(format!("{name}.git"));
            run(dir, &["init", "--quiet", "--bare", "-b", "main", &bare.to_string_lossy()]).unwrap();
            set_origin(&folder, &bare.to_string_lossy()).unwrap();
            run(&folder, &["push", "--quiet", "-u", "origin", "main"]).unwrap();
            run(&folder, &["remote", "set-head", "origin", "main"]).unwrap();
        }
        folder
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_checkout() {
        let dir = tempfile::tempdir().unwrap();
        let folder = testing::repo(dir.path(), "a", true);
        assert!(is_checkout(&folder));
        assert!(!is_checkout(dir.path()));
        assert_eq!(default_branch(&folder).as_deref(), Some("main"));
        assert_eq!(current_branch(&folder).as_deref(), Some("main"));
        assert!(tracked_clean(&folder));
        assert_eq!(show(&folder, "origin/main", "README.md").as_deref(), Some("# test"));
        assert_eq!(show(&folder, "origin/main", "nope.md"), None);
        let first = head(&folder).unwrap();
        std::fs::write(folder.join("README.md"), "# changed\n").unwrap();
        assert!(!tracked_clean(&folder));
        assert_eq!(changes(&folder, 5), vec![" M README.md".to_string()]);
        commit_file(&folder, "README.md", "second").unwrap();
        let second = head(&folder).unwrap();
        assert!(is_ancestor(&folder, &first, &second));
        assert!(!is_ancestor(&folder, &second, &first));
        assert!(!is_ancestor(&folder, &second, "origin/main"));
        fetch(&folder).unwrap();
    }

    #[test]
    fn a_new_repository_has_its_own_branch_as_default() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("new");
        init(&folder).unwrap();
        assert!(is_checkout(&folder));
        assert_eq!(default_branch(&folder).as_deref(), Some("main"));
        assert_eq!(head(&folder), None);
    }
}
