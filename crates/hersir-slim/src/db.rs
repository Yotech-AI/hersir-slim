//! The one SQLite file: projects, jobs, runs, the chat, and a few small tables beside them.
use std::path::Path;
use std::sync::Mutex;

use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension};

pub struct Db {
    conn: Mutex<Connection>,
}

const SCHEMA: &[&str] = &[
    // 1
    r#"
    CREATE TABLE projects (
      id INTEGER PRIMARY KEY,
      name TEXT NOT NULL UNIQUE,
      folder TEXT NOT NULL UNIQUE,
      repo_url TEXT,
      provider TEXT NOT NULL DEFAULT 'claude',
      model TEXT,
      effort TEXT,
      session_id TEXT,                 -- the coordinator's CLI session, once it has one
      created_at INTEGER NOT NULL
    );
    CREATE TABLE jobs (
      id INTEGER PRIMARY KEY,
      project_id INTEGER NOT NULL REFERENCES projects(id),
      title TEXT NOT NULL,
      request TEXT NOT NULL,
      status TEXT NOT NULL,            -- see jobs.rs
      branch TEXT,
      commit_sha TEXT,                 -- what the coordinator finished
      tested_sha TEXT,                 -- what passed the checks
      checks TEXT NOT NULL DEFAULT '', -- one line per check that ran, newest last
      rounds INTEGER NOT NULL DEFAULT 0,
      nudged INTEGER NOT NULL DEFAULT 0,
      question TEXT,
      summary TEXT,
      pr_url TEXT,
      pending TEXT,                    -- a follow-up that arrived while the coordinator was busy
      created_at INTEGER NOT NULL,
      updated_at INTEGER NOT NULL
    );
    CREATE INDEX jobs_project ON jobs(project_id, id);
    CREATE TABLE runs (
      id INTEGER PRIMARY KEY,
      role TEXT NOT NULL,              -- chief | coordinator | tester | pentester
      project_id INTEGER,
      job_id INTEGER,
      provider TEXT NOT NULL,
      model TEXT,
      session_id TEXT,
      started_at INTEGER NOT NULL,
      ended_at INTEGER,
      ok INTEGER,
      input_tokens INTEGER NOT NULL DEFAULT 0,
      output_tokens INTEGER NOT NULL DEFAULT 0,
      cached_tokens INTEGER NOT NULL DEFAULT 0,
      sub_input_tokens INTEGER NOT NULL DEFAULT 0,
      sub_output_tokens INTEGER NOT NULL DEFAULT 0,
      sub_cached_tokens INTEGER NOT NULL DEFAULT 0,
      sub_agents INTEGER NOT NULL DEFAULT 0,
      cost_usd REAL,
      measured INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX runs_started ON runs(started_at);
    CREATE TABLE messages (
      id INTEGER PRIMARY KEY,
      at INTEGER NOT NULL,
      speaker TEXT NOT NULL,           -- user | chief | note
      text TEXT NOT NULL,
      attachments TEXT NOT NULL DEFAULT '[]',
      streaming INTEGER NOT NULL DEFAULT 0,
      cleared INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE uploads (
      id TEXT PRIMARY KEY,
      name TEXT NOT NULL,
      path TEXT NOT NULL,
      kind TEXT NOT NULL,
      at INTEGER NOT NULL
    );
    CREATE TABLE activity (
      id INTEGER PRIMARY KEY,
      project_id INTEGER NOT NULL,
      at INTEGER NOT NULL,
      text TEXT NOT NULL
    );
    CREATE INDEX activity_project ON activity(project_id, id);
    CREATE TABLE questions (
      id INTEGER PRIMARY KEY,
      at INTEGER NOT NULL,
      who TEXT NOT NULL,               -- 'Chief' or the project's name
      turn_key TEXT NOT NULL,          -- which running turn asked
      request_id TEXT NOT NULL,
      tool TEXT NOT NULL,
      description TEXT NOT NULL,
      can_always INTEGER NOT NULL DEFAULT 0,
      status TEXT NOT NULL DEFAULT 'open'
    );
    CREATE TABLE updates (
      id INTEGER PRIMARY KEY,
      at INTEGER NOT NULL,
      text TEXT NOT NULL               -- what get_updates hands to an MCP client
    );
    CREATE TABLE kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
    "#,
    // The default branch is decided when a project is added, never from whatever is checked out during a job.
    "ALTER TABLE projects ADD COLUMN default_branch TEXT;",
];

impl Db {
    pub fn open(path: &Path) -> Result<Db> {
        let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let have: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        for (i, sql) in SCHEMA.iter().enumerate().skip(have as usize) {
            conn.execute_batch(&format!("BEGIN; {sql} PRAGMA user_version = {}; COMMIT;", i + 1))
                .with_context(|| format!("database step {}", i + 1))?;
        }
        Ok(Db { conn: Mutex::new(conn) })
    }

    pub fn with<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        Ok(f(&conn)?)
    }

    /// Every row of a query. A query that fails gives no rows, and says so in the log.
    pub fn all<T, P: rusqlite::Params>(&self, sql: &str, p: P, f: impl FnMut(&rusqlite::Row) -> rusqlite::Result<T>) -> Vec<T> {
        self.with(|c| {
            let mut s = c.prepare(sql)?;
            let rows = s.query_map(p, f)?.collect::<rusqlite::Result<Vec<T>>>();
            rows
        })
        .unwrap_or_else(|e| {
            tracing::error!("query failed: {e}: {sql}");
            Vec::new()
        })
    }

    pub fn one<T, P: rusqlite::Params>(&self, sql: &str, p: P, f: impl FnOnce(&rusqlite::Row) -> rusqlite::Result<T>) -> Option<T> {
        self.with(|c| c.query_row(sql, p, f).optional()).unwrap_or_else(|e| {
            tracing::error!("query failed: {e}: {sql}");
            None
        })
    }

    /// Runs a statement; gives the id of the row it inserted, when it inserted one.
    pub fn exec<P: rusqlite::Params>(&self, sql: &str, p: P) -> i64 {
        self.with(|c| {
            c.execute(sql, p)?;
            Ok(c.last_insert_rowid())
        })
        .unwrap_or_else(|e| {
            tracing::error!("statement failed: {e}: {sql}");
            0
        })
    }

    pub fn kv_get(&self, key: &str) -> Option<String> {
        self.with(|c| c.query_row("SELECT value FROM kv WHERE key = ?1", [key], |r| r.get(0)).optional()).ok().flatten()
    }

    pub fn kv_set(&self, key: &str, value: &str) {
        let _ = self.with(|c| {
            c.execute("INSERT INTO kv(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2", params![key, value])
        });
    }

    pub fn kv_del(&self, key: &str) {
        let _ = self.with(|c| c.execute("DELETE FROM kv WHERE key = ?1", [key]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_folder_migrates_and_reopens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        {
            let db = Db::open(&path).unwrap();
            db.kv_set("a", "1");
            db.kv_set("a", "2");
            assert_eq!(db.kv_get("a").as_deref(), Some("2"));
        }
        let db = Db::open(&path).unwrap();
        assert_eq!(db.kv_get("a").as_deref(), Some("2"));
        let tables: i64 = db.with(|c| c.query_row("SELECT count(*) FROM sqlite_master WHERE type='table'", [], |r| r.get(0))).unwrap();
        assert!(tables >= 9, "tables: {tables}");
        db.kv_del("a");
        assert_eq!(db.kv_get("a"), None);
    }
}
