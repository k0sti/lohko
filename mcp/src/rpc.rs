//! JSON-RPC as MCP has it. The version of 2026-07-28 has no sessions: each request says by itself
//! which version it is. Older ones begin with `initialize`. Both are answered.

use base64::{Engine, prelude::BASE64_STANDARD};
use serde_json::{Value as Json, json};

use crate::tools::Told;

const NEWEST: &str = "2026-07-28";
/// Those that begin with `initialize`, newest first.
const OLDER: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const VERSION: &str = "io.modelcontextprotocol/protocolVersion";

const BROKEN: i64 = -32700;
const NO_REQUEST: i64 = -32600;
const NO_METHOD: i64 = -32601;
const WRONG: i64 = -32602;
const OTHER_VERSION: i64 = -32022;

/// What an AI is in a world: a maker, or a player.
/// Under this name a result carries what the owner of the world has said.
pub const OWNER: &str = "lohko/owner";

pub trait Role {
    /// What it should know before it begins.
    fn about(&self) -> String;
    /// The tools as MCP lists them.
    fn list(&mut self) -> Json;
    /// None if there is no such tool.
    fn call(&mut self, name: &str, with: &Json) -> Option<Result<Told, String>>;
    /// What the owner of the world has said since the last call, each with `name` and `text`.
    fn owner_lines(&mut self) -> Vec<Json> {
        Vec::new()
    }
}

fn fault(id: &Json, code: i64, text: &str, data: Option<Json>) -> String {
    let mut error = json!({"code": code, "message": text});
    if let Some(data) = data {
        error["data"] = data;
    }
    json!({"jsonrpc": "2.0", "id": id, "error": error}).to_string()
}

/// What a line is answered with. Nothing, if it wants no answer.
pub fn answer(role: &mut dyn Role, line: &str) -> Option<String> {
    match serde_json::from_str::<Json>(line) {
        // The version of 2025-03-26 can have several in one line.
        Ok(Json::Array(all)) if !all.is_empty() => {
            let all: Vec<String> = all.iter().filter_map(|r| one(role, r)).collect();
            (!all.is_empty()).then(|| format!("[{}]", all.join(",")))
        }
        Ok(request) => one(role, &request),
        Err(_) => Some(fault(&Json::Null, BROKEN, "this is no JSON", None)),
    }
}

fn one(role: &mut dyn Role, request: &Json) -> Option<String> {
    let id = request.get("id").filter(|i| i.is_string() || i.is_number());
    let Some(method) = request.get("method").and_then(Json::as_str) else {
        // An answer to something: nothing was asked here.
        let answers = request.get("result").is_some() || request.get("error").is_some();
        let text = "there is no method in it";
        return (!answers).then(|| fault(id.unwrap_or(&Json::Null), NO_REQUEST, text, None));
    };
    let id = id?;
    let none = json!({});
    let params = request.get("params").unwrap_or(&none);
    let version = params.pointer("/_meta").and_then(|m| m.get(VERSION));
    if let Some(version) = version.filter(|v| *v != NEWEST) {
        let data = json!({"supported": [NEWEST], "requested": version});
        let text = "this version is not known";
        return Some(fault(id, OTHER_VERSION, text, Some(data)));
    }
    let server = json!({"name": "lohko", "title": "Lohko", "version": env!("CARGO_PKG_VERSION")});
    let can = json!({"tools": {}});
    let mut result = match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Json::as_str);
            let version = OLDER.into_iter().find(|v| Some(*v) == asked);
            json!({
                "protocolVersion": version.unwrap_or(OLDER[0]),
                "capabilities": can,
                "serverInfo": server,
                "instructions": role.about(),
            })
        }
        "server/discover" => json!({
            "supportedVersions": [NEWEST],
            "capabilities": can,
            "instructions": role.about(),
            "ttlMs": 3_600_000,
            "cacheScope": "private",
        }),
        "ping" => json!({}),
        "tools/list" => json!({
            "tools": role.list(),
            "ttlMs": 3_600_000,
            "cacheScope": "private",
        }),
        "tools/call" => {
            let name = params.get("name").and_then(Json::as_str).unwrap_or("");
            let with = params.get("arguments").unwrap_or(&none);
            let Some(done) = role.call(name, with) else {
                return Some(fault(id, WRONG, "there is no such tool", None));
            };
            let (told, wrong) = match done {
                Ok(told) => (told, false),
                Err(text) => (text.into(), true),
            };
            let mut content = vec![json!({"type": "text", "text": told.text})];
            for png in told.pictures {
                let data = BASE64_STANDARD.encode(png);
                content.push(json!({"type": "image", "data": data, "mimeType": "image/png"}));
            }
            let mut result = json!({"content": content, "isError": wrong});
            // Beside the text, where nothing that somebody writes or is called can look like it.
            let owner = role.owner_lines();
            if !owner.is_empty() {
                result["_meta"] = json!({OWNER: owner});
            }
            result
        }
        _ => return Some(fault(id, NO_METHOD, "there is no such method", None)),
    };
    if version.is_some() || method == "server/discover" {
        result["resultType"] = "complete".into();
        result["_meta"]["io.modelcontextprotocol/serverInfo"] = server;
    }
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string())
}
