//! A provider is a coding CLI that Hersir Slim can start. This version drives Claude Code; the others are listed
//! when their program is found, and marked as not usable yet.
use std::path::PathBuf;

use serde::Serialize;

pub mod claude;

/// One turn of one session.
#[derive(Clone, Debug, Default)]
pub struct TurnSpec {
    pub cwd: PathBuf,
    pub session_id: String,
    /// Continue `session_id`; else start it.
    pub resume: bool,
    pub prompt: String,
    /// The role's instructions, added to the CLI's own system prompt.
    pub system: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Hersir Slim's own MCP server, for the Chief. Added to the user's servers, never in place of them.
    pub mcp_config: Option<PathBuf>,
    /// The MCP server that has to be connected before the message is sent (the Chief can't work without its tools).
    pub wait_for_mcp: Option<String>,
    pub allowed_tools: Vec<String>,
    pub disallowed_tools: Vec<String>,
    pub add_dirs: Vec<PathBuf>,
    pub env: Vec<(String, String)>,
    /// Keep the CLI's process after the turn, for the session's next turn (the Chief's, which should answer fast).
    pub keep: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TurnEvent {
    Started { session_id: String, model: Option<String> },
    /// The main session's answer as it is written.
    TextDelta(String),
    /// A finished block of the main session's answer.
    Text(String),
    /// A tool call; `sub` when a sub-agent made it.
    Tool { id: String, name: String, summary: String, sub: bool },
    ToolDone { id: String },
    /// The CLI's own permission question.
    Question { request_id: String, tool: String, description: String, can_always: bool },
}

#[derive(Debug)]
pub enum Control {
    Stop,
    Answer { request_id: String, allow: bool, always: bool },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    pub input: i64,
    pub output: i64,
    pub cached: i64,
    pub sub_input: i64,
    pub sub_output: i64,
    pub sub_cached: i64,
    pub sub_agents: i64,
    pub cost: Option<f64>,
    /// False when the CLI reported nothing.
    pub measured: bool,
    pub model: Option<String>,
    /// What the CLI reports for the session as a whole, all models together: input, output, cached tokens. A
    /// continued session reports the sum of all its turns here, so the caller takes the difference.
    pub session_total: (i64, i64, i64),
}

#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub ok: bool,
    /// The turn's final answer.
    pub text: String,
    /// Why it failed, in plain words.
    pub error: Option<String>,
    pub session_id: Option<String>,
    pub usage: Usage,
    pub stopped: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct ModelOption {
    pub value: String,
    pub name: String,
    pub description: String,
    pub efforts: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProviderInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub found: bool,
    pub usable: bool,
    pub note: Option<String>,
    pub models: Vec<ModelOption>,
}

/// The providers of the design, with whether their program is on this computer.
pub fn list(claude_bin: Option<&std::path::Path>, claude_models: Vec<ModelOption>) -> Vec<ProviderInfo> {
    let found = |program: &str| which::which(program).is_ok();
    let claude_found = claude_bin.map(|p| p.exists()).unwrap_or_else(|| found("claude"));
    let later = |id, name, program: &str| ProviderInfo {
        id,
        name,
        found: found(program),
        usable: false,
        note: Some(if found(program) { "Not in this version yet".into() } else { format!("`{program}` isn't installed") }),
        models: vec![],
    };
    vec![
        ProviderInfo {
            id: "claude",
            name: "Claude",
            found: claude_found,
            usable: claude_found,
            note: (!claude_found).then(|| "`claude` isn't installed or isn't on PATH".to_string()),
            models: claude_models,
        },
        later("codex", "Codex", "codex"),
        later("grok", "Grok Build", "cursor-agent"),
        later("opencode", "OpenCode", "opencode"),
    ]
}
