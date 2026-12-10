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

/// Writes a note in full. Empty content removes it.
pub fn write(paths: &Paths, name: &str, content: &str) -> Result<String> {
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
}
