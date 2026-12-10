//! Claude Code, driven through its print mode with JSON lines both ways (checked on 2.1.341). The session runs with
//! the user's own setup: Hersir Slim passes no permission mode and never narrows the user's MCP servers or settings.
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::mpsc;

use super::{Control, ModelOption, Outcome, TurnEvent, TurnSpec, Usage};

/// Variables that mark a shell as running inside a Claude Code session. A session Hersir Slim starts must not
/// inherit them, or it would think it is a child of that one.
const SESSION_MARKS: [&str; 15] = [
    "CLAUDECODE", "CLAUDE_PID", "CLAUDE_EFFORT", "CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_BRIDGE_SESSION_ID", "CLAUDE_CODE_CHILD_NOTES_DIR", "CLAUDE_CODE_CHILD_SESSION", "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_MESSAGING_SOCKET", "CLAUDE_CODE_MESSAGING_TOKEN", "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_STARTER_READS_FOLDER_SETTINGS", "CLAUDE_CODE_SSE_PORT", "CLAUDE_CODE_SUBAGENT_MODEL_OVERRIDE",
];

pub fn program(over: Option<&Path>) -> Result<PathBuf, String> {
    match over {
        Some(p) if p.exists() => Ok(p.to_path_buf()),
        Some(p) => Err(format!("{} isn't there", p.display())),
        None => which::which("claude")
            .map_err(|_| "Claude Code isn't installed, or `claude` isn't on PATH. Install it and sign in with `claude`.".to_string()),
    }
}

/// The arguments for one turn. Nothing here changes the user's permission mode, settings or MCP servers.
pub fn args(spec: &TurnSpec) -> Vec<String> {
    let mut a: Vec<String> = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
        "--include-partial-messages", "--permission-prompt-tool", "stdio"].iter().map(|s| s.to_string()).collect();
    a.push(if spec.resume { "--resume" } else { "--session-id" }.into());
    a.push(spec.session_id.clone());
    if let Some(m) = spec.model.as_deref().filter(|m| !m.is_empty()) {
        a.extend(["--model".into(), m.to_string()]);
    }
    if let Some(e) = spec.effort.as_deref().filter(|e| !e.is_empty()) {
        a.extend(["--effort".into(), e.to_string()]);
    }
    if let Some(s) = spec.system.as_deref().filter(|s| !s.is_empty()) {
        a.extend(["--append-system-prompt".into(), s.to_string()]);
    }
    if let Some(c) = &spec.mcp_config {
        a.extend(["--mcp-config".into(), c.display().to_string()]);
    }
    if !spec.allowed_tools.is_empty() {
        a.push("--allowedTools".into());
        a.push(spec.allowed_tools.join(","));
    }
    if !spec.disallowed_tools.is_empty() {
        a.push("--disallowedTools".into());
        a.push(spec.disallowed_tools.join(","));
    }
    for d in &spec.add_dirs {
        a.extend(["--add-dir".into(), d.display().to_string()]);
    }
    a
}

/// Ends a CLI process and everything it started.
fn end(child: &mut tokio::process::Child) {
    if let Some(pid) = child.id() {
        crate::procs::end_group(pid);
    }
    let _ = child.start_kill();
}

fn command(bin: &Path, cwd: &Path, args: &[String], env: &[(String, String)]) -> Command {
    let mut c = Command::new(bin);
    c.args(args).current_dir(cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    // A group of its own, so that a stop ends what the CLI started too (a test run, a server, a push).
    #[cfg(unix)]
    c.process_group(0);
    for k in SESSION_MARKS {
        c.env_remove(k);
    }
    for (k, v) in env {
        c.env(k, v);
    }
    c
}

/// A short line for what a tool call does, for the work-in-progress line.
pub fn tool_summary(name: &str, input: &Value) -> String {
    let s = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let detail = match name {
        "Bash" => s("command"),
        "Read" | "Write" | "Edit" | "NotebookEdit" => s("file_path"),
        "Grep" | "Glob" => s("pattern"),
        "Agent" | "Task" => s("description"),
        "WebFetch" => s("url"),
        "WebSearch" => s("query"),
        "Skill" => s("skill"),
        _ => String::new(),
    };
    let detail: String = detail.lines().next().unwrap_or("").chars().take(120).collect();
    let name = name.strip_prefix("mcp__").map(|n| n.replacen("__", ": ", 1)).unwrap_or_else(|| name.to_string());
    if detail.is_empty() { name } else { format!("{name}: {detail}") }
}

pub fn is_sub_agent_tool(name: &str) -> bool {
    name == "Agent" || name == "Task"
}

/// The usage of a `result` line: the main session's own, and what its sub-agents used on top.
pub fn usage(result: &Value, model: Option<String>) -> Usage {
    let n = |v: &Value, k: &str| v.get(k).and_then(Value::as_i64).unwrap_or(0);
    let Some(main) = result.get("usage").filter(|u| u.is_object()) else {
        return Usage { model, ..Usage::default() };
    };
    // "In" is everything the model read this turn; "cached" is the part of it that came from the cache.
    let cached = n(main, "cache_read_input_tokens");
    let input = n(main, "input_tokens") + cached + n(main, "cache_creation_input_tokens");
    let output = n(main, "output_tokens");
    let (mut all_in, mut all_out, mut all_cached) = (0, 0, 0);
    let mut top: Option<(i64, String)> = None;
    if let Some(models) = result.get("modelUsage").and_then(Value::as_object) {
        for (name, m) in models {
            all_in += n(m, "inputTokens") + n(m, "cacheReadInputTokens") + n(m, "cacheCreationInputTokens");
            all_out += n(m, "outputTokens");
            all_cached += n(m, "cacheReadInputTokens");
            if top.as_ref().is_none_or(|(o, _)| n(m, "outputTokens") > *o) {
                top = Some((n(m, "outputTokens"), name.clone()));
            }
        }
    }
    Usage {
        input,
        output,
        cached,
        sub_input: (all_in - input).max(0),
        sub_output: (all_out - output).max(0),
        sub_cached: (all_cached - cached).max(0),
        sub_agents: result.pointer("/subagent_stats/spawned").and_then(Value::as_i64).unwrap_or(0),
        cost: result.get("total_cost_usd").and_then(Value::as_f64),
        measured: true,
        model: model.or(top.map(|(_, m)| m)),
        session_total: (all_in, all_out, all_cached),
    }
}

/// The events one line of Claude Code's output stands for. `Err` holds the `result` line.
pub fn events(line: &Value) -> Result<Vec<TurnEvent>, Value> {
    let main = line.get("parent_tool_use_id").is_none_or(Value::is_null);
    let mut out = Vec::new();
    match line.get("type").and_then(Value::as_str).unwrap_or("") {
        "result" => return Err(line.clone()),
        "system" if line.get("subtype").and_then(Value::as_str) == Some("init") => out.push(TurnEvent::Started {
            session_id: line.get("session_id").and_then(Value::as_str).unwrap_or("").to_string(),
            model: line.get("model").and_then(Value::as_str).map(str::to_string),
        }),
        "stream_event" if main => {
            if line.pointer("/event/delta/type").and_then(Value::as_str) == Some("text_delta") {
                if let Some(t) = line.pointer("/event/delta/text").and_then(Value::as_str) {
                    out.push(TurnEvent::TextDelta(t.to_string()));
                }
            }
        }
        "assistant" => {
            for block in line.pointer("/message/content").and_then(Value::as_array).into_iter().flatten() {
                match block.get("type").and_then(Value::as_str) {
                    Some("text") if main => {
                        if let Some(t) = block.get("text").and_then(Value::as_str).filter(|t| !t.trim().is_empty()) {
                            out.push(TurnEvent::Text(t.to_string()));
                        }
                    }
                    Some("tool_use") => {
                        let name = block.get("name").and_then(Value::as_str).unwrap_or("tool");
                        out.push(TurnEvent::Tool {
                            id: block.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
                            name: name.to_string(),
                            summary: tool_summary(name, block.get("input").unwrap_or(&Value::Null)),
                            sub: !main,
                        });
                    }
                    _ => {}
                }
            }
        }
        "user" => {
            for block in line.pointer("/message/content").and_then(Value::as_array).into_iter().flatten() {
                if block.get("type").and_then(Value::as_str) == Some("tool_result") {
                    if let Some(id) = block.get("tool_use_id").and_then(Value::as_str) {
                        out.push(TurnEvent::ToolDone { id: id.to_string() });
                    }
                }
            }
        }
        "control_request" if line.pointer("/request/subtype").and_then(Value::as_str) == Some("can_use_tool") => {
            let r = &line["request"];
            let tool = r.get("tool_name").and_then(Value::as_str).unwrap_or("tool");
            let input = r.get("input").cloned().unwrap_or(Value::Null);
            out.push(TurnEvent::Question {
                request_id: line.get("request_id").and_then(Value::as_str).unwrap_or("").to_string(),
                tool: tool.to_string(),
                description: tool_summary(tool, &input),
                can_always: r.get("permission_suggestions").and_then(Value::as_array).is_some_and(|s| !s.is_empty()),
            });
        }
        _ => {}
    }
    Ok(out)
}

fn user_line(prompt: &str) -> String {
    json!({ "type": "user", "message": { "role": "user", "content": [{ "type": "text", "text": prompt }] } }).to_string() + "\n"
}

const INIT: &str = "{\"type\":\"control_request\",\"request_id\":\"hersir-init\",\"request\":{\"subtype\":\"initialize\"}}\n";
const MCP_STATUS: &str = "{\"type\":\"control_request\",\"request_id\":\"hersir-mcp\",\"request\":{\"subtype\":\"mcp_status\"}}\n";
const INTERRUPT: &str = "{\"type\":\"control_request\",\"request_id\":\"hersir-stop\",\"request\":{\"subtype\":\"interrupt\"}}\n";

/// A CLI process that stays between the turns of one session, so the next turn doesn't wait for a start-up
/// (about a second to the first word instead of four).
pub struct Live {
    child: Child,
    stdin: ChildStdin,
    lines: mpsc::UnboundedReceiver<String>,
    stderr: Arc<Mutex<String>>,
    stderr_done: tokio::task::JoinHandle<()>,
    /// What it was started with. A turn that would be started differently gets a new process.
    started_with: Vec<String>,
    model: Option<String>,
    used: std::time::Instant,
}

impl Live {
    /// How long ago its last turn ended.
    pub fn idle(&self) -> Duration {
        self.used.elapsed()
    }

    pub fn pid(&self) -> Option<u32> {
        self.child.id()
    }

    /// Whether this process is still there and is what a turn with `spec` would start.
    pub fn fits(&mut self, bin: Option<&Path>, spec: &TurnSpec) -> bool {
        program(bin).is_ok_and(|bin| self.started_with == started_with(&bin, spec)) && matches!(self.child.try_wait(), Ok(None))
    }

    async fn send(&mut self, prompt: &str) -> bool {
        self.stdin.write_all(user_line(prompt).as_bytes()).await.is_ok() && self.stdin.flush().await.is_ok()
    }

    /// Ends the process: it stops by itself when its input closes, and is stopped when it doesn't. Gives back what
    /// it wrote to its error output.
    pub async fn close(self, at_once: bool) -> String {
        let Live { mut child, stdin, stderr, mut stderr_done, .. } = self;
        drop(stdin);
        if at_once {
            end(&mut child);
        }
        if tokio::time::timeout(Duration::from_secs(5), child.wait()).await.is_err() {
            end(&mut child);
            let _ = child.wait().await;
        }
        let _ = tokio::time::timeout(Duration::from_secs(2), &mut stderr_done).await;
        let text = stderr.lock().unwrap_or_else(|e| e.into_inner()).clone();
        text
    }
}

/// Everything a process is started with, apart from the message and whether the session is new.
fn started_with(bin: &Path, spec: &TurnSpec) -> Vec<String> {
    let mut one = spec.clone();
    one.resume = true;
    let mut all = vec![bin.display().to_string(), spec.cwd.display().to_string()];
    all.extend(args(&one));
    all.extend(spec.env.iter().map(|(k, v)| format!("{k}={v}")));
    all
}

/// Starts the CLI and waits for what a turn needs. The message is not sent yet.
async fn start(bin: &Path, spec: &TurnSpec) -> Result<Live, String> {
    let mut child = command(bin, &spec.cwd, &args(spec), &spec.env)
        .spawn()
        .map_err(|e| format!("Claude Code couldn't be started ({}): {e}", bin.display()))?;
    let stdin = child.stdin.take().expect("stdin is piped");
    let stdout = child.stdout.take().expect("stdout is piped");
    let mut stderr_pipe = child.stderr.take().expect("stderr is piped");
    // Both outputs are read all the time, so the process never waits on a full pipe.
    let stderr = Arc::new(Mutex::new(String::new()));
    let into = stderr.clone();
    let stderr_done = tokio::spawn(async move {
        let mut buf = [0u8; 4096];
        while let Ok(n) = stderr_pipe.read(&mut buf).await {
            if n == 0 {
                break;
            }
            let mut s = into.lock().unwrap_or_else(|e| e.into_inner());
            s.push_str(&String::from_utf8_lossy(&buf[..n]));
            if s.len() > 64_000 {
                let cut = (s.len() - 32_000..s.len()).find(|i| s.is_char_boundary(*i)).unwrap_or(s.len());
                s.drain(..cut);
            }
        }
    });
    let (tx, lines) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let mut out = BufReader::new(stdout);
        let mut line = Vec::new();
        loop {
            line.clear();
            match out.read_until(b'\n', &mut line).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if tx.send(String::from_utf8_lossy(&line).into_owned()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    let mut p = Live { child, stdin, lines, stderr, stderr_done, started_with: started_with(bin, spec), model: None, used: std::time::Instant::now() };

    let mut started = p.stdin.write_all(INIT.as_bytes()).await.is_ok() && p.stdin.flush().await.is_ok();
    if let (true, Some(server)) = (started, spec.wait_for_mcp.as_deref()) {
        // Claude Code connects MCP servers in the background. A message sent before ours is connected would find the
        // Chief without its tools, so ask until it is there. A server that can't start is said plainly.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        let mut asked = tokio::time::Instant::now() - Duration::from_secs(1);
        loop {
            if asked.elapsed() >= Duration::from_millis(250) {
                asked = tokio::time::Instant::now();
                if p.stdin.write_all(MCP_STATUS.as_bytes()).await.is_err() || p.stdin.flush().await.is_err() {
                    started = false;
                    break;
                }
            }
            let line = match tokio::time::timeout(Duration::from_millis(250), p.lines.recv()).await {
                Err(_) if tokio::time::Instant::now() > deadline => break,
                Err(_) => continue,
                Ok(Some(line)) => line,
                Ok(None) => {
                    started = false;
                    break;
                }
            };
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            if v.pointer("/response/request_id").and_then(Value::as_str) != Some("hersir-mcp") {
                continue;
            }
            if v.pointer("/response/subtype").and_then(Value::as_str) != Some("success") {
                break; // this Claude Code can't say; go on and hope
            }
            let ours = v.pointer("/response/response/mcpServers").and_then(Value::as_array)
                .and_then(|all| all.iter().find(|s| s.get("name").and_then(Value::as_str) == Some(server)));
            match ours.and_then(|s| s.get("status")).and_then(Value::as_str) {
                Some("connected") => break,
                Some("failed") => {
                    let why = ours.and_then(|s| s.get("error")).and_then(Value::as_str).unwrap_or("it gave no reason").to_string();
                    p.close(true).await;
                    return Err(format!("Claude Code couldn't start Hersir Slim's own tools ({why}). Restart Hersir Slim with `hersir-slim stop` and `hersir-slim open`."));
                }
                _ if tokio::time::Instant::now() > deadline => break,
                _ => {}
            }
        }
    }
    if !started {
        let err = p.close(true).await;
        return Err(plain_error(&err, "Claude Code stopped before it read the message."));
    }
    Ok(p)
}

/// Starts the process a session's next turn will use, ahead of the message, so that turn doesn't wait for it.
/// Nothing is sent to the model.
pub async fn warm(bin: Option<&Path>, spec: &TurnSpec) -> Option<Live> {
    let bin = program(bin).ok()?;
    if !spec.cwd.is_dir() {
        return None;
    }
    start(&bin, spec).await.ok()
}

async fn start_and_send(bin: &Path, spec: &TurnSpec) -> Result<Live, String> {
    let mut p = start(bin, spec).await?;
    if !p.send(&spec.prompt).await {
        let err = p.close(true).await;
        return Err(plain_error(&err, "Claude Code stopped before it read the message."));
    }
    Ok(p)
}

/// What came of listening to one turn.
#[derive(Default)]
struct Heard {
    result: Option<Value>,
    stopped: bool,
    session_id: Option<String>,
    first_sign: Option<Duration>,
    events: usize,
}

/// Passes on what the CLI says until the turn's result, and passes the user's stop and answers to the CLI.
async fn listen(
    p: &mut Live,
    events_tx: &mpsc::UnboundedSender<TurnEvent>,
    control: &mut mpsc::UnboundedReceiver<Control>,
    control_open: &mut bool,
    clock: std::time::Instant,
) -> Heard {
    let mut h = Heard::default();
    let mut pending: std::collections::HashMap<String, Value> = Default::default();
    let stop_deadline = tokio::time::sleep(Duration::from_secs(3600 * 24));
    tokio::pin!(stop_deadline);
    loop {
        tokio::select! {
            line = p.lines.recv() => {
                let Some(line) = line else { break };
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                if v.pointer("/request/subtype").and_then(Value::as_str) == Some("can_use_tool") {
                    if let Some(id) = v.get("request_id").and_then(Value::as_str) {
                        pending.insert(id.to_string(), v["request"].clone());
                    }
                }
                match events(&v) {
                    Ok(evs) => for e in evs {
                        if let TurnEvent::Started { session_id: s, model: m } = &e {
                            h.session_id = Some(s.clone()).filter(|s| !s.is_empty());
                            if m.is_some() {
                                p.model = m.clone();
                            }
                        }
                        if h.first_sign.is_none() && matches!(e, TurnEvent::TextDelta(_) | TurnEvent::Text(_) | TurnEvent::Tool { .. }) {
                            h.first_sign = Some(clock.elapsed());
                        }
                        h.events += 1;
                        let _ = events_tx.send(e);
                    },
                    Err(r) => { h.result = Some(r); break; }
                }
            }
            c = control.recv(), if *control_open => match c {
                Some(Control::Stop) => {
                    h.stopped = true;
                    let _ = p.stdin.write_all(INTERRUPT.as_bytes()).await;
                    let _ = p.stdin.flush().await;
                    stop_deadline.as_mut().reset(tokio::time::Instant::now() + Duration::from_secs(8));
                }
                Some(Control::Answer { request_id, allow, always }) => {
                    let Some(req) = pending.remove(&request_id) else { continue };
                    let response = if allow {
                        let mut r = json!({ "behavior": "allow", "updatedInput": req.get("input").cloned().unwrap_or(json!({})) });
                        if always {
                            if let Some(s) = req.get("permission_suggestions").filter(|s| s.is_array()) {
                                r["updatedPermissions"] = s.clone();
                            }
                        }
                        r
                    } else {
                        json!({ "behavior": "deny", "message": "The user said no to this." })
                    };
                    let line = json!({ "type": "control_response", "response": { "subtype": "success", "request_id": request_id, "response": response } }).to_string() + "\n";
                    let _ = p.stdin.write_all(line.as_bytes()).await;
                    let _ = p.stdin.flush().await;
                }
                None => *control_open = false,
            },
            _ = &mut stop_deadline => { end(&mut p.child); break; }
        }
    }
    h
}

/// Runs one turn to its end. Events go to `events_tx` as they happen; `control` stops the turn or answers a question.
/// `kept` is the process the session's last turn left behind, when there is one; with `spec.keep` the process is
/// given back after a turn that ended well, for the next turn.
pub async fn run_turn(
    bin: Option<&Path>,
    spec: TurnSpec,
    events_tx: mpsc::UnboundedSender<TurnEvent>,
    mut control: mpsc::UnboundedReceiver<Control>,
    kept: Option<Live>,
) -> (Outcome, Option<Live>) {
    let fail = |error: String| (Outcome { error: Some(error), ..Outcome::default() }, None);
    let bin = match program(bin) {
        Ok(b) => b,
        Err(e) => return fail(e),
    };
    if !spec.cwd.is_dir() {
        return fail(format!("The folder {} isn't there.", spec.cwd.display()));
    }
    let clock = std::time::Instant::now();
    let mut reused = None;
    if let Some(mut k) = kept {
        let usable = k.started_with == started_with(&bin, &spec) && matches!(k.child.try_wait(), Ok(None)) && {
            while k.lines.try_recv().is_ok() {} // whatever it said since its last turn
            k.send(&spec.prompt).await
        };
        if usable {
            reused = Some(k);
        } else {
            tokio::spawn(async move { k.close(false).await });
        }
    }
    let was_kept = reused.is_some();
    let mut p = match reused {
        Some(p) => p,
        None => match start_and_send(&bin, &spec).await {
            Ok(p) => p,
            Err(e) => return fail(e),
        },
    };
    let sent_after = clock.elapsed();
    let mut control_open = true;
    let mut heard = listen(&mut p, &events_tx, &mut control, &mut control_open, clock).await;
    if was_kept && heard.result.is_none() && !heard.stopped && heard.events == 0 {
        // The kept process was gone after all. Nothing of the turn was passed on yet: start again the usual way.
        tokio::spawn(async move { p.close(true).await });
        p = match start_and_send(&bin, &spec).await {
            Ok(p) => p,
            Err(e) => return fail(e),
        };
        heard = listen(&mut p, &events_tx, &mut control, &mut control_open, clock).await;
    }
    let Heard { result, stopped, session_id, first_sign, .. } = heard;
    let model = p.model.clone();
    let ended_well = !stopped && result.as_ref().is_some_and(|r| !r.get("is_error").and_then(Value::as_bool).unwrap_or(false));
    let (err, live) = if spec.keep && ended_well && matches!(p.child.try_wait(), Ok(None)) {
        p.used = std::time::Instant::now();
        (String::new(), Some(p))
    } else {
        // A stopped turn ends with everything the CLI started; one that ended by itself gets a moment to go.
        (p.close(stopped).await, None)
    };
    tracing::info!(
        "turn in {}{}: message sent after {:.1}s, first sign of life after {}, ended after {:.1}s",
        spec.cwd.display(), if was_kept { " (its process was ready)" } else { "" }, sent_after.as_secs_f32(),
        first_sign.map(|d| format!("{:.1}s", d.as_secs_f32())).unwrap_or_else(|| "never".into()), clock.elapsed().as_secs_f32()
    );

    let Some(r) = result else {
        return (Outcome {
            ok: false,
            stopped,
            session_id,
            error: (!stopped).then(|| plain_error(&err, "Claude Code stopped without an answer.")),
            usage: Usage { model, ..Usage::default() },
            ..Outcome::default()
        }, None);
    };
    let text = r.get("result").and_then(Value::as_str).unwrap_or("").to_string();
    let is_error = r.get("is_error").and_then(Value::as_bool).unwrap_or(false);
    (Outcome {
        ok: !is_error && !stopped,
        error: is_error.then(|| if text.trim().is_empty() {
            format!("Claude Code ended the turn with an error ({}).", r.get("subtype").and_then(Value::as_str).unwrap_or("unknown"))
        } else {
            text.clone()
        }),
        session_id: r.get("session_id").and_then(Value::as_str).map(str::to_string).or(session_id),
        usage: usage(&r, model),
        text,
        stopped,
    }, live)
}

fn plain_error(stderr: &str, fallback: &str) -> String {
    let said: Vec<&str> = stderr.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    // A session that is gone is what matters most, whatever the CLI wrote after it: the turn is then run again in
    // a fresh session.
    let gone = said.iter().find(|l| {
        let l = l.to_ascii_lowercase();
        l.contains("no conversation found") || l.contains("session") && l.contains("not found")
    });
    match gone.or(said.last()) {
        Some(l) => format!("{fallback} It said: {}", l.chars().take(300).collect::<String>()),
        None => fallback.to_string(),
    }
}

/// Asks Claude Code for its models, without starting a conversation. Takes a second or two.
pub async fn models(bin: Option<&Path>, cwd: &Path) -> Vec<ModelOption> {
    let Ok(bin) = program(bin) else { return vec![] };
    let args: Vec<String> = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--no-session-persistence"]
        .iter().map(|s| s.to_string()).collect();
    let Ok(mut child) = command(&bin, cwd, &args, &[]).stderr(Stdio::null()).spawn() else { return vec![] };
    let mut stdin = child.stdin.take().expect("stdin is piped");
    let stdout = child.stdout.take().expect("stdout is piped");
    let _ = stdin.write_all(INIT.as_bytes()).await;
    let _ = stdin.flush().await;
    let read = async {
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            if v.get("type").and_then(Value::as_str) == Some("control_response") {
                return parse_models(&v);
            }
        }
        vec![]
    };
    let found = tokio::time::timeout(Duration::from_secs(20), read).await.unwrap_or_default();
    drop(stdin);
    if tokio::time::timeout(Duration::from_secs(3), child.wait()).await.is_err() {
        end(&mut child);
        let _ = child.wait().await;
    }
    found
}

pub fn parse_models(response: &Value) -> Vec<ModelOption> {
    let s = |m: &Value, k: &str| m.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    response.pointer("/response/response/models").and_then(Value::as_array).into_iter().flatten()
        // "default" is the CLI's own choice, which is what picking no model already means.
        .filter(|m| !s(m, "value").is_empty() && s(m, "value") != "default")
        .map(|m| ModelOption {
            value: s(m, "value"),
            name: Some(s(m, "displayName")).filter(|n| !n.is_empty()).unwrap_or_else(|| s(m, "value")),
            description: s(m, "description"),
            efforts: m.get("supportedEffortLevels").and_then(Value::as_array).into_iter().flatten()
                .filter_map(|e| e.as_str().map(str::to_string)).collect(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turns_arguments_leave_the_users_setup_alone() {
        let spec = TurnSpec { session_id: "s1".into(), prompt: "hi".into(), ..TurnSpec::default() };
        let a = args(&spec);
        assert!(a.windows(2).any(|w| w == ["--session-id", "s1"]));
        for never in ["--permission-mode", "--strict-mcp-config", "--setting-sources", "--dangerously-skip-permissions", "--tools"] {
            assert!(!a.iter().any(|x| x == never), "{never} must never be passed");
        }
        let spec = TurnSpec { resume: true, model: Some("opus".into()), effort: Some("high".into()), ..spec };
        let a = args(&spec);
        assert!(a.windows(2).any(|w| w == ["--resume", "s1"]) && a.windows(2).any(|w| w == ["--model", "opus"]) && a.windows(2).any(|w| w == ["--effort", "high"]));
    }

    #[test]
    fn usage_splits_the_sub_agents_off() {
        let r = json!({
            "usage": { "input_tokens": 100, "output_tokens": 20, "cache_read_input_tokens": 1000, "cache_creation_input_tokens": 500 },
            "modelUsage": {
                "claude-opus-5-5": { "inputTokens": 100, "outputTokens": 20, "cacheReadInputTokens": 1000, "cacheCreationInputTokens": 500 },
                "claude-haiku-5-5": { "inputTokens": 40, "outputTokens": 9, "cacheReadInputTokens": 300, "cacheCreationInputTokens": 0 }
            },
            "total_cost_usd": 0.5, "subagent_stats": { "spawned": 2 }
        });
        let u = usage(&r, None);
        assert_eq!((u.input, u.output, u.cached), (1600, 20, 1000));
        assert_eq!((u.sub_input, u.sub_output, u.sub_cached, u.sub_agents), (340, 9, 300, 2));
        assert_eq!((u.cost, u.measured, u.model.as_deref()), (Some(0.5), true, Some("claude-opus-5-5")));
        assert!(!usage(&json!({}), None).measured);
    }

    #[test]
    fn lines_become_events() {
        let main_delta = json!({"type":"stream_event","parent_tool_use_id":null,"event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hel"}}});
        assert_eq!(events(&main_delta).unwrap(), vec![TurnEvent::TextDelta("Hel".into())]);
        let sub_delta = json!({"type":"stream_event","parent_tool_use_id":"t1","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"x"}}});
        assert!(events(&sub_delta).unwrap().is_empty());
        let tool = json!({"type":"assistant","parent_tool_use_id":null,"message":{"content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"npm test\nsecond line"}}]}});
        assert_eq!(events(&tool).unwrap(), vec![TurnEvent::Tool { id: "t1".into(), name: "Bash".into(), summary: "Bash: npm test".into(), sub: false }]);
        let sub_tool = json!({"type":"assistant","parent_tool_use_id":"t1","message":{"content":[{"type":"tool_use","id":"t2","name":"mcp__trello__read","input":{}}]}});
        assert_eq!(events(&sub_tool).unwrap(), vec![TurnEvent::Tool { id: "t2".into(), name: "mcp__trello__read".into(), summary: "trello: read".into(), sub: true }]);
        let done = json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1"}]}});
        assert_eq!(events(&done).unwrap(), vec![TurnEvent::ToolDone { id: "t1".into() }]);
        let q = json!({"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"Write","input":{"file_path":"/a/b.txt"},"permission_suggestions":[{"type":"setMode"}]}});
        assert_eq!(events(&q).unwrap(), vec![TurnEvent::Question { request_id: "r1".into(), tool: "Write".into(), description: "Write: /a/b.txt".into(), can_always: true }]);
        assert!(events(&json!({"type":"result","result":"done"})).is_err());
    }

    #[test]
    fn models_come_from_the_handshake() {
        let r = json!({"type":"control_response","response":{"subtype":"success","request_id":"hersir-init","response":{"models":[
            {"value":"opus","displayName":"Opus 5.5","description":"Most capable","supportedEffortLevels":["low","high"]},
            {"value":"haiku","displayName":"","description":""}]}}});
        let m = parse_models(&r);
        assert_eq!(m.len(), 2);
        assert_eq!((m[0].name.as_str(), m[0].efforts.len(), m[1].name.as_str()), ("Opus 5.5", 2, "haiku"));
    }

    #[test]
    fn a_lost_session_is_heard_whatever_follows_it() {
        let e = plain_error("No conversation found with session ID: abc\nRun with --debug for details.\n", "Claude Code stopped without an answer.");
        assert!(e.contains("No conversation found"), "{e}");
        assert!(plain_error("first\nlast\n", "It stopped.").ends_with("It said: last"));
    }
}
