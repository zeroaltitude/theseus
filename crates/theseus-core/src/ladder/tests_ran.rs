//! The `ran` record's pieces (issue 103): a call's digest masks what may be a secret, scrubs every vault value
//! and is cut; an outcome is said in a word or two; a line names the calls the asked words match first, then
//! the ones that change something, and counts the rest.

use serde_json::json;

use super::ran::{
    self, line, mask, mask_argv, matches, outcome, Ran, RanLine, DIGEST_CHARS, SECRET,
};
use crate::node::{Body, Node, ResultStatus};
use crate::scrub::Scrubber;

fn none() -> Scrubber {
    Scrubber::with_values(Vec::new())
}

/// Every spelling of a secret a command line is likely to carry is masked; a branch, a commit id, a path's
/// name and plain words are not.
#[test]
fn a_command_lines_secrets_are_masked_and_its_names_kept() {
    let cases = [
        ("git push origin feature/tide", "git push origin feature/tide"),
        (
            "git push https://x-access-token:ghs_InventedInventedInvented01@forge.example/a/b.git main",
            "git push https://[secret]@forge.example/a/b.git main",
        ),
        ("curl -H Authorization: Bearer abcdef123456", "curl -H Authorization: Bearer [secret]"),
        ("tool --token abcdefgh --verbose", "tool --token [secret] --verbose"),
        ("tool --api-key=abcdefgh", "tool --api-key=[secret]"),
        ("GH_TOKEN=abcdefgh gh pr list", "GH_TOKEN=[secret] gh pr list"),
        ("echo sk-InventedInvented0123456789", &format!("echo {SECRET}")),
        ("git show 8a149482e370c292cf39c20fd52eb519a0dcd827", "git show 8a149482e370c292cf39c20fd52eb519a0dcd827"),
        ("git -C /home/someone/projects/worktrees/tide push", "git -C \u{2026}/tide push"),
        ("cat src/main.rs", "cat src/main.rs"),
        ("PASSWORD= ls", "PASSWORD= ls"),
    ];
    for (raw, want) in cases {
        assert_eq!(mask(raw), want, "{raw}");
    }
}

/// A value the vault gave is scrubbed out of a digest even where no shape rule would see it, and a long
/// digest is cut.
#[test]
fn a_digest_is_scrubbed_of_vault_values_and_cut() {
    let s = Scrubber::with_values(vec![("plainvaultvalue".into(), "deploy_key".into())]);
    let d = ran::digest(
        "proc.run",
        &json!({"argv": ["deploy", "plainvaultvalue"]}),
        None,
        &s,
    );
    assert!(!d.contains("plainvaultvalue"), "{d}");
    assert!(d.contains("redacted"), "{d}");
    let long = "x ".repeat(100);
    let d = ran::digest("proc.run", &json!({"argv": [long]}), None, &none());
    assert!(d.chars().count() <= DIGEST_CHARS + 1, "{d}");
    assert!(d.ends_with('\u{2026}'), "{d}");
}

/// A program's argv (its steps joined), else the gate's plan, else the input's first values.
#[test]
fn a_digest_reads_the_argv_then_the_plan_then_the_input() {
    let s = none();
    let steps = json!({"steps": [{"argv": ["cargo", "fmt"]}, {"argv": ["cargo", "test"]}]});
    assert_eq!(
        ran::digest("proc.run", &steps, None, &s),
        "cargo fmt && cargo test"
    );
    let write = json!({"path": "/tmp/notes/today.md", "content": "words"});
    assert_eq!(
        ran::digest("fs.write", &write, Some("write /tmp/notes/today.md"), &s),
        "write \u{2026}/today.md"
    );
    assert_eq!(
        ran::digest("fs.write", &write, None, &s),
        "\u{2026}/today.md words"
    );
    assert_eq!(
        ran::digest("x.y", &json!({"query": "tides"}), None, &s),
        "tides"
    );
}

fn result(status: ResultStatus, is_error: bool, meta: serde_json::Value) -> Body {
    serde_json::from_value(json!({
        "kind": "tool_result", "tool_use_id": "t", "tool": "proc.run", "status": status,
        "is_error": is_error, "content": "", "meta": meta,
    }))
    .unwrap()
}

#[test]
fn an_outcome_is_an_exit_code_or_how_the_call_ended() {
    let o = |s, e, m| outcome(&result(s, e, m)).unwrap();
    assert_eq!(o(ResultStatus::Ok, false, json!({"exit_code": 0})), "ok");
    assert_eq!(
        o(ResultStatus::Ok, false, json!({"exit_code": 1})),
        "exit 1"
    );
    assert_eq!(o(ResultStatus::Error, true, json!({})), "failed");
    assert_eq!(o(ResultStatus::Ok, false, json!({})), "ok");
    assert_eq!(o(ResultStatus::Declined, false, json!({})), "declined");
    assert_eq!(
        o(ResultStatus::Background, false, json!({})),
        "running as a job"
    );
}

fn call(tool: &str, digest: &str, read: bool) -> Ran {
    Ran {
        tool_use_id: digest.into(),
        tool: tool.into(),
        digest: digest.into(),
        outcome: "ok".into(),
        read,
    }
}

/// The asked words' calls first, then the changes, then the reads, shown in the order they ran.
#[test]
fn a_line_names_the_matching_calls_then_the_changes_and_counts_the_rest() {
    let r = RanLine {
        turn_id: "t".into(),
        session_id: "s".into(),
        calls: vec![
            call("fs.read", "read a", true),
            call("proc.run", "git push origin tide", false),
            call("fs.read", "read b", true),
            call("fs.write", "write c", false),
            call("look.theseus", "ledger", true),
        ],
        more: 2,
        at_ms: 1,
    };
    let l = line(&r, 2, &[]);
    assert_eq!(
        l,
        "proc.run `git push origin tide`: ok; fs.write `write c`: ok; 5 more calls"
    );
    let l = line(&r, 2, &["LEDGER".into()]);
    assert!(
        l.starts_with("proc.run `git push origin tide`: ok; look.theseus `ledger`: ok"),
        "{l}"
    );
    assert!(matches(&r, &["push".into(), "tide".into()]));
    assert!(!matches(&r, &["push".into(), "main".into()]));
    assert!(!matches(&r, &[]));
}

fn node(turn: &str, body: Body) -> Node {
    Node::tool_call("ses_t", Some(turn), Some(0), body)
}

/// Calls are matched to their results by id; a call with none says so; another turn's nodes are not read;
/// a turn with no call has no record.
#[test]
fn a_turns_calls_are_read_from_its_own_nodes() {
    let call = |id: &str, argv: serde_json::Value| -> Body {
        serde_json::from_value(json!({
            "kind": "tool_call", "tool_use_id": id, "tool": "proc.run", "wire_name": "proc_run",
            "input": {"argv": argv}, "assistant_node": "m",
        }))
        .unwrap()
    };
    let mut done = result(ResultStatus::Ok, false, json!({"exit_code": 0}));
    if let Body::ToolResult { tool_use_id, .. } = &mut done {
        *tool_use_id = "a".into();
    }
    let nodes = [
        node("t1", call("a", json!(["make"]))),
        node("t1", done),
        node("t1", call("b", json!(["make", "install"]))),
        node("t2", call("c", json!(["rm", "x"]))),
    ];
    let r = ran::of_nodes(("t1", "ses_t"), nodes.iter(), &none(), &|_| false).unwrap();
    let got: Vec<(&str, &str)> = r
        .calls
        .iter()
        .map(|c| (c.digest.as_str(), c.outcome.as_str()))
        .collect();
    assert_eq!(got, [("make", "ok"), ("make install", "no result")]);
    assert!(ran::of_nodes(("t3", "ses_t"), nodes.iter(), &none(), &|_| false).is_none());
}

fn argv(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

/// Review r1's B2: a vault value is scrubbed on the whole argument before anything else (a passphrase of several
/// words, or one with doubled blanks, is still matched whole); the argument after a secret flag is hidden whole,
/// blanks and all, known or not; the short flags that take a secret are known; a field named like a secret is
/// hidden.
#[test]
fn a_secret_argument_is_hidden_whole_and_vault_values_are_matched_before_masking() {
    let phrase = "correct horse battery staple";
    let known = Scrubber::with_values(vec![(phrase.into(), "deploy_pass".into())]);
    let d = mask_argv(&argv(&["deploy", "--password", phrase]), &known);
    assert_eq!(d, format!("deploy --password {SECRET}"));
    let d = mask_argv(&argv(&["deploy", "--password", phrase]), &none());
    assert_eq!(d, format!("deploy --password {SECRET}"));
    let d = mask_argv(&argv(&["deploy", &format!("--password={phrase}")]), &none());
    assert_eq!(d, format!("deploy --password={SECRET}"));
    let spaced = "two  blanks  inside";
    let s = Scrubber::with_values(vec![(spaced.into(), "odd".into())]);
    let d = mask_argv(&argv(&["sh", "-c", &format!("echo {spaced} | tool")]), &s);
    assert!(!d.contains("blanks") && d.contains("redacted"), "{d}");
    for (args, want) in [
        (
            vec!["redis-cli", "-a", "demoPass12", "PING"],
            format!("redis-cli -a {SECRET} PING"),
        ),
        (
            vec!["sshpass", "-p", "demoPass12", "ssh", "host"],
            format!("sshpass -p {SECRET} ssh host"),
        ),
        (
            vec!["curl", "-u", "ann:demoPass12", "https://x.example"],
            format!("curl -u ann:{SECRET} https://x.example"),
        ),
        (
            vec!["docker", "login", "-u", "ann", "-p", "demoPass12"],
            format!("docker login -u ann -p {SECRET}"),
        ),
        (
            vec!["mysql", "-pdemoPass12", "db"],
            format!("mysql -p{SECRET} db"),
        ),
        (
            vec!["env", "DB_PASSWORD=demo pass", "run"],
            format!("env DB_PASSWORD={SECRET} run"),
        ),
        (
            vec!["mkdir", "-p", "out/dir"],
            "mkdir -p out/dir".to_string(),
        ),
        (
            vec!["git", "push", "origin", "feature/tide"],
            "git push origin feature/tide".to_string(),
        ),
    ] {
        assert_eq!(mask_argv(&argv(&args), &none()), want, "{args:?}");
    }
    let d = ran::digest(
        "x.y",
        &json!({"password": "demo pass", "name": "tide"}),
        None,
        &none(),
    );
    assert_eq!(d, format!("tide {SECRET}"));
}

/// Review r2: a credential attached to its flag is hidden as when it is separate (`curl --user=ann:pw`,
/// `curl -uann:pw`, `redis-cli -apw`); a vault value split across arguments is hidden, every argument that
/// holds part of it, and a digest cut through where it was keeps none of it.
#[test]
fn an_attached_credential_and_a_vault_value_split_across_arguments_are_hidden() {
    for (args, want) in [
        (
            vec!["curl", "--user=ann:demoPass12", "https://x.example"],
            format!("curl --user=ann:{SECRET} https://x.example"),
        ),
        (
            vec!["curl", "-uann:demoPass12", "https://x.example"],
            format!("curl -uann:{SECRET} https://x.example"),
        ),
        (
            vec!["redis-cli", "-ademoPass12", "PING"],
            format!("redis-cli -a{SECRET} PING"),
        ),
        (
            vec!["sshpass", "-pdemoPass12", "ssh", "host"],
            format!("sshpass -p{SECRET} ssh host"),
        ),
        (
            vec!["git", "-C", "repo", "status"],
            "git -C repo status".to_string(),
        ),
        (
            vec!["curl", "--url=https://x.example"],
            "curl --url=https://x.example".to_string(),
        ),
    ] {
        assert_eq!(mask_argv(&argv(&args), &none()), want, "{args:?}");
    }
    let phrase = "correct horse battery staple";
    let known = Scrubber::with_values(vec![(phrase.into(), "deploy_pass".into())]);
    let d = mask_argv(
        &argv(&["printf", "%s %s", "correct horse", "battery staple"]),
        &known,
    );
    assert_eq!(d, format!("printf %s %s {SECRET} {SECRET}"), "{d}");
    let long = format!("{}%s %s", "x".repeat(DIGEST_CHARS - 20));
    let input = json!({"argv": ["printf", long, "correct horse", "battery staple"]});
    let d = ran::digest("proc.run", &input, None, &known);
    for word in ["correct", "horse", "battery", "staple"] {
        assert!(!d.contains(word), "{d}");
    }
}
