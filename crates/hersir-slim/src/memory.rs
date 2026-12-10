//! The Chief's memory: plain Markdown notes in one folder. Only the Chief has it.
use anyhow::{bail, Result};

use crate::paths::Paths;

fn file_name(name: &str) -> Result<String> {
    let base = name.trim().trim_end_matches(".md");
    let clean: String = base.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    let clean = clean.trim_matches('-').to_string();
    if clean.is_empty() {
        bail!("Give the note a name, like `user-preferences`.");
    }
    Ok(format!("{clean}.md"))
}

/// Each note's name and first line.
pub fn list(paths: &Paths) -> Vec<(String, String)> {
    let mut notes: Vec<(String, String)> = std::fs::read_dir(paths.memory()).into_iter().flatten().flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().strip_suffix(".md")?.to_string();
            let text = std::fs::read_to_string(e.path()).ok()?;
            let first = text.lines().map(|l| l.trim().trim_start_matches('#').trim()).find(|l| !l.is_empty()).unwrap_or("").chars().take(120).collect();
            Some((name, first))
        })
        .collect();
    notes.sort();
    notes
}

pub fn read(paths: &Paths, name: &str) -> Result<String> {
    let file = file_name(name)?;
    std::fs::read_to_string(paths.memory().join(&file)).map_err(|_| anyhow::anyhow!("There is no note called {}.", file.trim_end_matches(".md")))
}

/// What in a text looks like a key or password, if anything. Memory is plain files; secrets don't belong in it.
pub fn secret_in(text: &str) -> Option<&'static str> {
    if text.contains("PRIVATE KEY-----") {
        return Some("a private key");
    }
    let long_run = |rest: &str, min: usize| rest.chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).count() >= min;
    for (prefix, min, what) in [("sk-", 20, "an API key"), ("ghp_", 30, "a GitHub token"), ("github_pat_", 30, "a GitHub token"), ("gho_", 30, "a GitHub token"),
        ("xoxb-", 20, "a Slack token"), ("xoxp-", 20, "a Slack token"), ("AKIA", 16, "an AWS key"), ("glpat-", 18, "a GitLab token"),
        ("sk_live_", 20, "a payment key"), ("rk_live_", 20, "a payment key")] {
        if text.match_indices(prefix).any(|(i, _)| long_run(&text[i + prefix.len()..], min)) {
            return Some(what);
        }
    }
    let lower = text.to_lowercase();
    for word in ["password", "passwd", "wachtwoord", "secret", "api_key", "apikey", "token"] {
        for (i, _) in lower.match_indices(word) {
            let rest = lower[i + word.len()..].trim_start_matches([' ', '"', '\'', '`']);
            if let Some(value) = rest.strip_prefix([':', '=']) {
                let value = value.trim_start_matches([' ', '"', '\'', '`']);
                let len = value.chars().take_while(|c| !c.is_whitespace() && !matches!(c, '"' | '\'' | '`')).count();
                let wordy = value.split_whitespace().next().is_some_and(|w| w.chars().all(|c| c.is_alphabetic()));
                if len >= 8 && !wordy {
                    return Some("a password or token");
                }
            }
        }
    }
    None
}

/// Writes a note in full. Empty content removes it.
pub fn write(paths: &Paths, name: &str, content: &str) -> Result<String> {
    if let Some(what) = secret_in(content) {
        bail!("That note holds what looks like {what}. Memory is plain text on disk: leave the secret out and say where it lives instead.");
    }
    let file = file_name(name)?;
    let path = paths.memory().join(&file);
    let short = file.trim_end_matches(".md");
    if content.trim().is_empty() {
        let _ = std::fs::remove_file(path);
        return Ok(format!("Removed the note {short}."));
    }
    std::fs::create_dir_all(paths.memory())?;
    std::fs::write(path, content.trim_end().to_string() + "\n")?;
    Ok(format!("Saved the note {short}."))
}

/// The lines that contain `query`, any case, with the note they are in.
pub fn search(paths: &Paths, query: &str) -> Vec<(String, String)> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    for (name, _) in list(paths) {
        let Ok(text) = read(paths, &name) else { continue };
        if name.contains(&q) && !text.to_lowercase().contains(&q) {
            hits.push((name.clone(), "(the name matches)".to_string()));
        }
        for line in text.lines().filter(|l| l.to_lowercase().contains(&q)).take(8) {
            hits.push((name.clone(), line.trim().to_string()));
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_written_listed_found_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::in_dir(dir.path());
        paths.ensure().unwrap();
        write(&paths, "User Preferences.md", "# How they work\n\nPull requests stay small.\n").unwrap();
        write(&paths, "../../escape", "Stays inside.").unwrap();
        assert_eq!(list(&paths), vec![("escape".to_string(), "Stays inside.".to_string()), ("user-preferences".to_string(), "How they work".to_string())]);
        assert!(read(&paths, "user-preferences").unwrap().contains("small"));
        assert_eq!(search(&paths, "PULL"), vec![("user-preferences".to_string(), "Pull requests stay small.".to_string())]);
        assert!(read(&paths, "nope").is_err() && write(&paths, "  ", "x").is_err());
        write(&paths, "escape", "").unwrap();
        assert_eq!(list(&paths).len(), 1);
        assert!(dir.path().join("memory/user-preferences.md").exists());
    }

    #[test]
    fn a_secret_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::in_dir(dir.path());
        paths.ensure().unwrap();
        // Built here so that no key-shaped text sits in this file.
        let api_key = format!("The key is sk-{}", "a1B2".repeat(8));
        let token = format!("ghp_{}", "abc123".repeat(6));
        for secret in [api_key.as_str(), "-----BEGIN OPENSSH PRIVATE KEY-----", "password: hunter2!x9", "API_KEY=\"9f8a7b6c5d4e\"", token.as_str()] {
            let e = write(&paths, "deploy", secret).unwrap_err().to_string();
            assert!(e.contains("leave the secret out"), "{secret}: {e}");
        }
        assert!(list(&paths).is_empty());
        for fine in ["The deploy token lives in 1Password under 'shop-web'.", "Password: ask Sam.", "They want risk-based tests.", "Tokens: keep usage under 2M a day."] {
            write(&paths, "deploy", fine).unwrap_or_else(|e| panic!("{fine}: {e}"));
        }
    }
}
