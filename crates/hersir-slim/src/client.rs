//! How the command line and the MCP door reach the running program.
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use serde_json::Value;

use crate::paths::Paths;

pub struct Client {
    pub port: u16,
    pub token: String,
}

impl Client {
    /// The running program, when there is one.
    pub fn find(paths: &Paths) -> Option<Client> {
        // The running program holds this lock. When nobody does, none runs, whatever an old port file says: the
        // token is never sent to a stranger that happens to listen on that port.
        if let Ok(lock) = std::fs::OpenOptions::new().write(true).open(paths.data.join("lock")) {
            if lock.try_lock().is_ok() {
                let _ = lock.unlock();
                let _ = std::fs::remove_file(paths.port_file());
                return None;
            }
        }
        let port = std::fs::read_to_string(paths.port_file()).ok()?.trim().parse().ok()?;
        let token = std::fs::read_to_string(paths.token_file()).ok()?.trim().to_string();
        let c = Client { port, token };
        c.call("GET", "/api/usage?from=0&to=1", None, Duration::from_secs(3)).ok().map(|_| c)
    }

    /// The running program; started in the background when it isn't running yet.
    pub fn find_or_start(paths: &Paths) -> Result<Client> {
        if let Some(c) = Client::find(paths) {
            return Ok(c);
        }
        paths.ensure()?;
        let log = std::fs::OpenOptions::new().create(true).append(true).open(paths.logs().join("serve.log"))?;
        let mut cmd = std::process::Command::new(std::env::current_exe()?);
        cmd.arg("serve").stdin(std::process::Stdio::null()).stdout(log.try_clone()?).stderr(log);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        cmd.spawn().map_err(|e| anyhow!("Hersir Slim couldn't be started: {e}"))?;
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(100));
            if let Some(c) = Client::find(paths) {
                return Ok(c);
            }
        }
        bail!("Hersir Slim didn't start. Its log is {}.", paths.logs().join("serve.log").display())
    }

    /// The page's address with a one-time code in it, good for a minute. The page trades the code for the token,
    /// so the token itself is never in an address or on a command line.
    pub fn url(&self) -> Result<String> {
        let code = self.post("/api/door", &Value::Null)?;
        let code = code["code"].as_str().ok_or_else(|| anyhow!("Hersir Slim gave no address to open."))?;
        Ok(format!("http://127.0.0.1:{}/#c={code}", self.port))
    }

    pub fn call(&self, method: &str, path: &str, body: Option<&Value>, timeout: Duration) -> Result<Value> {
        let req = ureq::request(method, &format!("http://127.0.0.1:{}{path}", self.port))
            .set("Authorization", &format!("Bearer {}", self.token))
            .timeout(timeout);
        let res = match body {
            Some(b) => req.send_json(b),
            None => req.call(),
        };
        match res {
            Ok(r) => Ok(r.into_json().unwrap_or(Value::Null)),
            Err(ureq::Error::Status(_, r)) => {
                let v: Value = r.into_json().unwrap_or(Value::Null);
                bail!("{}", v.get("error").and_then(Value::as_str).unwrap_or("The program refused that."))
            }
            Err(e) => bail!("Hersir Slim isn't answering: {e}"),
        }
    }

    pub fn post(&self, path: &str, body: &Value) -> Result<Value> {
        self.call("POST", path, Some(body), Duration::from_secs(120))
    }

    pub fn get(&self, path: &str) -> Result<Value> {
        self.call("GET", path, None, Duration::from_secs(30))
    }
}
