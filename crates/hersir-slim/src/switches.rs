//! `hersir.md`: a project's switches, and the same format for this computer. Only `- key: value` lines are read,
//! from a fixed list of keys; everything else in the file is ignored.
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::git;
use crate::paths::{expand, Paths};

pub const FILE: &str = "hersir.md";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Switches {
    pub testing: bool,
    pub pentest: bool,
    pub sub_agents: bool,
    pub pull_requests: bool,
    pub merge: bool,
    pub issues: bool,
}

impl Default for Switches {
    fn default() -> Self {
        Switches { testing: true, pentest: false, sub_agents: true, pull_requests: true, merge: false, issues: false }
    }
}

/// The switch keys, as they are written in the file.
pub const KEYS: [&str; 6] = ["testing", "pentest", "sub-agents", "pull-requests", "merge", "issues"];

impl Switches {
    fn slot(&mut self, key: &str) -> Option<&mut bool> {
        Some(match key {
            "testing" => &mut self.testing,
            "pentest" => &mut self.pentest,
            "sub-agents" => &mut self.sub_agents,
            "pull-requests" => &mut self.pull_requests,
            "merge" => &mut self.merge,
            "issues" => &mut self.issues,
            _ => return None,
        })
    }

    /// The file a new project starts with.
    pub fn as_file(&self) -> String {
        let on = |b: bool| if b { "on" } else { "off" };
        format!(
            "# Hersir\n\nHow the Chief and this project's coordinator work here. Only the lines below are read.\n\n\
             - testing: {}\n- pentest: {}\n- sub-agents: {}\n- pull-requests: {}\n- merge: {}\n- issues: {}\n",
            on(self.testing), on(self.pentest), on(self.sub_agents), on(self.pull_requests), on(self.merge), on(self.issues)
        )
    }
}

/// The `- key: value` lines of a file, keys lowercased, in order. `*` works as the bullet too.
pub fn lines(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            let l = l.strip_prefix("- ").or_else(|| l.strip_prefix("* "))?;
            let (k, v) = l.split_once(':')?;
            let k = k.trim().to_ascii_lowercase().replace(['_', ' '], "-");
            let v = v.trim().trim_matches('`').trim().to_string();
            (!k.is_empty() && !v.is_empty() && !k.contains(['(', '[', '/'])).then_some((k, v))
        })
        .collect()
}

fn on_off(v: &str) -> Option<bool> {
    match v.to_ascii_lowercase().as_str() {
        "on" | "yes" | "true" => Some(true),
        "off" | "no" | "false" => Some(false),
        _ => None,
    }
}

/// A project file's switches on top of `base`, and a warning for each line that isn't understood.
pub fn parse(text: &str, base: Switches) -> (Switches, Vec<String>) {
    let mut s = base;
    let mut warnings = Vec::new();
    for (k, v) in lines(text) {
        match (s.slot(&k), on_off(&v)) {
            (Some(slot), Some(b)) => *slot = b,
            (Some(_), None) => warnings.push(format!("hersir.md: `{k}: {v}` should be on or off; the line is ignored")),
            (None, _) => warnings.push(format!("hersir.md: `{k}` is not a switch Hersir Slim knows; the line is ignored")),
        }
    }
    (s, warnings)
}

/// What the computer's own `hersir.md` says.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Computer {
    /// Minutes between the Chief's checks; `None` is off.
    pub check_every: Option<u32>,
    pub working_at_once: usize,
    pub projects_in: Vec<PathBuf>,
    /// Defaults for projects' switches.
    pub defaults: Switches,
}

impl Default for Computer {
    fn default() -> Self {
        Computer { check_every: Some(15), working_at_once: 3, projects_in: Vec::new(), defaults: Switches::default() }
    }
}

pub fn parse_computer(text: &str) -> (Computer, Vec<String>) {
    let mut c = Computer::default();
    let mut warnings = Vec::new();
    for (k, v) in lines(text) {
        match k.as_str() {
            "check-every" => match v.to_ascii_lowercase().as_str() {
                "off" => c.check_every = None,
                n => match n.parse::<u32>() {
                    Ok(n) if (5..=1440).contains(&n) => c.check_every = Some(n),
                    _ => warnings.push(format!("`check-every: {v}` should be off or 5 to 1440 minutes; the line is ignored")),
                },
            },
            "working-at-once" => match v.parse::<usize>() {
                Ok(n) if (1..=16).contains(&n) => c.working_at_once = n,
                _ => warnings.push(format!("`working-at-once: {v}` should be 1 to 16; the line is ignored")),
            },
            "projects-in" => c.projects_in.push(expand(&v)),
            _ => match (c.defaults.slot(&k), on_off(&v)) {
                (Some(slot), Some(b)) => *slot = b,
                _ => warnings.push(format!("`{k}: {v}` is not understood; the line is ignored")),
            },
        }
    }
    (c, warnings)
}

pub fn computer(paths: &Paths) -> Computer {
    std::fs::read_to_string(paths.computer_file()).map(|t| parse_computer(&t).0).unwrap_or_default()
}

/// Sets one line of the computer's file, keeping the rest. `projects-in` adds a line; every other key replaces its
/// line. Refuses a value the file would ignore.
pub fn set_computer_line(paths: &Paths, key: &str, value: &str) -> anyhow::Result<Computer> {
    let key = key.trim().to_ascii_lowercase().replace(['_', ' '], "-");
    let value = value.trim();
    let (_, warnings) = parse_computer(&format!("- {key}: {value}"));
    if let Some(w) = warnings.first() {
        anyhow::bail!("{w}");
    }
    let file = paths.computer_file();
    let old = std::fs::read_to_string(&file).unwrap_or_else(|_| "# Hersir Slim on this computer\n\n".to_string());
    let mut out: Vec<String> = Vec::new();
    let mut replaced = false;
    for l in old.lines() {
        let is_key = lines(l).first().is_some_and(|(k, _)| *k == key);
        if is_key && key != "projects-in" {
            if !replaced {
                out.push(format!("- {key}: {value}"));
                replaced = true;
            }
        } else if is_key && lines(l).first().is_some_and(|(_, v)| expand(v) == expand(value)) {
            replaced = true;
            out.push(l.to_string());
        } else {
            out.push(l.to_string());
        }
    }
    if !replaced {
        out.push(format!("- {key}: {value}"));
    }
    std::fs::create_dir_all(&paths.config)?;
    std::fs::write(&file, out.join("\n") + "\n")?;
    Ok(computer(paths))
}

/// A project's switches from the most merged copy of its `hersir.md` that exists: the remote's default branch as
/// last fetched, else the local default branch, else the file in the folder while that can't be a work branch's
/// own. Also says where they came from.
pub fn for_project(folder: &Path, default_branch: &str, defaults: Switches) -> (Switches, Vec<String>, &'static str) {
    let b = default_branch;
    let committed = git::show(folder, &format!("origin/{b}"), FILE).map(|t| (t, "the remote's default branch"))
        .or_else(|| git::show(folder, b, FILE).map(|t| (t, "the local default branch")));
    // The file in the folder counts only where it can't be a work branch's own: before the first commit, or with
    // the default branch checked out. On a work branch a project without a merged hersir.md runs on the defaults.
    let text = committed.or_else(|| {
        let on_default = git::head(folder).is_none() || git::current_branch(folder).as_deref() == Some(b);
        on_default.then(|| std::fs::read_to_string(folder.join(FILE)).ok()).flatten().map(|t| (t, "the working file"))
    });
    match text {
        Some((t, from)) => {
            let (s, w) = parse(&t, defaults);
            (s, w, from)
        }
        None => (defaults, Vec::new(), "the defaults"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_key_and_ignores_the_rest() {
        let text = "# Hersir\n\nNotes for people.\n\n- testing: off\n- pentest: on\n- sub-agents: off\n- Pull Requests: off\n- merge: on\n* issues: yes\n\nMore notes: with a colon.\n";
        let (s, w) = parse(text, Switches::default());
        assert_eq!(s, Switches { testing: false, pentest: true, sub_agents: false, pull_requests: false, merge: true, issues: true });
        assert!(w.is_empty(), "{w:?}");
    }

    #[test]
    fn defaults_and_warnings() {
        let (s, w) = parse("", Switches::default());
        assert_eq!(s, Switches { testing: true, pentest: false, sub_agents: true, pull_requests: true, merge: false, issues: false });
        assert!(w.is_empty());
        let (s, w) = parse("- testing: maybe\n- deploy: on\n", Switches::default());
        assert!(s.testing);
        assert_eq!(w.len(), 2);
        assert!(w[0].contains("on or off") && w[1].contains("not a switch"), "{w:?}");
    }

    #[test]
    fn the_first_file_reads_back_as_itself() {
        let s = Switches { pentest: true, merge: true, ..Switches::default() };
        assert_eq!(parse(&s.as_file(), Switches::default()), (s, vec![]));
    }

    #[test]
    fn the_computers_file() {
        let (c, w) = parse_computer("- check-every: 30\n- working-at-once: 2\n- projects-in: /srv/code\n- projects-in: /srv/more\n- pentest: on\n");
        assert_eq!(c.check_every, Some(30));
        assert_eq!(c.working_at_once, 2);
        assert_eq!(c.projects_in, vec![PathBuf::from("/srv/code"), PathBuf::from("/srv/more")]);
        assert!(c.defaults.pentest);
        assert!(w.is_empty());
        let (c, w) = parse_computer("- check-every: off\n- working-at-once: 99\n- check-every: 2\n");
        assert_eq!(c.check_every, None);
        assert_eq!(c.working_at_once, 3);
        assert_eq!(w.len(), 2);
    }

    #[test]
    fn setting_a_line_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::in_dir(dir.path());
        paths.ensure().unwrap();
        std::fs::write(paths.computer_file(), "# Mine\n\nA note.\n- check-every: 15\n").unwrap();
        let c = set_computer_line(&paths, "check-every", "30").unwrap();
        assert_eq!(c.check_every, Some(30));
        set_computer_line(&paths, "projects-in", "/srv/code").unwrap();
        let c = set_computer_line(&paths, "projects-in", "/srv/code").unwrap();
        assert_eq!(c.projects_in, vec![PathBuf::from("/srv/code")]);
        let text = std::fs::read_to_string(paths.computer_file()).unwrap();
        assert!(text.starts_with("# Mine\n\nA note.\n- check-every: 30\n"), "{text}");
        assert!(set_computer_line(&paths, "check-every", "1").is_err());
        assert!(set_computer_line(&paths, "colour", "blue").is_err());
    }

    #[test]
    fn a_project_reads_the_most_merged_copy() {
        let dir = tempfile::tempdir().unwrap();
        let folder = git::testing::repo(dir.path(), "p", true);
        let d = Switches::default();
        assert_eq!(for_project(&folder, "main", d).2, "the defaults");
        // only in the working files, with the default branch checked out: read from there
        std::fs::write(folder.join(FILE), "- testing: off\n").unwrap();
        let (s, _, from) = for_project(&folder, "main", d);
        assert_eq!((s.testing, from), (false, "the working file"));
        // a work branch can't switch its own checks off when the default branch has no hersir.md: not with the
        // file in the folder, and not with a commit of its own
        git::run(&folder, &["checkout", "--quiet", "-b", "hersir/sly"]).unwrap();
        let (s, _, from) = for_project(&folder, "main", d);
        assert_eq!((s.testing, from), (true, "the defaults"));
        git::commit_file(&folder, FILE, "switch my own testing off").unwrap();
        let (s, _, from) = for_project(&folder, "main", d);
        assert_eq!((s.testing, s.merge, from), (true, false, "the defaults"));
        git::run(&folder, &["checkout", "--quiet", "main"]).unwrap();
        // committed on the default branch, not pushed: the local default branch
        std::fs::write(folder.join(FILE), "- testing: off\n").unwrap();
        git::commit_file(&folder, FILE, "add hersir.md").unwrap();
        assert_eq!(for_project(&folder, "main", d).2, "the local default branch");
        // pushed: the remote's default branch, and a work branch can't change it
        git::run(&folder, &["push", "--quiet", "origin", "main"]).unwrap();
        git::run(&folder, &["checkout", "--quiet", "-b", "hersir/work"]).unwrap();
        std::fs::write(folder.join(FILE), "- testing: on\n- pentest: on\n").unwrap();
        git::commit_file(&folder, FILE, "switch my own testing").unwrap();
        let (s, _, from) = for_project(&folder, "main", d);
        assert_eq!((s.testing, s.pentest, from), (false, false, "the remote's default branch"));
    }

    #[test]
    fn the_default_branch_is_never_the_work_branch() {
        // A repository whose default branch is neither main nor master, with a remote that was added by hand (so no
        // origin/HEAD here): the remote itself is asked.
        let dir = tempfile::tempdir().unwrap();
        let folder = git::testing::repo(dir.path(), "p", false);
        git::run(&folder, &["branch", "-m", "main", "trunk"]).unwrap();
        let bare = dir.path().join("p.git");
        git::run(dir.path(), &["init", "--quiet", "--bare", "-b", "trunk", &bare.to_string_lossy()]).unwrap();
        git::set_origin(&folder, &bare.to_string_lossy()).unwrap();
        git::run(&folder, &["push", "--quiet", "origin", "trunk"]).unwrap();
        git::run(&folder, &["checkout", "--quiet", "-b", "hersir/job"]).unwrap();
        assert_eq!(git::known_default_branch(&folder, false), None);
        assert_eq!(git::default_branch(&folder).as_deref(), Some("trunk"));
        // Without a remote there is nobody to ask: the branch the folder is on when the project is added.
        let alone = git::testing::repo(dir.path(), "q", false);
        git::run(&alone, &["branch", "-m", "main", "trunk"]).unwrap();
        assert_eq!(git::default_branch(&alone).as_deref(), Some("trunk"));
    }
}
