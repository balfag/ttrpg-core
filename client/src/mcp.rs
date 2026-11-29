//! MCP server for AI agents that write game systems: `ttrpg-core.exe mcp`.
//!
//! Speaks the Model Context Protocol over stdio (newline-delimited JSON-RPC
//! 2.0). Tools read and write package files inside `data/systems/` only, and
//! run the same checks, formulas, actions and tests as the app.

use std::io::{BufRead, Write};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::{Value as Json, json};

use crate::system::dice::{RandomDice, ScriptedDice};
use crate::system::engine::{self, Values};
use crate::system::package::{self, MANIFEST, Package, Problem, TESTS, Value};
use crate::system::template;

/// The authoring guide, also published in the repository.
pub const GUIDE: &str = include_str!("../../docs/systems/authoring.md");

const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];
const MAX_FILE: usize = 256 * 1024;

const INSTRUCTIONS: &str = "TTRPG CORE game-system authoring. Call get_guide first: it \
describes the package format (system.toml, scripts/main.luau, tests/*.luau) and the Luau API. \
Work in a loop: write files, check_system, run_tests, fix. Packages live in the app's \
data/systems folder; use read_file/write_file to edit them.";

/// Serves MCP on stdin/stdout until stdin closes.
pub fn serve(systems: &Path) -> Result<()> {
    template::install_example_if_empty(systems)?;
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line.context("read stdin")?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = handle_line(systems, &line) {
            writeln!(stdout, "{reply}").context("write stdout")?;
            stdout.flush().context("flush stdout")?;
        }
    }
    Ok(())
}

/// Answers one JSON-RPC message; notifications get no answer.
pub fn handle_line(systems: &Path, line: &str) -> Option<Json> {
    let msg: Json = match serde_json::from_str(line) {
        Ok(m) => m,
        Err(e) => return Some(rpc_error(Json::Null, -32700, &format!("parse error: {e}"))),
    };
    let id = msg.get("id").cloned()?;
    let method = msg.get("method").and_then(Json::as_str).unwrap_or_default();
    let params = msg.get("params").cloned().unwrap_or(Json::Null);
    let result = match method {
        "initialize" => Ok(initialize(&params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => Ok(call_tool(systems, &params)),
        "resources/list" => Ok(json!({ "resources": [{
            "uri": "ttrpg-core://guide",
            "name": "Game system authoring guide",
            "mimeType": "text/markdown",
        }]})),
        "resources/read" => match params.get("uri").and_then(Json::as_str) {
            Some("ttrpg-core://guide") => Ok(json!({ "contents": [{
                "uri": "ttrpg-core://guide",
                "mimeType": "text/markdown",
                "text": GUIDE,
            }]})),
            _ => Err((-32602, "unknown resource".to_owned())),
        },
        other => Err((-32601, format!("method not found: {other}"))),
    };
    Some(match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => rpc_error(id, code, &message),
    })
}

fn rpc_error(id: Json, code: i64, message: &str) -> Json {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn initialize(params: &Json) -> Json {
    let asked = params
        .get("protocolVersion")
        .and_then(Json::as_str)
        .unwrap_or_default();
    let version = PROTOCOL_VERSIONS
        .iter()
        .find(|v| **v == asked)
        .copied()
        .unwrap_or(PROTOCOL_VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": {}, "resources": {} },
        "serverInfo": { "name": "ttrpg-core", "version": env!("CARGO_PKG_VERSION") },
        "instructions": INSTRUCTIONS,
    })
}

fn tools() -> Json {
    let system =
        json!({ "type": "string", "description": "Package id, the folder name in data/systems" });
    let values = json!({
        "type": "object",
        "description": "Field values by field id (numbers, text, booleans); missing fields take their defaults",
        "additionalProperties": { "type": ["number", "string", "boolean"] },
    });
    json!([
        {
            "name": "get_guide",
            "description": "The authoring guide: package format, Luau API for actions and tests, rules and a worked example. Read it before writing a system.",
            "inputSchema": { "type": "object", "properties": {} },
        },
        {
            "name": "list_systems",
            "description": "Installed game systems with their id, name, version, folder and number of problems.",
            "inputSchema": { "type": "object", "properties": {} },
        },
        {
            "name": "create_system",
            "description": "Creates a new package from the example system, ready to edit. Returns its folder and files.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Lowercase letters, digits, - and _, starting with a letter" },
                    "name": { "type": "string", "description": "Name shown to people" },
                },
                "required": ["id", "name"],
            },
        },
        {
            "name": "read_file",
            "description": "Reads a file of a package, e.g. system.toml, scripts/main.luau, tests/basic.luau. With no path, lists the package's files.",
            "inputSchema": {
                "type": "object",
                "properties": { "system": system, "path": { "type": "string" } },
                "required": ["system"],
            },
        },
        {
            "name": "write_file",
            "description": "Writes system.toml, scripts/main.luau or tests/<name>.luau of a package, replacing the whole file. Run check_system afterwards.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "system": system,
                    "path": { "type": "string" },
                    "content": { "type": "string" },
                },
                "required": ["system", "path", "content"],
            },
        },
        {
            "name": "check_system",
            "description": "Validates a package: manifest structure, references, formulas (on a default character) and that every action has a function. Returns the problems with their files; an empty list means the package is usable.",
            "inputSchema": { "type": "object", "properties": { "system": system }, "required": ["system"] },
        },
        {
            "name": "evaluate_sheet",
            "description": "Computes every field of a character: given values, defaults and formulas.",
            "inputSchema": {
                "type": "object",
                "properties": { "system": system, "values": values },
                "required": ["system"],
            },
        },
        {
            "name": "run_action",
            "description": "Runs an action for a character and returns the chat lines, dice rolled and fields changed. Pass dice to fix the results in order; without them dice are random.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "system": system,
                    "action": { "type": "string" },
                    "values": values,
                    "dice": { "type": "array", "items": { "type": "integer", "minimum": 1 } },
                },
                "required": ["system", "action"],
            },
        },
        {
            "name": "run_tests",
            "description": "Runs every test in the package's tests/*.luau and reports each one.",
            "inputSchema": { "type": "object", "properties": { "system": system }, "required": ["system"] },
        },
    ])
}

fn call_tool(systems: &Path, params: &Json) -> Json {
    let name = params
        .get("name")
        .and_then(Json::as_str)
        .unwrap_or_default();
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    match run_tool(systems, name, &args) {
        Ok(Output::Text(text)) => json!({ "content": [{ "type": "text", "text": text }] }),
        Ok(Output::Json(value)) => json!({
            "content": [{ "type": "text", "text": serde_json::to_string_pretty(&value).unwrap_or_default() }],
            "structuredContent": value,
        }),
        Err(e) => json!({
            "content": [{ "type": "text", "text": format!("{e:#}") }],
            "isError": true,
        }),
    }
}

enum Output {
    Text(String),
    Json(Json),
}

fn run_tool(systems: &Path, name: &str, args: &Json) -> Result<Output> {
    let str_arg = |key: &str| -> Result<String> {
        args.get(key)
            .and_then(Json::as_str)
            .map(str::to_owned)
            .with_context(|| format!("argument {key:?} is required"))
    };
    match name {
        "get_guide" => Ok(Output::Text(GUIDE.to_owned())),
        "list_systems" => {
            let list: Vec<Json> = package::list(systems)
                .into_iter()
                .map(|dir| match Package::load(&dir) {
                    Ok(p) => {
                        let problems = engine::check(p.clone()).1.len();
                        json!({
                            "id": p.manifest.id,
                            "name": p.manifest.name,
                            "version": p.manifest.version,
                            "dir": dir.display().to_string(),
                            "problems": problems,
                        })
                    }
                    Err(problem) => json!({
                        "dir": dir.display().to_string(),
                        "error": problem.to_string(),
                    }),
                })
                .collect();
            Ok(Output::Json(json!({ "systems": list })))
        }
        "create_system" => {
            let dir = template::create(systems, &str_arg("id")?, &str_arg("name")?)?;
            Ok(Output::Json(json!({
                "dir": dir.display().to_string(),
                "files": files(&dir),
            })))
        }
        "read_file" => {
            let dir = package_dir(systems, &str_arg("system")?)?;
            match args.get("path").and_then(Json::as_str) {
                None | Some("") => Ok(Output::Json(json!({ "files": files(&dir) }))),
                Some(path) => {
                    let path = inside(&dir, path)?;
                    Ok(Output::Text(
                        std::fs::read_to_string(&path)
                            .with_context(|| format!("read {}", path.display()))?,
                    ))
                }
            }
        }
        "write_file" => {
            let dir = package_dir(systems, &str_arg("system")?)?;
            let rel = str_arg("path")?;
            let content = str_arg("content")?;
            if !writable(&rel) {
                anyhow::bail!(
                    "only {MANIFEST}, scripts/<name>.luau and {TESTS}/<name>.luau can be written"
                );
            }
            if content.len() > MAX_FILE {
                anyhow::bail!("files are limited to {MAX_FILE} bytes");
            }
            let path = inside(&dir, &rel)?;
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&path, content).with_context(|| format!("write {}", path.display()))?;
            Ok(Output::Text(format!("wrote {rel}; run check_system next")))
        }
        "check_system" => {
            let (_, problems) = load_checked(systems, &str_arg("system")?)?;
            Ok(Output::Json(
                json!({ "ok": problems.is_empty(), "problems": problems }),
            ))
        }
        "evaluate_sheet" => {
            let engine = engine_for(systems, &str_arg("system")?)?;
            let values = values_arg(args)?;
            match engine.evaluate(&values) {
                Ok(sheet) => Ok(Output::Json(json!({ "values": sheet }))),
                Err(problems) => Ok(Output::Json(json!({ "problems": problems }))),
            }
        }
        "run_action" => {
            let engine = engine_for(systems, &str_arg("system")?)?;
            let values = values_arg(args)?;
            let action = str_arg("action")?;
            let outcome = match args.get("dice").and_then(Json::as_array) {
                Some(dice) => {
                    let dice: Vec<u32> = dice
                        .iter()
                        .map(|d| d.as_u64().and_then(|d| u32::try_from(d).ok()))
                        .collect::<Option<_>>()
                        .context("dice are whole numbers from 1")?;
                    engine.run(&action, &values, &mut ScriptedDice::new(dice))
                }
                None => engine.run(&action, &values, &mut RandomDice),
            }
            .map_err(anyhow::Error::msg)?;
            Ok(Output::Json(serde_json::to_value(outcome)?))
        }
        "run_tests" => {
            let engine = engine_for(systems, &str_arg("system")?)?;
            let results = engine.run_tests();
            let failed = results.iter().filter(|r| r.error.is_some()).count();
            Ok(Output::Json(json!({
                "passed": results.len() - failed,
                "failed": failed,
                "tests": results,
            })))
        }
        other => anyhow::bail!("unknown tool {other:?}"),
    }
}

/// Folder of an installed package; the id cannot point outside `systems`.
fn package_dir(systems: &Path, id: &str) -> Result<PathBuf> {
    let simple = !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    let dir = systems.join(id);
    if !simple || !dir.join(MANIFEST).is_file() {
        anyhow::bail!("no system {id:?}; list_systems shows the installed ones");
    }
    Ok(dir)
}

/// `rel` resolved inside `dir`; rejects absolute paths and `..`.
fn inside(dir: &Path, rel: &str) -> Result<PathBuf> {
    let rel = Path::new(rel);
    if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        anyhow::bail!("paths are relative to the package and cannot contain ..");
    }
    Ok(dir.join(rel))
}

fn writable(rel: &str) -> bool {
    let rel = rel.replace('\\', "/");
    if rel == MANIFEST {
        return true;
    }
    let Some((folder, file)) = rel.split_once('/') else {
        return false;
    };
    (folder == "scripts" || folder == TESTS)
        && file.ends_with(".luau")
        && !file.contains('/')
        && file.len() > ".luau".len()
}

fn files(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_owned()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(rel) = path.strip_prefix(dir) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out.sort();
    out
}

fn load_checked(systems: &Path, id: &str) -> Result<(Option<engine::Engine>, Vec<Problem>)> {
    let dir = package_dir(systems, id)?;
    Ok(match Package::load(&dir) {
        Ok(p) => engine::check(p),
        Err(problem) => (None, vec![problem]),
    })
}

fn engine_for(systems: &Path, id: &str) -> Result<engine::Engine> {
    let (engine, problems) = load_checked(systems, id)?;
    engine.with_context(|| {
        let list: Vec<String> = problems.iter().map(ToString::to_string).collect();
        format!(
            "the package does not load; fix these first:\n{}",
            list.join("\n")
        )
    })
}

fn values_arg(args: &Json) -> Result<Values> {
    match args.get("values") {
        None | Some(Json::Null) => Ok(Values::new()),
        Some(v) => serde_json::from_value::<std::collections::BTreeMap<String, Value>>(v.clone())
            .context("values: an object of numbers, strings and booleans"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(systems: &Path, id: u32, method: &str, params: Json) -> Json {
        let line = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        handle_line(systems, &line.to_string()).expect("a request gets an answer")
    }

    fn tool(systems: &Path, name: &str, arguments: Json) -> Json {
        call(
            systems,
            1,
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        )["result"]
            .clone()
    }

    #[test]
    fn an_agent_can_build_and_test_a_system() {
        let root = std::env::temp_dir().join(format!("ttrpg-core-mcp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let init = call(
            &root,
            0,
            "initialize",
            json!({ "protocolVersion": "2025-03-26" }),
        );
        assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
        assert!(
            handle_line(
                &root,
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#
            )
            .is_none()
        );
        let names: Vec<String> = call(&root, 1, "tools/list", json!({}))["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect();
        assert!(names.contains(&"run_tests".to_owned()));

        let created = tool(
            &root,
            "create_system",
            json!({ "id": "duel", "name": "Дуэль" }),
        );
        assert!(created.get("isError").is_none(), "{created}");
        assert_eq!(
            tool(&root, "check_system", json!({ "system": "duel" }))["structuredContent"]["ok"],
            true
        );

        let manifest = tool(
            &root,
            "read_file",
            json!({ "system": "duel", "path": "system.toml" }),
        );
        let text = manifest["content"][0]["text"].as_str().unwrap();
        let broken = text.replace("10 + body * 2", "10 + bodyy * 2");
        tool(
            &root,
            "write_file",
            json!({ "system": "duel", "path": "system.toml", "content": broken }),
        );
        let check = tool(&root, "check_system", json!({ "system": "duel" }));
        assert_eq!(check["structuredContent"]["ok"], false);
        assert!(
            check["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("bodyy")
        );

        tool(
            &root,
            "write_file",
            json!({ "system": "duel", "path": "system.toml", "content": text }),
        );
        let sheet = tool(
            &root,
            "evaluate_sheet",
            json!({ "system": "duel", "values": { "body": 4 } }),
        );
        assert_eq!(sheet["structuredContent"]["values"]["hp_max"], 18.0);
        let out = tool(
            &root,
            "run_action",
            json!({ "system": "duel", "action": "attack", "values": { "name": "Ия" }, "dice": [20, 6] }),
        );
        assert_eq!(
            out["structuredContent"]["say"][0],
            "Ия бьёт: попадание 22, урон 8"
        );
        let tests = tool(&root, "run_tests", json!({ "system": "duel" }));
        assert_eq!(tests["structuredContent"]["failed"], 0);

        for (path, content) in [
            ("../escape.toml", "x"),
            ("scripts/x.txt", "x"),
            ("/abs.luau", "x"),
        ] {
            let r = tool(
                &root,
                "write_file",
                json!({ "system": "duel", "path": path, "content": content }),
            );
            assert_eq!(r["isError"], true, "{path}");
        }
        let r = tool(
            &root,
            "read_file",
            json!({ "system": "../duel", "path": "system.toml" }),
        );
        assert_eq!(r["isError"], true);

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn writable_paths() {
        assert!(writable("system.toml"));
        assert!(writable("scripts/main.luau"));
        assert!(writable("tests\\combat.luau"));
        assert!(!writable("tests/a/b.luau"));
        assert!(!writable("scripts/.luau"));
        assert!(!writable("README.md"));
    }
}
