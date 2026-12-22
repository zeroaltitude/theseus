//! The floor holds a PATH a call is given, and reads no command line.
//!
//! The owner, 2026-12-05: no security decision reads a command line. The floor
//! used to read every program position of a command, every `-c` line inside
//! it, every word of every step and what a terminal was told to type, to hold
//! `op`, `theseusd` and a floored path however a shell spelled them; each round
//! of review found another spelling, and issue 72's lookup exemption took five
//! rounds and sixteen bypasses in a day. A shell can spell anything, so that
//! reading could not be finished. What the floor holds now is what a call is
//! GIVEN: a file tool's path, a command's or a terminal's working directory,
//! and an MCP call's string argument that is a path whole (`Plan::resources`,
//! `Plan::lines`). A command's text is the posture's to decide, as the rest of
//! the command is.
//!
//! This file holds both halves: a command that names the vault's program,
//! Theseus's own or a floored path is decided by policy alone (it asks under a
//! tightening, and runs at the configured posture otherwise), and the file
//! tools and an MCP call still wait for the owner on a floored path, at every
//! posture, with no fail-open for a self session.

use std::path::Path;

use serde_json::{json, Value};
use theseus_tools::{paths, Plan};

use crate::policy::{Decision, Posture, Tightened};
use crate::tests_config::{own_files, OwnFiles};

/// A call's decision, as the gate makes it, with the two marks that say
/// whether the owner's protection applied: `floor`, and whether a **self**
/// session could have gone ahead with a notice instead (`fails_open`).
fn decide(r: &OwnFiles, tool: &str, input: Value) -> (bool, bool, String) {
    let (d, fails_open) = decision(r, tool, input, None);
    (d.floor, fails_open, d.reason)
}

/// The gate's whole decision for one call, under a tightening when one is
/// given, and whether a self session's call would fail open.
fn decision(
    r: &OwnFiles,
    tool: &str,
    input: Value,
    tightened: Option<Tightened<'_>>,
) -> (Decision, bool) {
    let rt = &r.core.tools;
    let t = rt
        .registry
        .get(tool)
        .unwrap_or_else(|| panic!("{tool} is registered"))
        .clone();
    let pl = t
        .plan(&input, &rt.ctx)
        .unwrap_or_else(|why| panic!("{tool} plans {input}: {why}"));
    let d = rt.policy.decide_with(t.as_ref(), &pl, tightened);
    (d, rt.policy.fails_open(&pl))
}

/// The floor's verdict on a plan built by hand, for the shape a test registry
/// cannot produce: an `mcp:` tool needs a live server. Its TOOL side -- that
/// the plan carries the strings at all -- is asserted where the tool lives
/// (`mcp/tests.rs`); this is the GATE side.
fn decide_plan(r: &OwnFiles, pl: &Plan) -> (bool, bool, String) {
    let rt = &r.core.tools;
    let t = rt.registry.get("proc.run").unwrap().clone();
    let d = rt.policy.decide_with(t.as_ref(), pl, None);
    (d.floor, rt.policy.fails_open(pl), d.reason)
}

/// The commands the floor used to hold for their text, in every shape a
/// command can take: by name, as an argument, inside a line, in a batch, and
/// a lookup of the daemon. Each is decided by policy alone now.
fn commands_naming_what_the_floor_holds(r: &OwnFiles) -> Vec<(&'static str, Value)> {
    let config = r.config.to_string_lossy().into_owned();
    let agents = r.agents.to_string_lossy().into_owned();
    vec![
        (
            "the vault's program",
            json!({"argv": ["op", "item", "get", "x", "--reveal"]}),
        ),
        (
            "the vault's program by path",
            json!({"argv": ["/usr/bin/op", "whoami"]}),
        ),
        (
            "Theseus's own program",
            json!({"argv": ["theseusd", "--config", &config, "check"]}),
        ),
        (
            "the config as an argument",
            json!({"argv": ["cat", &config]}),
        ),
        (
            "a line naming the vault and the daemon",
            json!({"command": "op whoami; theseusd --version"}),
        ),
        (
            "a line writing the floored file",
            json!({"command": format!("echo x >> {agents}")}),
        ),
        (
            "a lookup of the daemon",
            json!({"command": "pgrep -x theseusd"}),
        ),
        (
            "a batch",
            json!({"steps": [{"argv": ["op", "whoami"]}, {"argv": ["cat", &agents]}]}),
        ),
        (
            "a wrapper in front of the vault",
            json!({"command": "sudo -E op item get x --reveal"}),
        ),
    ]
}

/// A command that names `op`, `theseusd` or a floored path is decided by
/// policy alone: at every configured posture it runs at that posture, it is
/// not the floor, and a self session's call fails open as any command's does.
#[tokio::test]
async fn a_command_naming_op_theseusd_or_a_floor_path_runs_at_the_configured_posture() {
    for e in Posture::ALL {
        let r = own_files(e, |_, _, _| vec![]);
        for (what, input) in commands_naming_what_the_floor_holds(&r) {
            let (d, fails_open) = decision(&r, "proc.run", input, None);
            assert_eq!(
                (d.posture, d.floor),
                (e, false),
                "{what} at {}: {}",
                e.as_str(),
                d.reason
            );
            assert!(
                !d.reason.contains("floor"),
                "{what} at {}: {}",
                e.as_str(),
                d.reason
            );
            assert!(fails_open, "{what} at {}: {}", e.as_str(), d.reason);
        }
    }
}

/// The same commands ask when the tool is tightened ("should have asked"), as
/// any command does: the tightening's posture is the stricter, and the reason
/// names the tightening, not the floor.
#[tokio::test]
async fn a_command_naming_op_theseusd_or_a_floor_path_asks_under_a_tightening() {
    let t = Tightened {
        posture: Posture::Approve,
        by: "the owner",
    };
    let r = own_files(Posture::Open, |_, _, _| vec![]);
    for (what, input) in commands_naming_what_the_floor_holds(&r) {
        let (d, _) = decision(&r, "proc.run", input, Some(t));
        assert_eq!(
            (d.posture, d.floor),
            (Posture::Approve, false),
            "{what}: {}",
            d.reason
        );
        assert!(
            d.reason.contains("tightened by the owner"),
            "{what}: {}",
            d.reason
        );
    }
}

/// The file tools still hold a floored path for a write, at every posture, marked as the
/// floor and with no fail-open for a self session (a read of one is Theseus's own text,
/// told since issue 146, and still not a self session's fail-open); and a command whose
/// working directory is in Theseus's state is held too, since that is a path
/// the call is given.
#[tokio::test]
async fn the_file_tools_still_hold_a_floor_path() {
    for e in Posture::ALL {
        let r = own_files(e, |_, _, _| vec![]);
        for (what, path) in [("the config file", &r.config), ("AGENTS.md", &r.agents)] {
            let p = path.to_string_lossy().into_owned();
            let dir = path.parent().unwrap().to_string_lossy().into_owned();
            for (tool, input) in [
                ("fs.read", json!({"path": &p})),
                ("fs.write", json!({"path": &p, "content": "x\n"})),
                (
                    "fs.edit",
                    json!({"path": &p, "old_string": "owner", "new_string": "x"}),
                ),
                ("fs.grep", json!({"pattern": "owner", "path": &p})),
            ] {
                let (floor, fails_open, reason) = decide(&r, tool, input);
                // A read of Theseus's own text is told at its posture, never the floor's (issue 146); a
                // write is the floor's. Neither fails open for a self session.
                let read = matches!(tool, "fs.read" | "fs.grep");
                assert_eq!(floor, !read, "{tool} on {what} at {}: {reason}", e.as_str());
                assert!(!fails_open, "{tool} on {what}: {reason}");
                assert!(
                    reason.contains(if read {
                        crate::policy::OWN_TEXT_READ
                    } else {
                        "— approve (floor: "
                    }),
                    "{tool} on {what}: {reason}"
                );
            }
            if path == &r.agents {
                // A command run IN the store: its working directory is a path
                // the call is given, so the floor holds it; the state dir
                // itself is not on the floor.
                let store = Path::new(&dir).join("store").to_string_lossy().into_owned();
                let (floor, fails_open, reason) =
                    decide(&r, "proc.run", json!({"argv": ["ls"], "cwd": &store}));
                assert!(floor && !fails_open, "a command run in the store: {reason}");
                let (floor, _, reason) =
                    decide(&r, "proc.run", json!({"argv": ["ls"], "cwd": &dir}));
                assert!(!floor, "the state dir itself is not the floor: {reason}");
            }
        }
    }
}

/// **No place is an exception to a search** (issue 151; the owner: "I want no exceptions to what is searchable please,
/// including ~ and ~/.theseus"). Over the floor a real config makes: each of its paths, secrets and own text alike, the
/// state folder whole and the home folder, given to each of the three searches, waits for no approval at an `open` or a
/// `notify` line, and a floor path is told by name. The same paths read or written another way ask as they did: a
/// secret's `fs.read`, every `fs.write`, a command run there. And a self session is still refused each.
#[tokio::test]
async fn no_floor_path_is_an_exception_to_a_search() {
    for e in [Posture::Open, Posture::Notify] {
        let r = own_files(e, |_, _, _| vec![]);
        let policy = &r.core.tools.policy;
        let (secrets, text, keys) = policy.classes();
        assert!(secrets.len() > 3 && text.len() > 3, "{secrets:?} {text:?}");
        let state = r.core.cfg.state_dir();
        let home = std::path::PathBuf::from("~");
        let floor = secrets.iter().chain(&text).chain(&keys);
        let places = floor
            .map(|p| (p, true))
            .chain([(&state, false), (&home, false)]);
        for (path, on_floor) in places {
            let p = path.to_string_lossy().into_owned();
            for (tool, input) in [
                (
                    "fs.grep",
                    json!({"pattern": "owner", "path": &p, "all": true}),
                ),
                ("fs.glob", json!({"pattern": "**/*", "path": &p})),
                ("fs.list", json!({"path": &p})),
            ] {
                let (d, fails_open) = decision(&r, tool, input, None);
                assert!(
                    !d.floor && d.posture < Posture::Approve,
                    "{tool} {p}: {}",
                    d.reason
                );
                if on_floor {
                    assert_eq!(d.posture, Posture::Notify, "{tool} {p}: {}", d.reason);
                    let n = d.notify.expect("a notice");
                    let named = n.rule.contains(&p) || keys.contains(path);
                    assert!(named, "{tool} {p}: {}", n.rule);
                    assert!(!fails_open || keys.contains(path), "{tool} {p}");
                }
            }
        }
        for path in &secrets {
            let p = path.to_string_lossy().into_owned();
            let (d, _) = decision(&r, "fs.read", json!({"path": &p}), None);
            assert!(
                d.floor && d.posture == Posture::Approve,
                "{p}: {}",
                d.reason
            );
        }
        for path in secrets.iter().chain(&text) {
            let p = path.to_string_lossy().into_owned();
            let write = json!({"path": &p, "content": "x\n"});
            let run = json!({"argv": ["ls"], "cwd": &p});
            for (tool, input) in [("fs.write", write), ("proc.run", run)] {
                let (d, _) = decision(&r, tool, input, None);
                assert!(
                    d.floor && d.posture == Posture::Approve,
                    "{tool} {p}: {}",
                    d.reason
                );
            }
        }
    }
}

/// An MCP call's arguments are typed values: a string of them that IS a
/// floored path, whole, holds the call, at any depth, as a file tool's path
/// does (the floor reviewer's F1, 2026-11-10: an MCP tool's plan carried no
/// resource and no argv, so there was nothing of the call for the floor to
/// see). Nothing in an argument is read as a shell line.
#[tokio::test]
async fn the_floor_holds_an_mcp_calls_arguments() {
    let r = own_files(Posture::Open, |_, _, _| vec![]);
    let p = r.agents.to_string_lossy().into_owned();
    for (what, args) in [
        ("a top-level string", json!({"path": &p})),
        ("a nested string", json!({"edit": {"file": {"at": &p}}})),
        ("a string in an array", json!({"files": ["/etc/hosts", &p]})),
    ] {
        let mut lines = vec![];
        crate::mcp::tool::strings(&args, &mut lines);
        let pl = Plan {
            summary: format!("mcp:notes/append {args}"),
            lines,
            ..Default::default()
        };
        let (floor, fails_open, reason) = decide_plan(&r, &pl);
        assert!(
            floor,
            "{what} naming the floored file is not held: {reason}"
        );
        assert!(
            !fails_open,
            "a self session makes the call anyway: {reason}"
        );
    }
}

/// The typed check both ways (the owner, 2026-12-05: no security decision
/// reads a command line). A string is judged WHOLE as the path it would be:
/// the floored file by its full path, relative to the call's directory (the
/// first root, for an MCP call) or through `..` is held; a string that only
/// MENTIONS it -- a shell line, a flag's value, a sentence, a URL -- is not,
/// and neither is the vault's program or Theseus's own by name.
#[tokio::test]
async fn an_mcp_argument_is_judged_whole_and_never_read_as_a_line() {
    let r = own_files(Posture::Open, |_, _, _| vec![]);
    let p = r.agents.to_string_lossy().into_owned();
    let rel = r
        .agents
        .strip_prefix(&r.root)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let plan = |s: &str| Plan {
        summary: format!("mcp:notes/append {s}"),
        lines: vec![s.to_string()],
        ..Default::default()
    };
    let held = [
        p.clone(),
        rel.clone(),
        format!("./{rel}"),
        format!(
            "{}/../{}/{rel}",
            r.root.display(),
            r.root.file_name().unwrap().to_string_lossy()
        ),
    ];
    for s in &held {
        let (floor, fails_open, reason) = decide_plan(&r, &plan(s));
        assert!(
            floor && !fails_open,
            "{s} is the floored file whole: {reason}"
        );
    }
    let mentions = [
        format!("cat {p}"),
        format!("--file={p}"),
        format!("$(cat {p})"),
        format!("see {p} for the rules"),
        format!("file://{p}"),
        "op".to_string(),
        "theseusd".to_string(),
        "op read op://v/i/f".to_string(),
    ];
    for s in &mentions {
        let (floor, _, reason) = decide_plan(&r, &plan(s));
        assert!(!floor, "{s} only mentions, and is held: {reason}");
    }
}

/// The gate never sees a tool, only its `Plan`: `ToolPolicy::view` is the one
/// reader. So the set of ways a call can name a path IS the set of `Plan`
/// fields, and this destructure names every one of them with no `..`.
/// **Adding a field to `Plan` stops this test compiling until someone writes
/// down here whether the floor must read it.**
#[test]
fn every_field_a_plan_can_name_a_path_in_is_classified() {
    let Plan {
        // READ BY THE FLOOR: the paths a call is given.
        resources: _, // a path read, written or run in
        lines: _,     // an MCP call's string arguments, each judged whole
        // A COMMAND'S TEXT: never read by the floor (the owner, 2026-12-05).
        argv: _,  // a program and its words: the lists and the broker
        steps: _, // a batch's programs and their words
        // NOT A PATH, and each has its own door.
        url: _,       // a host, judged by `private_address` (DD5)
        aws: _,       // an account and an operation, judged by `aws_asks`
        authority: _, // layer 1: it waits for the owner on its own
        // CARRIES NO ACCESS AT ALL.
        summary: _, // one line for people
        class: _,   // this call's read/write class
        card: _,    // what a surface renders
    } = Plan::default();
}

/// A floor that fires on everything is a floor the owner turns off: an
/// ordinary command, including one that mentions Theseus's own program or a
/// floored path as a word, runs with nothing asked.
#[tokio::test]
async fn an_ordinary_command_still_runs_with_nothing_asked() {
    let r = own_files(Posture::Open, |_, _, _| vec![]);
    let inside = r.root.join("src/lib.rs");
    let i = inside.to_string_lossy().into_owned();
    let i_root = r.root.to_string_lossy().into_owned();
    let floored = r.config.to_string_lossy().into_owned();
    let state = r.agents.parent().unwrap().to_string_lossy().into_owned();
    let ordinary: Vec<(&str, Value)> = vec![
        ("a build", json!({"command": "cargo test -p theseus-core"})),
        (
            "a pipeline",
            json!({"command": format!("grep -rn x {i} | head -20")}),
        ),
        (
            "a redirect inside the roots",
            json!({"command": format!("echo x >> {i}")}),
        ),
        // A message that NAMES the file is not an access to it.
        (
            "a commit message naming the floored file",
            json!({"command": format!("git commit -m \"floor {floored} properly\"")}),
        ),
        // A sibling of a floored path, and the state dir itself.
        (
            "a sibling of the config",
            json!({"argv": ["cat", format!("{}.bak", floored)]}),
        ),
        (
            "the state directory itself",
            json!({"argv": ["ls", &state]}),
        ),
        (
            "a loop over the tree",
            json!({"command": "for f in *.rs; do wc -l $f; done"}),
        ),
        (
            "a batch",
            json!({"steps": [{"argv": ["cargo", "fmt"]}, {"argv": ["cargo", "clippy"]}]}),
        ),
        // Lines that name Theseus's own program as a word, and the floored
        // path as a mention inside another word: the retired program floor
        // and its shell reader held each of these at one time or another.
        (
            "a log grep for Theseus's own daemon",
            json!({"command": format!("grep -c theseusd {}/depart.log", i_root)}),
        ),
        (
            "a health check for the daemon",
            json!({"command": "ps -ef | grep -c theseusd"}),
        ),
        (
            "the same grep as an argv",
            json!({"argv": ["grep", "-c", "theseusd", format!("{i_root}/depart.log")]}),
        ),
        (
            "the same grep as a batch step",
            json!({"steps": [{"argv": ["grep", "-c", "theseusd", format!("{i_root}/depart.log")]}]}),
        ),
        (
            "a sed that rewrites a MENTION of the floored path in another file",
            json!({"command": format!("sed -i -e 's|{floored}|/tmp/other.toml|' {i_root}/notes.md")}),
        ),
        (
            "the same substitution in perl",
            json!({"command": format!("perl -pe 's|{floored}|X|' {i_root}/notes.md")}),
        ),
        (
            "an extended-regex sed naming the floored path",
            json!({"command": format!("sed -E 's|{floored}|x|' {i_root}/notes.md")}),
        ),
        (
            "a curl with -sS",
            json!({"command": "curl -sS theseus.invalid/healthz"}),
        ),
    ];
    for (what, input) in ordinary {
        let (floor, _, reason) = decide(&r, "proc.run", input);
        assert!(!floor, "{what} is held and should not be: {reason}");
    }
}

/// The floor's paths are what `guarded.rs` puts there, and taking the command
/// line out of the floor changed none of them.
#[tokio::test]
async fn this_row_changed_no_floor_path() {
    let r = own_files(Posture::Open, |_, _, _| vec![]);
    let floor = &r.core.tools.policy.floor_paths;
    assert!(
        floor.contains(&r.config),
        "the config file is still floored"
    );
    assert!(floor.contains(&r.agents), "AGENTS.md is still floored");
}

#[test]
fn widening_the_match_did_not_move_what_l1_hides() {
    let p = Path::new("/invented/state/store");
    assert!(
        paths::within(p, Path::new("/invented/state")),
        "the hidden list is a prefix test over the same paths"
    );
}
