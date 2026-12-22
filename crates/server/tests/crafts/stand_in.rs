//! A stand-in for a craft's command-line program (plan 061), for trying agents' work inside documents without a
//! real one: `fileflop --samplecraft mcp`, only in builds for working on Fileflop (tests, `cargo build`). It
//! speaks the same lines of JSON, on a text file, and has tools for each way a run can end. The tests put a
//! small script named `samplecraft-cli` in a folder of their own that starts it.

use serde_json::{json, Value};
use std::io::{BufRead, Write};

fn tool(name: &str, about: &str, properties: Value) -> Value {
    json!({ "name": name, "description": about, "inputSchema": { "type": "object", "properties": properties, "additionalProperties": false } })
}

fn tools() -> Value {
    let text = json!({ "type": "string" });
    json!([
        tool("open", "Opens a file.", json!({ "path": text })),
        tool("save", "Saves to a file.", json!({ "path": text })),
        tool("import_file", "Puts another file in.", json!({ "path": text })),
        tool("added_later", "A tool nobody has looked at yet.", json!({})),
        tool("read_text", "The text of the document.", json!({ "doc": { "type": "integer" } })),
        tool("report", "What this program was started with.", json!({})),
        tool("picture", "Pictures.", json!({ "count": { "type": "integer" } })),
        tool("go_to", "Goes to a line.", json!({ "line": text })),
        tool("hang", "Never answers.", json!({})),
        tool("flood", "Says far too much.", json!({})),
        tool("add_text", "Adds text at the end.", json!({ "text": text, "style": text, "path": text })),
        tool("fail", "Changes the document and then fails.", json!({})),
        tool("spoil", "Saves nothing from now on.", json!({})),
        tool("run", "Runs a command.", json!({ "command": text, "params": { "type": "object" } })),
        tool("list_commands", "The commands.", json!({})),
    ])
}

/// Speaks until its input ends.
pub fn speak() {
    let (mut text, mut spoilt) = (String::new(), false);
    let mut out = std::io::stdout();
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(q) = serde_json::from_str::<Value>(&line) else { continue };
        let Some(id) = q.get("id") else { continue };
        let answer = match q["method"].as_str().unwrap_or_default() {
            "initialize" => json!({ "protocolVersion": "2025-06-18", "capabilities": { "tools": {} }, "serverInfo": { "name": "samplecraft", "version": "0" } }),
            "tools/list" => json!({ "tools": tools() }),
            _ => {
                let args = &q["params"]["arguments"];
                let given = |name: &str| args[name].as_str().unwrap_or_default().to_string();
                let mut content = Vec::new();
                let mut failed = false;
                let said = match q["params"]["name"].as_str().unwrap_or_default() {
                    "open" => match std::fs::read_to_string(given("path")) {
                        Ok(t) => {
                            text = t;
                            "opened".to_string()
                        }
                        Err(e) => {
                            failed = true;
                            format!("{} can't be opened: {e}", given("path"))
                        }
                    },
                    "save" => {
                        let _ = std::fs::write(given("path"), if spoilt { "" } else { &text });
                        "saved".into()
                    }
                    "read_text" => text.clone(),
                    "report" => {
                        let env: Vec<String> = std::env::vars().map(|(k, v)| format!("{k}={v}")).collect();
                        let args: Vec<String> = std::env::args().skip(1).collect();
                        json!({ "env": env, "args": args, "in": std::env::current_dir().unwrap_or_default() }).to_string()
                    }
                    "picture" => {
                        for _ in 0..args["count"].as_u64().unwrap_or(1) {
                            content.push(json!({ "type": "image", "data": "iVBORw0KGgo=", "mimeType": "image/png" }));
                        }
                        "pictures".into()
                    }
                    "go_to" => "there".into(),
                    "hang" => loop {
                        std::thread::sleep(std::time::Duration::from_secs(1));
                    },
                    "flood" => {
                        let line = vec![b'x'; 1_000_000];
                        for _ in 0..100 {
                            if out.write_all(&line).and_then(|_| out.write_all(b"\n")).is_err() {
                                return;
                            }
                        }
                        "that was all".into()
                    }
                    "add_text" => {
                        text.push_str(&given("text"));
                        "added".into()
                    }
                    "fail" => {
                        text.push_str("HALF DONE");
                        failed = true;
                        "That can't be done.".into()
                    }
                    "spoil" => {
                        spoilt = true;
                        "spoilt".into()
                    }
                    "list_commands" => json!([
                        { "id": "text.upper", "label": "Capitals", "params": "{}" },
                        { "id": "text.count", "label": "Count", "params": "{}" },
                        { "id": "file.open", "label": "Open", "params": "{path: string}" },
                    ])
                    .to_string(),
                    "run" => match given("command").as_str() {
                        "text.upper" => {
                            text = text.to_uppercase();
                            "done".into()
                        }
                        _ => text.len().to_string(),
                    },
                    other => {
                        failed = true;
                        format!("There is no tool {other}.")
                    }
                };
                content.insert(0, json!({ "type": "text", "text": said }));
                json!({ "content": content, "isError": failed })
            }
        };
        let _ = writeln!(out, "{}", json!({ "jsonrpc": "2.0", "id": id, "result": answer }));
        let _ = out.flush();
    }
}
