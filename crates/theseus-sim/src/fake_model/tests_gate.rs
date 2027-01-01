//! A scripted step held at a gate: a test acts while the call is out, then lets it answer.

use std::time::Duration;

use serde_json::json;

use super::{FakeModel, Rule, Serving};

/// The answer is not sent while the gate is shut, `<gate>.up` says the call is held, and opening
/// the gate sends it.
#[test]
fn a_gated_step_answers_only_once_its_gate_opens() {
    let dir = tempfile::tempdir().unwrap();
    let gate = dir.path().join("go");
    let rules: Vec<Rule> = serde_json::from_value(json!([
        {"when": "gated", "steps": [{"text": "through the gate", "gate": gate}]}
    ]))
    .unwrap();
    let fake = FakeModel::start_rules_with("127.0.0.1:0", rules, Serving::default()).unwrap();
    let addr = fake.addr;
    let (tx, rx) = std::sync::mpsc::channel();
    let client = std::thread::spawn(move || {
        use std::io::{Read, Write};
        let body = json!({"stream": false, "tools": [{"name": "Read"}],
            "messages": [{"role": "user", "content": "gated"}]})
        .to_string();
        let mut s = std::net::TcpStream::connect(addr).unwrap();
        write!(
            s,
            "POST /v1/messages HTTP/1.1\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        tx.send(out).unwrap();
    });
    assert!(
        rx.recv_timeout(Duration::from_millis(300)).is_err(),
        "answered with the gate shut"
    );
    assert!(dir.path().join("go.up").exists(), "the held call says so");
    std::fs::write(&gate, "").unwrap();
    let out = rx.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(out.contains("through the gate"), "{out}");
    client.join().unwrap();
}
