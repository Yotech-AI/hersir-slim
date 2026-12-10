//! The few Git questions Hersir Slim asks itself. It fetches and reads; pushing and pull requests are the
//! coordinator's, with its CLI's own tools.
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};

fn git(folder: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(folder).args(args).env("GIT_TERMINAL_PROMPT", "0").stdin(Stdio::null());
    cmd
}

fn said(status: std::process::ExitStatus, out: &[u8], err: &[u8], args: &[&str]) -> Result<String> {
    if !status.success() {
        let err = String::from_utf8_lossy(err).trim().to_string();
        bail!("{}", if err.is_empty() { format!("git {} failed", args.join(" ")) } else { err });
    }
    Ok(String::from_utf8_lossy(out).trim_end().to_string())
}

/// `git -C <folder> <args>`: its output, or its error text. For questions the folder itself answers.
pub fn run(folder: &Path, args: &[&str]) -> Result<String> {
    let out = git(folder, args).output().map_err(|e| anyhow!("git could not be started: {e}"))?;
    said(out.status, &out.stdout, &out.stderr, args)
}

/// A Git call that talks to the remote. It never asks for a password and gives up after `limit`, so a remote that
/// stalls or a helper that waits for someone can't hold a job. The user's own ssh command stays theirs.
pub fn network(folder: &Path, args: &[&str], limit: Duration) -> Result<String> {
    let mut cmd = git(folder, args);
    let own_ssh = std::env::var_os("GIT_SSH_COMMAND").is_some() || std::env::var_os("GIT_SSH").is_some()
        || run(folder, &["config", "--get", "core.sshCommand"]).is_ok_and(|s| !s.is_empty());
    if !own_ssh {
        cmd.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0); // so that what Git starts (ssh, a helper) ends with it
    }
    let mut child = cmd.spawn().map_err(|e| anyhow!("git could not be started: {e}"))?;
    let read = |mut from: Box<dyn std::io::Read + Send>| std::thread::spawn(move || {
        let mut all = Vec::new();
        let _ = from.read_to_end(&mut all);
        all
    });
    let out = read(Box::new(child.stdout.take().expect("piped")));
    let err = read(Box::new(child.stderr.take().expect("piped")));
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return said(status, &out.join().unwrap_or_default(), &err.join().unwrap_or_default(), args),
            Ok(None) if started.elapsed() < limit => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                end_group(child.id());
                let _ = child.kill();
                let _ = child.wait();
                bail!("git {} got no answer from the remote within {} seconds", args.first().copied().unwrap_or(""), limit.as_secs());
            }
        }
    }
}

/// Ends a process started with a group of its own, and everything it started.
pub fn end_group(pid: u32) {
    #[cfg(unix)]
    if pid > 1 {
        // SAFETY: a plain signal to a process group this program made itself.
        unsafe { libc::kill(-(pid as i32), libc::SIGKILL) };
    }
    #[cfg(not(unix))]
    let _ = pid;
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

/// The default branch as far as it can be known for sure: what the copy of the remote here says, else (with
/// `ask_remote`) what the remote itself answers, else `main` or `master` when one exists.
pub fn known_default_branch(folder: &Path, ask_remote: bool) -> Option<String> {
    if let Ok(r) = run(folder, &["symbolic-ref", "--short", "-q", "refs/remotes/origin/HEAD"]) {
        if let Some(b) = r.strip_prefix("origin/") {
            return Some(b.to_string());
        }
    }
    if ask_remote && origin_url(folder).is_some() {
        // "ref: refs/heads/main\tHEAD" is the remote's own answer; a remote added by hand has no copy of it here.
        if let Ok(said) = network(folder, &["ls-remote", "--symref", "origin", "HEAD"], Duration::from_secs(15)) {
            let named = said.lines().find_map(|l| l.strip_prefix("ref: refs/heads/")).and_then(|l| l.split_whitespace().next());
            if let Some(b) = named {
                return Some(b.to_string());
            }
        }
    }
    ["main", "master"].into_iter()
        .find(|b| rev(folder, &format!("refs/remotes/origin/{b}")).is_some() || rev(folder, &format!("refs/heads/{b}")).is_some())
        .map(str::to_string)
}

/// The default branch's name for a project that is being added: what is known for sure, else the branch the folder
/// is on at that moment. It is asked once and kept (see `projects::default_branch`): during a job the folder is on
/// a work branch, and that must never be taken for the default.
pub fn default_branch(folder: &Path) -> Option<String> {
    known_default_branch(folder, true).or_else(|| current_branch(folder))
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

/// Files Git doesn't know and isn't told to ignore, at most `max`: new work that was never added to a commit.
pub fn untracked(folder: &Path, max: usize) -> Vec<String> {
    run(folder, &["ls-files", "--others", "--exclude-standard"]).unwrap_or_default().lines().take(max).map(str::to_string).collect()
}

/// `git status --porcelain`, at most `max` lines.
pub fn changes(folder: &Path, max: usize) -> Vec<String> {
    run(folder, &["status", "--porcelain"]).unwrap_or_default().lines().take(max).map(str::to_string).collect()
}

pub fn fetch(folder: &Path) -> Result<()> {
    if origin_url(folder).is_none() {
        return Ok(());
    }
    network(folder, &["fetch", "--prune", "--quiet", "origin"], Duration::from_secs(90)).map(|_| ())
}

pub fn clone(url: &str, folder: &Path) -> Result<()> {
    let parent = folder.parent().ok_or_else(|| anyhow!("{} has no parent folder", folder.display()))?;
    std::fs::create_dir_all(parent)?;
    let name = folder.file_name().ok_or_else(|| anyhow!("{} has no name", folder.display()))?.to_string_lossy().to_string();
    if url.starts_with('-') {
        bail!("{url} is not a repository address.");
    }
    network(parent, &["clone", "--quiet", "--", url, &name], Duration::from_secs(20 * 60)).map(|_| ())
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
