//! Where Hersir Slim keeps its things. Everything is under its own folders: it never touches Hersir's.
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Paths {
    /// The database, the token, uploads, memory, the Chief's folder.
    pub data: PathBuf,
    /// The computer's `hersir.md`.
    pub config: PathBuf,
}

impl Paths {
    /// `$HERSIR_SLIM_HOME` holds both when set (tests, a second copy). Else the user's data and config folders.
    pub fn from_env() -> Paths {
        if let Some(home) = std::env::var_os("HERSIR_SLIM_HOME").filter(|h| !h.is_empty()) {
            return Paths::in_dir(Path::new(&home));
        }
        let data = dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("hersir-slim");
        let config = dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("hersir-slim");
        Paths { data, config }
    }

    pub fn in_dir(home: &Path) -> Paths {
        Paths { data: home.to_path_buf(), config: home.join("config") }
    }

    /// The value for `HERSIR_SLIM_HOME` that leads another process to these same folders, when there is one.
    pub fn home_override(&self) -> Option<PathBuf> {
        (self.config == self.data.join("config")).then(|| self.data.clone())
    }

    pub fn ensure(&self) -> std::io::Result<()> {
        for d in [&self.data, &self.config, &self.uploads(), &self.memory(), &self.chief_dir(), &self.logs()] {
            std::fs::create_dir_all(d)?;
        }
        // The chat, the uploads and the token are the user's alone.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&self.data, std::fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    }

    pub fn db(&self) -> PathBuf { self.data.join("hersir-slim.db") }
    pub fn token_file(&self) -> PathBuf { self.data.join("token") }
    pub fn port_file(&self) -> PathBuf { self.data.join("port") }
    pub fn uploads(&self) -> PathBuf { self.data.join("uploads") }
    pub fn memory(&self) -> PathBuf { self.data.join("memory") }
    /// The folder the Chief's own session runs in. It holds no code.
    pub fn chief_dir(&self) -> PathBuf { self.data.join("chief") }
    pub fn logs(&self) -> PathBuf { self.data.join("logs") }
    pub fn mcp_config(&self) -> PathBuf { self.data.join("chief-mcp.json") }
    pub fn computer_file(&self) -> PathBuf { self.config.join("hersir.md") }
}

/// `~/x` and `~` as the home folder; anything else as it is.
pub fn expand(p: &str) -> PathBuf {
    let p = p.trim();
    if p == "~" {
        return dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    }
    if let Some(rest) = p.strip_prefix("~/") {
        return dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join(rest);
    }
    PathBuf::from(p)
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}
