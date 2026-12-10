//! `hersir-slim mcp`: the Chief's tools as an MCP server over standard input and output. It holds nothing itself;
//! every call goes to the running program, which is started when it isn't running.
use std::io::{BufRead, Write};

use serde_json::{json, Value};

use crate::client::Client;
use crate::paths::Paths;
use crate::tools;

const INSTRUCTIONS: &str = "Hersir Slim: one Chief that coordinates the user's software projects. Each project has a coordinator, a separate coding session in that project's folder. Call get_chief_brief first. Hand work to a coordinator with ask_coordinator, passing the user's own words exactly in user_message; it returns at once, and get_updates tells you later what finished, asks or failed. You are not woken by the program here, so look with get_updates when the user comes back or asks.";

/// Set in the environment of coordinators and checkers. The tools here are the Chief's.
pub const ROLE: &str = "HERSIR_SLIM_ROLE";

fn answer(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// The answer to one request, or `None` for a notification.
pub fn handle(msg: &Value, call_tool: impl FnMut(&str, &Value) -> Result<String, String>) -> Option<Value> {
    handle_as(msg, true, call_tool)
}

/// As `handle`; a caller that isn't the Chief's (`chiefs` false) is given no tools.
pub fn handle_as(msg: &Value, chiefs: bool, mut call_tool: impl FnMut(&str, &Value) -> Result<String, String>) -> Option<Value> {
    let id = msg.get("id").filter(|i| !i.is_null())?;
    let method = msg.get("method").and_then(Value::as_str)?;
    Some(match method {
        "initialize" => answer(id, json!({
            "protocolVersion": msg.pointer("/params/protocolVersion").and_then(Value::as_str).unwrap_or("2025-06-18"),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "hersir-slim", "version": env!("CARGO_PKG_VERSION") },
            "instructions": INSTRUCTIONS,
        })),
        "ping" => answer(id, json!({})),
        "tools/list" => answer(id, json!({ "tools": if chiefs { tools::definitions() } else { Vec::new() } })),
        "tools/call" if !chiefs => answer(id, json!({ "content": [{ "type": "text", "text": "These tools are the Chief's. A project's coordinator and its checkers work in their own folder and report with their result block." }], "isError": true })),
        "tools/call" => {
            let name = msg.pointer("/params/name").and_then(Value::as_str).unwrap_or("");
            let args = msg.pointer("/params/arguments").cloned().unwrap_or_else(|| json!({}));
            let (text, failed) = match call_tool(name, &args) {
                Ok(t) => (t, false),
                Err(e) => (e, true),
            };
            answer(id, json!({ "content": [{ "type": "text", "text": text }], "isError": failed }))
        }
        "resources/list" => answer(id, json!({ "resources": [] })),
        "prompts/list" => answer(id, json!({ "prompts": [] })),
        _ => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("Hersir Slim has no method {method}.") } }),
    })
}

pub fn run(paths: &Paths) -> anyhow::Result<()> {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    let mut client: Option<Client> = None;
    // Started inside a coordinator's or checker's session (the user has this among their own MCP servers).
    let chiefs = std::env::var(ROLE).map_or(true, |r| r.is_empty() || r == "chief");
    for line in stdin.lock().lines() {
        let line = line?;
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        let reply = handle_as(&msg, chiefs, |name, args| {
            // The program may have been restarted on another port since the last call.
            for attempt in 0..2 {
                if client.is_none() {
                    client = Some(Client::find_or_start(paths).map_err(|e| e.to_string())?);
                }
                match client.as_ref().unwrap().post(&format!("/api/tool/{name}"), args) {
                    Ok(v) => return Ok(v.get("text").and_then(Value::as_str).unwrap_or("").to_string()),
                    // Only when nothing was reached: a call that timed out may still be running, and must not run twice.
                    Err(e) if attempt == 0 && e.to_string().contains("isn't answering") && !e.to_string().contains("timed out") => client = None,
                    Err(e) => return Err(e.to_string()),
                }
            }
            Err("Hersir Slim isn't answering.".to_string())
        });
        if let Some(r) = reply {
            writeln!(out, "{r}")?;
            out.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speaks_enough_mcp() {
        let none = |_: &str, _: &Value| -> Result<String, String> { panic!("no tool call expected") };
        let init = handle(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}), none).unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(init["result"]["serverInfo"]["name"], "hersir-slim");
        assert!(handle(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}), none).is_none());
        let list = handle(&json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}), none).unwrap();
        let tools = list["result"]["tools"].as_array().unwrap();
        assert!(tools.len() >= 15);
        let ask = tools.iter().find(|t| t["name"] == "ask_coordinator").unwrap();
        assert_eq!(ask["inputSchema"]["required"], json!(["project", "instructions", "job"]));
        let ok = handle(&json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"memory_list","arguments":{}}}), |n, _| Ok(format!("called {n}"))).unwrap();
        assert_eq!(ok["result"]["content"][0]["text"], "called memory_list");
        assert_eq!(ok["result"]["isError"], false);
        let bad = handle(&json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"x"}}), |_, _| Err("no".into())).unwrap();
        assert_eq!(bad["result"]["isError"], true);
        assert_eq!(handle(&json!({"jsonrpc":"2.0","id":5,"method":"nope"}), none).unwrap()["error"]["code"], -32601);
        // Inside a coordinator's or checker's session there are no tools to list or call.
        let list = handle_as(&json!({"jsonrpc":"2.0","id":6,"method":"tools/list"}), false, none).unwrap();
        assert_eq!(list["result"]["tools"], json!([]));
        let call = handle_as(&json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"set_switch","arguments":{}}}), false, none).unwrap();
        assert_eq!(call["result"]["isError"], true);
    }
}
