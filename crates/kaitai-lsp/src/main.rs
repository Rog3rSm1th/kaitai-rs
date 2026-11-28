//! `kaitai-lsp`: a language server for `.ksy` specs (stdio, JSON-RPC).
//!
//! - diagnostics: the kaitai-rs compiler's errors and warnings, on each change;
//! - hover: documentation of keys (`size-eos`, `repeat`…) and types (`u4be`…);
//! - completion: keys and types.
//!
//! Imports are looked up next to the file, then in the directories given as
//! `initializationOptions.importPaths`.

mod docs;

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;

use serde_json::{json, Value};

struct Server {
    docs: HashMap<String, String>,
    import_paths: Vec<PathBuf>,
    out: std::io::Stdout,
}

fn main() {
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
            "textDocument/completion" => completion(),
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
        let Some(line) = text.lines().nth(line as usize) else { return Value::Null };
        match word_at(line, col as usize).and_then(docs::describe) {
            Some(doc) => json!({"contents": {"kind": "markdown", "value": doc}}),
            None => Value::Null,
        }
    }
}

fn completion() -> Value {
    let keys = docs::KEYS.iter().map(|(k, d)| json!({"label": k, "kind": 10, "detail": d}));
    let types = docs::TYPES.iter().map(|(t, d)| json!({"label": t, "kind": 7, "detail": d}));
    Value::Array(keys.chain(types).collect())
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
    PathBuf::from(String::from_utf8_lossy(&out).into_owned())
}

/// The identifier (`a-z`, digits, `_`, `-`) around a column.
fn word_at(line: &str, col: usize) -> Option<&str> {
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let col = line.char_indices().nth(col).map_or(line.len(), |(i, _)| i);
    let start = line[..col].rfind(|c| !is_word(c)).map_or(0, |i| i + 1);
    let end = line[col..].find(|c| !is_word(c)).map_or(line.len(), |i| col + i);
    (start < end).then(|| &line[start..end])
}

/// Where a message is about: `at line N column M` (YAML errors), else the
/// first `` `name` `` it quotes that is declared in the spec (`id: name`,
/// `name:`), else the type path (`file::type`), else the top.
fn locate(text: &str, msg: &str) -> (usize, usize) {
    if let Some(rest) = msg.split("at line ").nth(1) {
        let mut nums = rest.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty());
        if let (Some(l), Some(c)) = (nums.next(), nums.next()) {
            if let (Ok(l), Ok(c)) = (l.parse::<usize>(), c.parse::<usize>()) {
                return (l.saturating_sub(1), c.saturating_sub(1));
            }
        }
    }
    let quoted = msg.split('`').skip(1).step_by(2);
    let label = msg.split(':').next().unwrap_or("");
    let path_names = label.split("::").skip(1).collect::<Vec<_>>();
    for name in quoted.chain(path_names.into_iter().rev()) {
        for (i, line) in text.lines().enumerate() {
            let t = line.trim_start().trim_start_matches("- ").trim();
            let declared = t.strip_prefix("id:").map(str::trim) == Some(name)
                || t.strip_suffix(':') == Some(name)
                || t.starts_with(&format!("{name}:"));
            if declared {
                return (i, line.len() - line.trim_start().len());
            }
        }
    }
    (0, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(uri_path("file:///a/b%20c.ksy"), PathBuf::from("/a/b c.ksy"));
        assert_eq!(word_at("    type: u4be", 11), Some("u4be"));
        assert_eq!(word_at("  - id: size-eos", 9), Some("size-eos"));
        let spec = "meta:\n  id: t\nseq:\n  - id: a\n    type: u4\n";
        assert_eq!(locate(spec, "t: seq[0] `a`: `u4` has no endianness"), (3, 2));
        assert_eq!(locate(spec, "invalid YAML: x at line 2 column 5"), (1, 4));
        assert_eq!(locate(spec, "nothing to point at"), (0, 0));
    }
}
