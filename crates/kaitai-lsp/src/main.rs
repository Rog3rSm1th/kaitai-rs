//! `kaitai-lsp`: a language server for `.ksy` specs (stdio, JSON-RPC).
//!
//! - diagnostics: the kaitai-rs compiler's errors and warnings, on each change;
//! - hover: documentation of keys (`size-eos`, `repeat`…) and types (`u4be`…);
//! - completion: keys and types.
//!
//! Imports are looked up next to the file, then in the directories given as
//! `initializationOptions.importPaths`.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;

use kaitai_lsp::{complete, hover, locate, Kind};
use serde_json::{json, Value};

struct Server {
    docs: HashMap<String, String>,
    import_paths: Vec<PathBuf>,
    out: std::io::Stdout,
}

fn main() {
    kaitai_codegen::build::large_stack(run);
}

fn run() {
    match std::env::args().nth(1).as_deref() {
        Some("-V" | "--version") => return println!("kaitai-lsp {}", env!("CARGO_PKG_VERSION")),
        Some("-h" | "--help") => {
            return println!("kaitai-lsp: a language server for .ksy specs (JSON-RPC on stdin and stdout)")
        }
        _ => {}
    }
    let mut server = Server { docs: HashMap::new(), import_paths: Vec::new(), out: std::io::stdout() };
    let mut input = std::io::stdin().lock();
    while let Some(msg) = read_message(&mut input) {
        if !server.handle(msg) {
            break;
        }
    }
}

/// One `Content-Length`-framed message.
fn read_message(input: &mut impl BufRead) -> Option<Value> {
    let mut len = None;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(v) = line.strip_prefix("Content-Length:") {
            len = v.trim().parse().ok();
        }
    }
    let mut body = vec![0; len?];
    input.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

impl Server {
    fn send(&mut self, msg: Value) {
        let body = msg.to_string();
        let _ = write!(self.out, "Content-Length: {}\r\n\r\n{body}", body.len());
        let _ = self.out.flush();
    }

    /// Handles a message; false to stop.
    fn handle(&mut self, msg: Value) -> bool {
        let id = msg.get("id").cloned();
        let method = msg["method"].as_str().unwrap_or("");
        let params = &msg["params"];
        let result = match method {
            "initialize" => {
                if let Some(paths) = params["initializationOptions"]["importPaths"].as_array() {
                    self.import_paths = paths.iter().filter_map(Value::as_str).map(PathBuf::from).collect();
                }
                json!({
                    "capabilities": {
                        "textDocumentSync": 1,
                        "hoverProvider": true,
                        "completionProvider": { "triggerCharacters": [" "] }
                    },
                    "serverInfo": { "name": "kaitai-lsp", "version": env!("CARGO_PKG_VERSION") }
                })
            }
            "textDocument/didOpen" => {
                let doc = &params["textDocument"];
                self.update(doc["uri"].as_str().unwrap_or(""), doc["text"].as_str().unwrap_or(""));
                return true;
            }
            "textDocument/didChange" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
                if let Some(text) =
                    params["contentChanges"].as_array().and_then(|c| c.last()).and_then(|c| c["text"].as_str())
                {
                    self.update(uri, text);
                }
                return true;
            }
            "textDocument/didClose" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("").to_string();
                self.docs.remove(&uri);
                self.send(json!({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics",
                    "params": {"uri": uri, "diagnostics": []}}));
                return true;
            }
            "textDocument/hover" => self.hover(params),
            "textDocument/completion" => self.completion(params),
            "shutdown" => Value::Null,
            "exit" => return false,
            _ if id.is_none() => return true, // other notifications
            _ => {
                self.send(json!({"jsonrpc": "2.0", "id": id,
                    "error": {"code": -32601, "message": format!("unsupported method {method}")}}));
                return true;
            }
        };
        if id.is_some() {
            self.send(json!({"jsonrpc": "2.0", "id": id, "result": result}));
        }
        true
    }

    fn update(&mut self, uri: &str, text: &str) {
        self.docs.insert(uri.to_string(), text.to_string());
        let diagnostics = self.diagnose(uri, text);
        self.send(json!({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics",
            "params": {"uri": uri, "diagnostics": diagnostics}}));
    }

    /// The compiler's errors and warnings, placed on the line they are about.
    fn diagnose(&self, uri: &str, text: &str) -> Vec<Value> {
        let path = uri_path(uri);
        let opts = kaitai_codegen::Options { import_paths: self.import_paths.clone(), ..Default::default() };
        let (errors, warnings) = match kaitai_codegen::compile_str_at(text, &path, &opts) {
            Ok(out) => (Vec::new(), out.warnings),
            Err(e) => (vec![e.0], Vec::new()),
        };
        let diag = |msg: &str, severity: u8| {
            let (line, col) = locate(text, msg);
            let len = text.lines().nth(line).map_or(0, |l| l.chars().count());
            json!({
                "range": {"start": {"line": line, "character": col}, "end": {"line": line, "character": len.max(col)}},
                "severity": severity,
                "source": "kaitai-rs",
                "message": msg,
            })
        };
        errors.iter().map(|e| diag(e, 1)).chain(warnings.iter().map(|w| diag(w, 2))).collect()
    }

    fn hover(&self, params: &Value) -> Value {
        let text =
            self.docs.get(params["textDocument"]["uri"].as_str().unwrap_or("")).map(String::as_str).unwrap_or("");
        let (line, col) =
            (params["position"]["line"].as_u64().unwrap_or(0), params["position"]["character"].as_u64().unwrap_or(0));
        match hover(text, line as usize, col as usize) {
            Some(doc) => json!({"contents": {"kind": "markdown", "value": doc}}),
            None => Value::Null,
        }
    }

    fn completion(&self, params: &Value) -> Value {
        let text =
            self.docs.get(params["textDocument"]["uri"].as_str().unwrap_or("")).map(String::as_str).unwrap_or("");
        let (line, col) =
            (params["position"]["line"].as_u64().unwrap_or(0), params["position"]["character"].as_u64().unwrap_or(0));
        let items = complete(text, line as usize, col as usize).items;
        Value::Array(
            items
                .iter()
                .map(|i| {
                    let kind = match i.kind {
                        Kind::Key => 10,
                        Kind::Type => 7,
                        Kind::Value => 12,
                    };
                    json!({"label": i.label, "kind": kind, "detail": i.detail})
                })
                .collect(),
        )
    }
}

/// `file:///a/b%20c.ksy` -> `/a/b c.ksy`.
fn uri_path(uri: &str) -> PathBuf {
    let raw = uri.strip_prefix("file://").unwrap_or(uri);
    let mut out = Vec::new();
    let b = raw.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&raw[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    let path = String::from_utf8_lossy(&out).into_owned();
    // `file:///C:/a` is `C:/a`.
    match path.as_bytes() {
        [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => PathBuf::from(&path[1..]),
        _ => PathBuf::from(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(uri_path("file:///a/b%20c.ksy"), PathBuf::from("/a/b c.ksy"));
        assert_eq!(uri_path("file:///C%3A/a.ksy"), PathBuf::from("C:/a.ksy"));
    }
}
