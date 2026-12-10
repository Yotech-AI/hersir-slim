//! The one chat: its messages and the files attached to them.
use std::path::PathBuf;

use anyhow::{bail, Result};
use rusqlite::{params, Row};
use serde_json::{json, Value};

use crate::app::App;
use crate::db::Db;
use crate::paths::now_ms;

#[derive(Clone, Debug)]
pub struct Message {
    pub id: i64,
    pub at: i64,
    /// user | chief | note
    pub speaker: String,
    pub text: String,
    /// Upload ids.
    pub attachments: Vec<String>,
    pub streaming: bool,
}

#[derive(Clone, Debug)]
pub struct Upload {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub kind: String,
}

const COLS: &str = "id, at, speaker, text, attachments, streaming";

fn row(r: &Row) -> rusqlite::Result<Message> {
    Ok(Message {
        id: r.get(0)?,
        at: r.get(1)?,
        speaker: r.get(2)?,
        text: r.get(3)?,
        attachments: serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or_default(),
        streaming: r.get(5)?,
    })
}

pub fn upload(db: &Db, id: &str) -> Option<Upload> {
    db.one("SELECT id, name, path, kind FROM uploads WHERE id = ?1", [id], |r| {
        Ok(Upload { id: r.get(0)?, name: r.get(1)?, path: PathBuf::from(r.get::<_, String>(2)?), kind: r.get(3)? })
    })
}

fn upload_json(u: &Upload) -> Value {
    json!({ "id": u.id, "name": u.name, "kind": u.kind, "url": format!("/api/uploads/{}", u.id) })
}

pub fn to_json(db: &Db, m: &Message) -> Value {
    let attachments: Vec<Value> = m.attachments.iter().filter_map(|id| upload(db, id)).map(|u| upload_json(&u)).collect();
    json!({ "id": m.id, "at": m.at, "speaker": m.speaker, "text": m.text, "attachments": attachments, "streaming": m.streaming })
}

pub fn get(db: &Db, id: i64) -> Option<Message> {
    db.one(&format!("SELECT {COLS} FROM messages WHERE id = ?1"), [id], row)
}

/// Adds a message to the chat and tells every open page.
pub fn post(app: &App, speaker: &str, text: &str, attachments: &[String], streaming: bool) -> Message {
    let at = now_ms();
    let id = app.db.exec(
        "INSERT INTO messages(at, speaker, text, attachments, streaming) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![at, speaker, text, serde_json::to_string(attachments).unwrap_or_else(|_| "[]".into()), streaming],
    );
    let m = Message { id, at, speaker: speaker.to_string(), text: text.to_string(), attachments: attachments.to_vec(), streaming };
    app.publish(json!({ "type": "message", "message": to_json(&app.db, &m) }));
    m
}

/// Saves the text of a message that is still being written, without telling the pages (they get the deltas).
pub fn save_text(db: &Db, id: i64, text: &str) {
    db.exec("UPDATE messages SET text = ?2 WHERE id = ?1", params![id, text]);
}

/// The final form of a message that was streaming.
pub fn finish(app: &App, id: i64, text: &str) {
    app.db.exec("UPDATE messages SET text = ?2, streaming = 0 WHERE id = ?1", params![id, text]);
    if let Some(m) = get(&app.db, id) {
        app.publish(json!({ "type": "message", "message": to_json(&app.db, &m) }));
    }
}

/// Oldest first: the newest `limit` messages, or the ones before `before`; with `q`, only those that contain it.
pub fn list(db: &Db, before: Option<i64>, limit: usize, q: Option<&str>) -> (Vec<Message>, bool) {
    let limit = limit.clamp(1, 200);
    let like = q.map(|q| format!("%{}%", q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")));
    let mut found = db.all(
        &format!(
            "SELECT {COLS} FROM messages WHERE cleared = 0 AND (?1 IS NULL OR id < ?1) AND (?2 IS NULL OR text LIKE ?2 ESCAPE '\\')
             ORDER BY id DESC LIMIT ?3"
        ),
        params![before, like, (limit + 1) as i64],
        row,
    );
    let more = found.len() > limit;
    found.truncate(limit);
    found.reverse();
    (found, more)
}

/// Empties the chat for everyone. The rows stay, marked, so nothing is lost by a slip.
pub fn clear(app: &App) {
    app.db.exec("UPDATE messages SET cleared = 1, streaming = 0 WHERE cleared = 0", []);
    app.state_changed();
}

/// Messages that were still being written when the program stopped.
pub fn close_open(db: &Db) {
    db.exec("UPDATE messages SET streaming = 0 WHERE streaming = 1", []);
}

fn kind_of(name: &str) -> &'static str {
    match mime_guess::from_path(name).first() {
        Some(m) if m.type_() == "image" => "image",
        _ => "file",
    }
}

pub fn save_upload(app: &App, name: &str, bytes: &[u8]) -> Result<Value> {
    if bytes.len() > 50 * 1024 * 1024 {
        bail!("That file is over 50 MB.");
    }
    let clean: String = name.chars().map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '-' }).collect();
    let clean = clean.trim_matches(['.', '-']).to_string();
    let clean = if clean.is_empty() { "file".to_string() } else { clean };
    // The id is also the file's key: whoever has its address can read it (a picture can't send the token).
    let id = format!("u{}", uuid::Uuid::new_v4().simple());
    let path = app.paths.uploads().join(format!("{id}-{clean}"));
    std::fs::write(&path, bytes)?;
    let u = Upload { id: id.clone(), name: name.to_string(), path: path.clone(), kind: kind_of(name).to_string() };
    app.db.exec(
        "INSERT INTO uploads(id, name, path, kind, at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, name, path.display().to_string(), u.kind, now_ms()],
    );
    Ok(upload_json(&u))
}

/// The end of the chat as text, for a session that starts fresh: at most `max_chars`, oldest first.
pub fn tail(db: &Db, max_chars: usize) -> String {
    let (messages, _) = list(db, None, 40, None);
    let mut parts: Vec<String> = Vec::new();
    let mut used = 0;
    for m in messages.iter().rev() {
        let who = match m.speaker.as_str() {
            "user" => "User",
            "chief" => "Chief",
            _ => continue,
        };
        let text: String = m.text.chars().take(2000).collect();
        used += text.len();
        if used > max_chars {
            break;
        }
        parts.push(format!("{who}: {text}"));
    }
    parts.reverse();
    parts.join("\n\n")
}
