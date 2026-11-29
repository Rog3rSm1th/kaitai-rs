//! Talks to the `kaitai-lsp` binary like an editor.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};

use serde_json::{json, Value};

struct Client {
    child: std::process::Child,
    out: BufReader<std::process::ChildStdout>,
}

impl Client {
    fn start() -> Client {
        let mut child = Command::new(env!("CARGO_BIN_EXE_kaitai-lsp"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("start kaitai-lsp");
        let out = BufReader::new(child.stdout.take().unwrap());
        Client { child, out }
    }

    fn send(&mut self, msg: Value) {
        let body = msg.to_string();
        let stdin = self.child.stdin.as_mut().unwrap();
        write!(stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        stdin.flush().unwrap();
    }

    fn recv(&mut self) -> Value {
        let mut len = 0;
        loop {
            let mut line = String::new();
            self.out.read_line(&mut line).unwrap();
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            if let Some(v) = line.strip_prefix("Content-Length:") {
                len = v.trim().parse().unwrap();
            }
        }
        let mut body = vec![0; len];
        self.out.read_exact(&mut body).unwrap();
        serde_json::from_slice(&body).unwrap()
    }
}

#[test]
fn diagnostics_hover_completion() {
    let mut c = Client::start();
    c.send(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}));
    assert_eq!(c.recv()["result"]["capabilities"]["hoverProvider"], true);
    c.send(json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}));

    // A field without endianness: an error on its line.
    let uri = "file:///tmp/kaitai-lsp-test/t.ksy";
    let text = "meta:\n  id: t\nseq:\n  - id: len\n    type: u4\n";
    c.send(json!({"jsonrpc": "2.0", "method": "textDocument/didOpen",
        "params": {"textDocument": {"uri": uri, "languageId": "yaml", "version": 1, "text": text}}}));
    let d = c.recv();
    assert_eq!(d["method"], "textDocument/publishDiagnostics");
    let diag = &d["params"]["diagnostics"][0];
    assert_eq!((diag["severity"].as_u64(), diag["range"]["start"]["line"].as_u64()), (Some(1), Some(3)), "{d}");
    assert!(diag["message"].as_str().unwrap().contains("endianness"));

    // Fixed, with a style warning on line 4.
    let fixed = "meta:\n  id: t\n  endian: le\nseq:\n  - id: name\n    type: str\n    size: 4\n    encoding: ascii\n";
    c.send(json!({"jsonrpc": "2.0", "method": "textDocument/didChange",
        "params": {"textDocument": {"uri": uri, "version": 2}, "contentChanges": [{"text": fixed}]}}));
    let d = c.recv();
    let diags = d["params"]["diagnostics"].as_array().unwrap();
    assert_eq!(diags.len(), 1, "{d}");
    assert_eq!((diags[0]["severity"].as_u64(), diags[0]["range"]["start"]["line"].as_u64()), (Some(2), Some(4)));

    c.send(json!({"jsonrpc": "2.0", "id": 2, "method": "textDocument/hover",
        "params": {"textDocument": {"uri": uri}, "position": {"line": 6, "character": 5}}}));
    assert!(c.recv()["result"]["contents"]["value"].as_str().unwrap().contains("Size in bytes"));
    c.send(json!({"jsonrpc": "2.0", "id": 3, "method": "textDocument/completion",
        "params": {"textDocument": {"uri": uri}, "position": {"line": 0, "character": 0}}}));
    let items = c.recv()["result"].clone();
    let labels: Vec<_> = items.as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap()).collect();
    assert_eq!(labels, ["meta", "doc", "doc-ref", "seq", "instances", "types", "enums", "params"]);
    c.send(json!({"jsonrpc": "2.0", "id": 4, "method": "workspace/symbol", "params": {}}));
    assert_eq!(c.recv()["error"]["code"], -32601);

    c.send(json!({"jsonrpc": "2.0", "id": 5, "method": "shutdown"}));
    assert_eq!(c.recv()["result"], Value::Null);
    c.send(json!({"jsonrpc": "2.0", "method": "exit"}));
    assert!(c.child.wait().unwrap().success());
}
