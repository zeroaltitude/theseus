//! The tool gate's own tests: the decision for each posture, the floor's
//! match, the code-cluster wrapper class, the grants, and the FAST budget of
//! a millisecond a call.
//!
//! Moved out of `policy.rs` by theseus-st2wz. That file held 1,196 lines of
//! tests and sat 33 lines under its 2,550-line ceiling in
//! `scripts/long-files.txt`; its own ceiling note named this move as the
//! right fix, under the owner's answer 6 of 2026-11-10, "move the tests
//! please". The module path is unchanged (`crate::policy::tests`).

use super::*;
use serde_json::{json, Value};
use theseus_tools::{Resource, Retry, ToolClass, ToolCtx};

/// A typed argument reaches the gate unexpanded (no shell), so the floor
/// reads a leading `~` as a shell would have, as `shellexpand::tilde` did,
/// and leaves `$HOME` as written: the relative path a program would open
/// (review 2's consideration 5).
#[test]
fn a_path_argument_reads_its_tilde_and_not_its_variables() {
    let Ok(home) = std::env::var("HOME") else {
        return;
    };
    let cwd = Path::new("/invented/work");
    let args: Vec<PathBuf> = ["~/x.txt", "$HOME/y.txt"]
        .iter()
        .filter_map(|a| typed_path(a, cwd))
        .collect();
    let at: Vec<&Path> = args.iter().map(PathBuf::as_path).collect();
    assert_eq!(
        at,
        [
            paths::canonical_best_effort(&Path::new(&home).join("x.txt")).as_path(),
            paths::canonical_best_effort(&cwd.join("$HOME/y.txt")).as_path(),
        ]
    );
}

/// A typed argument is a path WHOLE or none (the owner, 2026-12-05: no
/// security decision reads a command line): a flag's value is not split off,
/// no word of a line is read on its own, and a bare name is a path relative to
/// the call's directory, as a server given it would open it. A string that
/// cannot name a file is no path at all.
#[test]
fn a_typed_argument_is_judged_whole() {
    let cwd = Path::new("/invented/work");
    let whole = |s: &str| typed_path(s, cwd);
    for s in ["--file=/invented/state/store", "cat /invented/state/store"] {
        assert_eq!(
            whole(s),
            Some(paths::canonical_best_effort(&cwd.join(s))),
            "{s} is one relative path, never the path inside it"
        );
    }
    assert_eq!(
        whole("notes.md"),
        Some(paths::canonical_best_effort(&cwd.join("notes.md")))
    );
    assert_eq!(
        whole("/invented/state/store/../store/x"),
        Some(paths::canonical_best_effort(Path::new(
            "/invented/state/store/x"
        )))
    );
    let long = "x".repeat(PATH_MAX + 1);
    for s in ["", "a\0b", long.as_str()] {
        assert_eq!(whole(s), None, "{s:?} names no file");
    }
}

/// A tool by name only: the gate looks at nothing else about it.
struct T(&'static str);
impl Tool for T {
    fn name(&self) -> &'static str {
        self.0
    }
    fn description(&self) -> &'static str {
        ""
    }
    fn input_schema(&self) -> Value {
        json!({})
    }
    fn class(&self) -> ToolClass {
        ToolClass::Run
    }
    fn retry(&self) -> Retry {
        Retry::SafeToRepeat
    }
    fn plan(&self, _: &Value, _: &ToolCtx) -> Result<Plan, String> {
        Ok(Plan::default())
    }
}

fn workspace() -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    (d, root)
}

fn policy(root: &Path, enforcement: Posture) -> ToolPolicy {
    ToolPolicy {
        roots: vec![root.to_path_buf()],
        enforcement,
        tools: BTreeMap::new(),
        mcp: BTreeMap::new(),
        aws: BTreeMap::new(),
        confirmer: "operator".into(),
        floor_paths: vec![root.join("state")],
        own_text: vec![],
        keys: vec![],
        prompt: Default::default(),
        private_addresses: Default::default(),
    }
}

/// The bench profile's policy (theseus-7gir.20): every tool open, no
/// approve lists. A fetch of this machine's page waits for approval under
/// the default, which no one gives in a headless trial (b5's
/// install-windows-3.11), and runs open once `private_addresses` is open;
/// a public host's fetch is open either way, and the floor still asks.
#[test]
fn a_private_address_waits_unless_the_policy_opens_it() {
    let (_d, root) = workspace();
    let bench = |private_addresses| ToolPolicy {
        private_addresses,
        ..policy(&root, Posture::Open)
    };
    let fetch = |url: &str| Plan {
        url: Some(url.into()),
        summary: format!("fetch {url}"),
        ..Default::default()
    };
    let t = T("http.fetch");
    let local = fetch("http://localhost/vnc.html");
    let asked = bench(Default::default()).decide(&t, &local);
    assert_eq!(asked.posture, Posture::Approve, "{}", asked.reason);
    assert!(
        asked.reason.contains("localhost is this machine"),
        "{}",
        asked.reason
    );
    let open = crate::web::net::PrivateAddresses::Open;
    for url in [
        "http://localhost/vnc.html",
        "http://127.0.0.1:6080/vnc.html",
        "http://10.0.0.7/",
        "http://example.com/",
    ] {
        let out = bench(open).decide(&t, &fetch(url));
        assert_eq!(out.posture, Posture::Open, "{url}: {}", out.reason);
    }
    let floor = Plan {
        resources: vec![Resource {
            path: root.join("state/store"),
            access: Access::Read,
        }],
        ..local
    };
    assert!(bench(open).decide(&t, &floor).floor);
}

fn plan(path: PathBuf, access: Access, argv: Option<Vec<&str>>) -> Plan {
    Plan {
        resources: vec![Resource { path, access }],
        argv: argv.map(|v| v.into_iter().map(String::from).collect()),
        url: None,
        summary: "the call".into(),
        ..Default::default()
    }
}

#[test]
fn each_posture_runs_notifies_or_waits_on_a_plain_call() {
    let (_d, root) = workspace();
    assert_eq!(
        Posture::ALL.map(Posture::as_str),
        ["open", "notify", "approve"],
        "three postures, and none refuses"
    );
    // No class axis: a read, a write, and a command all take the posture.
    for (tool, pl) in [
        (
            "proc.run",
            plan(root.clone(), Access::Exec, Some(vec!["cargo", "test"])),
        ),
        ("fs.write", plan(root.join("a.rs"), Access::Write, None)),
        ("fs.read", plan(root.join("a.rs"), Access::Read, None)),
    ] {
        let t = T(tool);
        let out = policy(&root, Posture::Open).decide(&t, &pl);
        assert_eq!(out.posture, Posture::Open);
        assert!(out.notify.is_none() && !out.floor);
        assert_eq!(out.reason, format!("{tool} — open (enforcement = open)"));

        let out = policy(&root, Posture::Notify).decide(&t, &pl);
        assert_eq!(out.posture, Posture::Notify);
        assert_eq!(
            out.notify,
            Some(Notice {
                kind: "notify".into(),
                setting: "enforcement = notify".into(),
                rule: format!("{tool} — notify (enforcement = notify)"),
            })
        );

        let out = policy(&root, Posture::Approve).decide(&t, &pl);
        assert_eq!(out.posture, Posture::Approve);
        assert!(out.notify.is_none() && !out.floor);
        assert_eq!(
            out.reason,
            format!("the call: {tool} — approve (enforcement = approve)")
        );
    }
}

/// theseus-ewi (the owner, 2026-09-30: one rule for writes outside the
/// roots), widened by theseus-m9fdg (the owner, 2026-10-30 12:04: "That
/// whole system of project folders should work that way generally"): an
/// access outside the roots, a read or a working directory as much as a
/// write, takes the tool's posture, whichever tool makes it, and says
/// where it went. The floor still asks, for every tool and posture.
#[test]
fn an_access_outside_the_roots_takes_the_posture_whichever_tool_makes_it() {
    let (_d, root) = workspace();
    let (_o, outside) = workspace();
    let write = plan(outside.join("scratch/config.toml"), Access::Write, None);
    let script = plan(
        root.clone(),
        Access::Exec,
        Some(vec![
            "bash",
            "-c",
            "mkdir -p /tmp/s && echo x > /tmp/s/config.toml",
        ]),
    );
    for e in Posture::ALL {
        let p = policy(&root, e);
        for (tool, pl) in [("fs.write", &write), ("proc.run", &script)] {
            let out = p.decide(&T(tool), pl);
            // `open` is raised to a notice by what a call reaches outside
            // (the script's cwd is inside, so only the write is).
            let want = if tool == "fs.write" {
                e.max(Posture::Notify)
            } else {
                e
            };
            assert_eq!((out.posture, out.floor), (want, false), "{tool} at {e:?}");
            assert!(
                out.reason.contains(if want == e {
                    "(enforcement = "
                } else {
                    "(outside [tools].roots"
                }),
                "{}",
                out.reason
            );
        }
    }
    // A write to a path that was once on the approve list is now the
    // posture's alone, outside-the-roots label and all: no path waits.
    let listed = policy(&root, Posture::Open);
    let out = listed.decide(
        &T("fs.write"),
        &plan(outside.join("keys/id"), Access::Write, None),
    );
    assert_eq!((out.posture, out.floor), (Posture::Notify, false));
    assert!(
        out.reason.contains("outside [tools].roots"),
        "{}",
        out.reason
    );
    let mut floor = policy(&root, Posture::Open);
    floor.floor_paths.push(outside.join("state"));
    let out = floor.decide(
        &T("fs.write"),
        &plan(outside.join("state/store/0.wal"), Access::Write, None),
    );
    assert_eq!((out.posture, out.floor), (Posture::Approve, true));
}

/// The owner's config shape (theseus-m9fdg): `enforcement = "notify"`
/// with the read tools set to `open` in `[policy.tools]`. A read outside
/// the roots there must still tell the operator, and the label never
/// asks: `open` is raised to `notify` and no further. A rig on default
/// postures cannot see this, which is how it once ran silent.
#[test]
fn an_open_read_tool_outside_the_roots_is_a_notice_not_silence() {
    let (_d, root) = workspace();
    let mut p = policy(&root, Posture::Notify);
    let reads = [
        "fs.read", "fs.list", "fs.glob", "fs.grep", "git.diff", "git.log",
    ];
    for t in reads {
        p.tools.insert(t.into(), Posture::Open);
    }
    let outside = plan("/etc/passwd".into(), Access::Read, None);
    let inside = plan(root.join("src/lib.rs"), Access::Read, None);
    for t in reads {
        let out = p.decide(&T(t), &outside);
        assert_eq!(out.posture, Posture::Notify, "{t}: {}", out.reason);
        assert!(!out.floor, "{t}");
        let notice = out.notify.expect("the notice names the path");
        assert_eq!(notice.setting, "outside [tools].roots", "{t}");
        for text in [&out.reason, &notice.rule] {
            assert!(
                text.contains("read outside your project folder: /etc/passwd (roots: "),
                "{t}: {text}"
            );
            assert!(
                text.contains("the config says [policy.tools]"),
                "{t}: {text}"
            );
        }
        // Inside the roots the override still runs open and silent.
        let out = p.decide(&T(t), &inside);
        assert_eq!(out.posture, Posture::Open, "{t}: {}", out.reason);
        assert!(out.notify.is_none(), "{t}");
    }
    // Never raised past notify, and nothing a path is or is under asks
    // any more: the approve list is retired (theseus-c4i8m), so an open
    // override inside the roots is open, wherever the path sits.
    let out = p.decide(
        &T("fs.read"),
        &plan(root.join("secret/key"), Access::Read, None),
    );
    assert_eq!(out.posture, Posture::Open, "{}", out.reason);
}

/// `decide_with` hands the labels on in `Decision::outside`.
#[test]
fn a_decision_carries_the_labels_of_what_it_reaches_outside_the_roots() {
    let (_d, root) = workspace();
    let (_o, outside) = workspace();
    let p = policy(&root, Posture::Approve);
    let out = p.decide(
        &T("fs.write"),
        &plan(outside.join("scratch/config.toml"), Access::Write, None),
    );
    assert_eq!(out.outside.len(), 1, "{:?}", out.outside);
    assert!(
        out.outside[0].contains("outside your project folder"),
        "{:?}",
        out.outside
    );
    let inside = p.decide(
        &T("fs.write"),
        &plan(root.join("notes.txt"), Access::Write, None),
    );
    assert!(inside.outside.is_empty(), "{:?}", inside.outside);
}

/// What a call reaches outside the roots is named in its decision, as the
/// owner's footer line: `<verb> outside your project folder: <path>
/// (roots: ...)`, in the reason at every posture and in the notice at
/// notify (theseus-m9fdg).
#[test]
fn what_a_call_reaches_outside_the_roots_is_named_in_its_decision() {
    let (_d, root) = workspace();
    let (_o, outside) = workspace();
    let write = plan(outside.join("scratch/config.toml"), Access::Write, None);
    let read = plan(outside.join("notes.txt"), Access::Read, None);
    let ls = plan(outside.clone(), Access::Exec, Some(vec!["ls"]));
    let r = root.display();
    for e in Posture::ALL {
        let p = policy(&root, e);
        for (tool, pl, says) in [
            (
                "fs.read",
                &read,
                format!(
                    "read outside your project folder: {} (roots: {r})",
                    outside.join("notes.txt").display()
                ),
            ),
            (
                "proc.run",
                &ls,
                format!(
                    "ran outside your project folder: {} (roots: {r})",
                    outside.display()
                ),
            ),
            (
                "fs.write",
                &write,
                format!(
                    "wrote outside your project folder: {} (roots: {r})",
                    outside.join("scratch/config.toml").display()
                ),
            ),
        ] {
            let out = p.decide(&T(tool), pl);
            // An `open` enforcement is raised to a notice, never higher.
            let want = e.max(Posture::Notify);
            assert_eq!((out.posture, out.floor), (want, false), "{tool} at {e:?}");
            assert!(out.reason.contains(&says), "{}", out.reason);
            if want == Posture::Notify {
                let notice = out.notify.expect("a notify names the path");
                assert!(notice.rule.contains(&says), "{}", notice.rule);
                let set = if e == Posture::Notify {
                    "enforcement = notify"
                } else {
                    "outside [tools].roots"
                };
                assert_eq!(notice.setting, set);
            }
        }
    }
    // With no roots configured, everything is outside, and says so.
    let mut bare = policy(&root, Posture::Notify);
    bare.roots.clear();
    let out = bare.decide(&T("fs.read"), &read);
    assert_eq!(out.posture, Posture::Notify, "{}", out.reason);
    assert!(
        out.reason
            .contains("(roots: none configured, set [tools].projects_dir)"),
        "{}",
        out.reason
    );
    // A command's argument is not read for the label: the label is for what
    // the call is given (the owner, 2026-12-05: no security decision reads a
    // command line).
    let out = policy(&root, Posture::Notify).decide(
        &T("proc.run"),
        &plan(
            root.clone(),
            Access::Exec,
            Some(vec!["git", "status", "/etc"]),
        ),
    );
    assert_eq!(out.posture, Posture::Notify, "{}", out.reason);
    assert!(
        !out.reason.contains("outside your project folder"),
        "{}",
        out.reason
    );
}

#[test]
fn a_per_tool_override_beats_the_global_posture() {
    let (_d, root) = workspace();
    let mut p = policy(&root, Posture::Notify);
    p.tools.insert("proc.run".into(), Posture::Approve);
    p.tools.insert("fs.read".into(), Posture::Open);
    let run = plan(root.clone(), Access::Exec, Some(vec!["cargo", "test"]));
    let out = p.decide(&T("proc.run"), &run);
    assert_eq!(out.posture, Posture::Approve);
    assert_eq!(
        out.reason,
        "the call: proc.run — approve ([policy.tools] \"proc.run\" = approve)"
    );
    let read = plan(root.join("a.rs"), Access::Read, None);
    let out = p.decide(&T("fs.read"), &read);
    assert_eq!((out.posture, out.notify), (Posture::Open, None));
    assert_eq!(
        p.decide(&T("fs.grep"), &read).posture,
        Posture::Notify,
        "a tool without an override inherits"
    );
    // An override lowers as well as raises.
    p.enforcement = Posture::Approve;
    assert_eq!(p.decide(&T("fs.read"), &read).posture, Posture::Open);
    let write = plan(root.join("a.rs"), Access::Write, None);
    assert_eq!(p.decide(&T("fs.write"), &write).posture, Posture::Approve);
}

/// "Should have asked" (theseus-sgh): a tightening applies after the
/// config's posture, and the stricter one wins. Under a config that
/// already asks, the decision and its reason are the config's. The floor
/// asks with its own reason, and no list of programs stands between a
/// command and the tightening.
#[test]
fn a_tightening_is_the_stricter_posture_and_never_loosens() {
    let (_d, root) = workspace();
    let t = Tightened {
        posture: Posture::Approve,
        by: "discord:zeroaltitude",
    };
    let cmd = |argv: Vec<&str>| plan(root.clone(), Access::Exec, Some(argv));
    let run = cmd(vec!["cargo", "test"]);
    for e in Posture::ALL {
        let p = policy(&root, e);
        let out = p.decide_with(&T("proc.run"), &run, Some(t));
        assert_eq!(out.posture, Posture::Approve, "under {}", e.as_str());
        assert!(out.notify.is_none() && !out.floor);
        let want = if e == Posture::Approve {
            "the call: proc.run — approve (enforcement = approve)".to_string()
        } else {
            format!(
                "the call: proc.run — approve (tightened by discord:zeroaltitude; the config says \
                 enforcement = {})",
                e.as_str()
            )
        };
        assert_eq!(out.reason, want);
        assert_eq!(p.decide(&T("proc.run"), &run).posture, e, "untightened");
        let write = plan(root.join("a.rs"), Access::Write, None);
        assert_eq!(
            p.decide_with(&T("fs.write"), &write, None).posture,
            e,
            "another tool keeps its posture"
        );
        // The vault's program is the tightening's like any command: the floor
        // reads no command line (the owner, 2026-12-05).
        let vault = p.decide_with(&T("proc.run"), &cmd(vec!["op", "read", "x"]), Some(t));
        assert_eq!(
            (vault.posture, vault.floor),
            (Posture::Approve, false),
            "{}",
            vault.reason
        );
        // No list stands between a command and the tightening any more: what
        // the allow list ran open and the notify list named asks as any
        // command does (the owner, 2026-12-05).
        for argv in [vec!["git", "status"], vec!["sudo", "ls"]] {
            let out = p.decide_with(&T("proc.run"), &cmd(argv), Some(t));
            assert_eq!(
                (out.posture, out.floor),
                (Posture::Approve, false),
                "{}",
                out.reason
            );
        }
    }
    // A per-tool override is the config's posture too.
    let mut p = policy(&root, Posture::Notify);
    p.tools.insert("proc.run".into(), Posture::Open);
    let now = p.posture_now("proc.run", Some(t));
    assert_eq!(
        (now.posture, now.config, now.tightened()),
        (Posture::Approve, Posture::Open, true)
    );
    assert_eq!(now.setting, "tightened by discord:zeroaltitude");
    assert_eq!(now.config_setting, "[policy.tools] \"proc.run\" = open");
    // Stricter wins whatever the tightening says: one to notify raises an
    // open tool to a notice, and leaves a tool that asks asking.
    let n = Tightened {
        posture: Posture::Notify,
        by: "sock#1",
    };
    let out = policy(&root, Posture::Open).decide_with(&T("proc.run"), &run, Some(n));
    assert_eq!(out.posture, Posture::Notify);
    assert_eq!(
        out.notify.map(|x| x.setting).as_deref(),
        Some("tightened by sock#1")
    );
    let out = policy(&root, Posture::Approve).decide_with(&T("proc.run"), &run, Some(n));
    assert_eq!(
        out.reason,
        "the call: proc.run — approve (enforcement = approve)"
    );
    assert!(Posture::Open < Posture::Notify && Posture::Notify < Posture::Approve);
    assert_eq!(Posture::parse("notify"), Some(Posture::Notify));
    assert_eq!(Posture::parse("deny"), None);
}

#[test]
fn an_mcp_tool_takes_server_tool_then_server_then_the_global_posture() {
    let (_d, root) = workspace();
    let call = plan(root.clone(), Access::Read, None);
    let at = |p: &ToolPolicy, name: &'static str| {
        let d = p.decide(&T(name), &call);
        (d.posture, d.reason)
    };
    let mut p = policy(&root, Posture::Notify);
    assert_eq!(
        at(&p, "mcp:x/y"),
        (
            Posture::Notify,
            "mcp:x/y — notify (enforcement = notify)".into()
        )
    );
    p.mcp.insert("x".into(), Posture::Approve);
    assert_eq!(
        at(&p, "mcp:x/y"),
        (
            Posture::Approve,
            "the call: mcp:x/y — approve ([policy.mcp] \"x\" = approve)".into()
        )
    );
    p.mcp.insert("x/y".into(), Posture::Open);
    assert_eq!(
        at(&p, "mcp:x/y"),
        (
            Posture::Open,
            "mcp:x/y — open ([policy.mcp] \"x/y\" = open)".into()
        )
    );
    assert_eq!(
        at(&p, "mcp:x/z").0,
        Posture::Approve,
        "the server's other tools take the server's"
    );
    assert_eq!(
        at(&p, "mcp:w/y").0,
        Posture::Notify,
        "another server inherits"
    );
    assert_eq!(
        at(&p, "x/y").0,
        Posture::Notify,
        "only an mcp: name consults [policy.mcp]"
    );
    p.tools.insert("mcp:x/y".into(), Posture::Approve);
    assert_eq!(
        at(&p, "mcp:x/y").0,
        Posture::Approve,
        "[policy.tools] first"
    );
}

#[test]
fn the_floor_asks_at_every_posture_and_is_never_refused_or_silent() {
    let (_d, root) = workspace();
    let store = root.join("state/store/000.wal");
    let store_arg = store.to_string_lossy().into_owned();
    // The token file lives outside the workspace, like the real one in $HOME.
    let token = tempfile::NamedTempFile::new().unwrap();
    let token = token.path().canonicalize().unwrap();
    for e in Posture::ALL {
        let mut p = policy(&root, e);
        p.floor_paths.push(token.clone());
        for (what, tool, pl) in [
            (
                "the store",
                "fs.read",
                plan(store.clone(), Access::Read, None),
            ),
            (
                "the token file",
                "fs.read",
                plan(token.clone(), Access::Read, None),
            ),
            (
                "a command run in the store",
                "proc.run",
                plan(root.join("state/store"), Access::Exec, Some(vec!["ls"])),
            ),
        ] {
            let out = p.decide(&T(tool), &pl);
            assert_eq!(
                out.posture,
                Posture::Approve,
                "the floor asks at {}: {what}",
                e.as_str()
            );
            assert!(out.floor && out.notify.is_none(), "{what}");
            assert!(
                out.reason
                    .starts_with(&format!("the call: {tool} — approve (floor: ")),
                "{}",
                out.reason
            );
        }
    }
    // A command's text is not the floor's: the vault's program, Theseus's own
    // and a path in the store as an argument are the posture's, at every
    // posture (the owner, 2026-12-05).
    for e in Posture::ALL {
        let p = policy(&root, e);
        for argv in [
            vec!["op", "read", "x"],
            vec!["/usr/bin/op", "read", "x"],
            vec!["theseusd", "config"],
            vec!["cat", &store_arg],
            vec!["bash", "-c", "op item get x --reveal; theseusd check"],
        ] {
            let pl = plan(root.clone(), Access::Exec, Some(argv));
            let out = p.decide(&T("proc.run"), &pl);
            assert_eq!((out.posture, out.floor), (e, false), "{}", out.reason);
            assert!(p.fails_open(&pl), "{}", out.reason);
        }
    }
}

/// A self task's own tree (theseus-pw1q.21.9) no longer needs a rule of
/// its own: the approve list that held the state dir is gone (the owner,
/// 2026-11-03 09:01), so the tree, the trees root and the rest of the
/// state dir are the posture's. What stays is the floor, and it stays
/// through a link and through `..`. Planted reverts: each `true` below.
#[test]
fn the_state_dirs_floor_holds_through_a_link_and_a_dotdot_and_the_rest_is_open() {
    let (_d, root) = workspace();
    let state = root.join("state");
    let trees = state.join("self").join("trees");
    let (mine, other) = (trees.join("mine"), trees.join("other"));
    for d in [&mine, &other, &state.join("store")] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(mine.join("a.rs"), "a").unwrap();
    std::fs::write(state.join("notes.txt"), "n").unwrap();
    // A link out of the tree, to the rest of the state dir and to the store.
    std::os::unix::fs::symlink(state.join("notes.txt"), mine.join("to-notes")).unwrap();
    std::os::unix::fs::symlink(state.join("store"), mine.join("to-store")).unwrap();
    let p = ToolPolicy {
        roots: vec![root.clone(), trees.clone()],
        floor_paths: vec![state.join("store")],
        prompt: Default::default(),
        ..policy(&root, Posture::Open)
    };
    let at = |path: PathBuf, access| plan(path, access, None);
    for (tool, access) in [("fs.read", Access::Read), ("fs.write", Access::Write)] {
        let decide = |path: PathBuf| p.decide(&T(tool), &at(path, access));
        // The tree, another task's, the trees dir and the rest of the
        // state dir are the posture's; the store is the floor, by name,
        // through a link, and through `..`.
        for (what, path, floor) in [
            ("its own tree", mine.join("a.rs"), false),
            (
                "a new file in its tree",
                mine.join("new/deeper/b.rs"),
                false,
            ),
            ("another tree", other.join("x"), false),
            ("the trees dir", trees.join("x"), false),
            ("the rest of the state dir", state.join("notes.txt"), false),
            ("a new file in the state dir", state.join("new.txt"), false),
            ("a link to the state dir", mine.join("to-notes"), false),
            ("the store", state.join("store/x"), true),
            ("a link to the store", mine.join("to-store/x"), true),
            ("a .. out to the store", mine.join("../../../store/x"), true),
        ] {
            let out = decide(path);
            let want = match floor {
                true => Posture::Approve,
                false => Posture::Open,
            };
            assert_eq!(out.posture, want, "{tool} {what}: {}", out.reason);
            assert_eq!(out.floor, floor, "{tool} {what}: {}", out.reason);
            // A floor decision says so, and an open one is silent.
            assert_eq!(
                out.reason.contains("(floor: "),
                floor,
                "{tool} {what}: {}",
                out.reason
            );
            assert_eq!(
                out.notify.map(|n| n.kind),
                None,
                "{tool} {what}: {}",
                out.reason
            );
        }
    }
    // And a self session's fail-open reads the same line: the tree and
    // the rest of the state dir open, the store never.
    assert!(
        p.fails_open(&at(mine.join("a.rs"), Access::Write)),
        "its tree"
    );
    assert!(
        p.fails_open(&at(state.join("notes.txt"), Access::Write)),
        "the rest of the state dir"
    );
    assert!(
        !p.fails_open(&at(state.join("store/x"), Access::Read)),
        "the store"
    );
    // Outside the roots the tree is labelled, as any path is, and asks for
    // nothing: the roots are no gate (theseus-m9fdg).
    let outside = ToolPolicy {
        roots: vec![root.join("elsewhere")],
        ..p
    };
    let out = outside.decide(&T("fs.read"), &at(mine.join("a.rs"), Access::Read));
    assert_eq!(out.posture, Posture::Notify, "{}", out.reason);
    assert!(
        out.reason.contains("read outside your project folder: "),
        "{}",
        out.reason
    );
}

/// A self session's soft holds open and its hard ones stay (theseus-cudar).
/// Since 1.0.4 retired the approve lists the soft set is wider: a read or
/// a write of the state dir, a read outside the roots and a once-listed
/// program all fail open. The floor, a private address and a layer-1
/// change still ask. Planted reverts: each `false` below.
#[test]
fn a_self_sessions_soft_holds_fail_open_and_the_hard_ones_stay() {
    let (_d, root) = workspace();
    let state = root.join("state");
    let keys = root.join("keys");
    let p = ToolPolicy {
        floor_paths: vec![state.join("store")],
        prompt: Default::default(),
        ..policy(&root, Posture::Open)
    };
    let outside = tempfile::tempdir().unwrap();
    let outside = outside.path().canonicalize().unwrap();
    let ok = |plan: &Plan| p.fails_open(plan);
    let read = |path: PathBuf| plan(path, Access::Read, None);
    assert!(ok(&read(state.join("self/reports/r.md"))), "a report");
    assert!(ok(&read(state.join("self/gates/g.sh"))), "a gate script");
    assert!(ok(&read(outside.join("x"))), "a read outside the roots");
    assert!(!ok(&read(state.join("store/db"))), "the store is the floor");
    // What the retired approve list used to hold open now opens.
    assert!(ok(&read(keys.join("id"))), "keys are no longer held");
    assert!(
        ok(&plan(state.join("n"), Access::Write, None)),
        "a write to the state dir"
    );
    let run = |cwd: PathBuf, argv: Vec<&str>| plan(cwd, Access::Exec, Some(argv));
    assert!(
        ok(&run(state.clone(), vec!["ls"])),
        "a run in the state dir"
    );
    assert!(
        ok(&run(root.clone(), vec!["sudo", "ls"])),
        "a notify-listed program notices and does not wait"
    );
    assert!(
        ok(&run(
            root.clone(),
            vec!["cat", &keys.join("id").display().to_string()]
        )),
        "a key as an argument"
    );
    assert!(
        ok(&run(root.clone(), vec!["cargo", "test"])),
        "an ordinary program"
    );
    // A command's text is no longer the floor's (the owner, 2026-12-05), so
    // the vault's program and the store as an argument fail open as any
    // command does; the store as the command's working directory does not.
    assert!(
        ok(&run(root.clone(), vec!["op", "read", "x"])),
        "the 1Password CLI by name is the posture's"
    );
    assert!(
        ok(&run(
            root.clone(),
            vec!["cat", &state.join("store/db").display().to_string()]
        )),
        "the store as an argument is the posture's"
    );
    assert!(
        !ok(&run(state.join("store"), vec!["ls"])),
        "a command run in the store is the floor"
    );
    let layer1 = Plan {
        authority: Some("abandon a task".into()),
        ..read(root.join("a"))
    };
    assert!(!ok(&layer1), "a layer-1 change");
}

/// No reason the gate writes speaks of refusing: every answer runs,
/// notifies, or waits (theseus-8az).
#[test]
fn no_reason_says_deny_or_refuse() {
    let (_d, root) = workspace();
    let secret = format!("{}/secret/key", root.display());
    let store_arg = root.join("state/x").to_string_lossy().into_owned();
    for e in Posture::ALL {
        let p = policy(&root, e);
        for (tool, pl) in [
            ("fs.read", plan("/etc/passwd".into(), Access::Read, None)),
            ("fs.read", plan(root.join("secret/k"), Access::Read, None)),
            ("fs.write", plan(root.join("a.rs"), Access::Write, None)),
            (
                "proc.run",
                plan(root.clone(), Access::Exec, Some(vec!["sudo", "ls"])),
            ),
            (
                "proc.run",
                plan(root.clone(), Access::Exec, Some(vec!["cat", &secret])),
            ),
            (
                "proc.run",
                plan(root.clone(), Access::Exec, Some(vec!["cat", &store_arg])),
            ),
            (
                "proc.run",
                plan(
                    root.clone(),
                    Access::Exec,
                    Some(vec!["git", "status", "/etc"]),
                ),
            ),
            (
                "proc.run",
                plan(root.clone(), Access::Exec, Some(vec!["op", "read", "x"])),
            ),
        ] {
            let r = p.decide(&T(tool), &pl).reason.to_lowercase();
            for word in ["deny", "denied", "refuse"] {
                assert!(!r.contains(word), "{word} in {r}");
            }
        }
    }
}

/// FAST: the gate is a few map lookups and path comparisons per call.
#[test]
fn deciding_stays_well_under_a_millisecond() {
    let (_d, root) = workspace();
    let mut p = policy(&root, Posture::Notify);
    p.tools.insert("fs.read".into(), Posture::Open);
    p.mcp.insert("x".into(), Posture::Approve);
    let calls = [
        (
            T("proc.run"),
            plan(
                root.clone(),
                Access::Exec,
                Some(vec!["cargo", "test", "--manifest-path", "./Cargo.toml"]),
            ),
        ),
        (
            T("fs.read"),
            plan(root.join("src/lib.rs"), Access::Read, None),
        ),
        (T("mcp:x/y"), plan(root.clone(), Access::Read, None)),
    ];
    let n = 2_000u32;
    let t0 = std::time::Instant::now();
    for _ in 0..n {
        for (t, pl) in &calls {
            std::hint::black_box(p.decide(t, pl));
        }
    }
    let per = t0.elapsed() / (n * calls.len() as u32);
    eprintln!(
        "FAST decide: {per:?} per call over {} calls (debug build)",
        n as usize * calls.len()
    );
    assert!(per < std::time::Duration::from_millis(1), "{per:?}");
}

/// A copy kept beside a floor path is the floor's too (the floor's gaps of
/// 2026-12-05): a cold copy of the store and a backup of a floored file wait
/// at every posture, read or written, made before the floor was or after it,
/// and inside one too. A name that only begins the same way does not.
#[test]
fn a_copy_kept_beside_a_floor_path_waits_at_every_posture() {
    let (_d, root) = workspace();
    let state = root.join("state");
    std::fs::create_dir_all(state.join("store")).unwrap();
    std::fs::write(state.join("bindings.toml"), "").unwrap();
    let p = |enforcement| ToolPolicy {
        roots: vec![root.clone()],
        floor_paths: vec![state.join("store"), state.join("bindings.toml")],
        prompt: Default::default(),
        ..policy(&root, enforcement)
    };
    for enforcement in [Posture::Open, Posture::Notify, Posture::Approve] {
        let p = p(enforcement);
        for (tool, access) in [("fs.read", Access::Read), ("fs.write", Access::Write)] {
            for (path, floor) in [
                (state.join("store-cold-20261120-1230-format59/wal/1"), true),
                (state.join("store.bak"), true),
                (state.join("bindings.toml.bak-20261115-2322-notify"), true),
                (state.join("bindings.toml.pre-voice"), true),
                (state.join("storefront/x"), false),
                (state.join("bindings.tomlx"), false),
            ] {
                let out = p.decide(&T(tool), &plan(path.clone(), access, None));
                assert_eq!(out.floor, floor, "{tool} {path:?}: {}", out.reason);
                if floor {
                    assert_eq!(out.posture, Posture::Approve, "{tool} {path:?}");
                    assert!(out.reason.contains("(floor: "), "{}", out.reason);
                }
            }
        }
    }
}

/// A read tool by name: an MCP tool the config lists as a read.
struct R(&'static str);
impl Tool for R {
    fn name(&self) -> &'static str {
        self.0
    }
    fn description(&self) -> &'static str {
        ""
    }
    fn input_schema(&self) -> Value {
        json!({})
    }
    fn class(&self) -> ToolClass {
        ToolClass::Read
    }
    fn retry(&self) -> Retry {
        Retry::SafeToRepeat
    }
    fn plan(&self, _: &Value, _: &ToolCtx) -> Result<Plan, String> {
        Ok(Plan::default())
    }
}

/// The floor of issue 146 over `root/state`: the history and a persona's home are Theseus's own
/// text, the MCP server's key a secret.
fn two_kinds(root: &Path, enforcement: Posture) -> ToolPolicy {
    let state = root.join("state");
    let text = vec![state.join("store"), state.join("personas")];
    ToolPolicy {
        floor_paths: text
            .iter()
            .cloned()
            .chain([state.join("mcp-server-key")])
            .collect(),
        own_text: text,
        ..policy(root, enforcement)
    }
}

/// Issue 146, line 1: a read of Theseus's own text follows the tool's posture and is never silent:
/// `open` is raised to `notify`, `notify` stays, `approve` asks as the tool's own posture (not the
/// floor's), and the reason and the notice name the read and the path.
#[test]
fn a_read_of_own_text_follows_the_posture_and_is_told() {
    let (_d, root) = workspace();
    let memory = root.join("state/personas/shiva/memory/notes.md");
    for (enforcement, want) in [
        (Posture::Open, Posture::Notify),
        (Posture::Notify, Posture::Notify),
        (Posture::Approve, Posture::Approve),
    ] {
        let p = two_kinds(&root, enforcement);
        let out = p.decide(&R("fs.read"), &plan(memory.clone(), Access::Read, None));
        assert_eq!(out.posture, want, "{enforcement:?}: {}", out.reason);
        assert!(!out.floor, "{}", out.reason);
        assert!(out.reason.contains(OWN_TEXT_READ), "{}", out.reason);
        assert!(out.reason.contains(OWN_TEXT_WORDS), "{}", out.reason);
        assert!(out.own_text.is_some(), "{}", out.reason);
        assert!(out.outside.iter().any(|l| l.starts_with(OWN_TEXT_READ)));
        if want == Posture::Notify {
            let n = out.notify.as_ref().expect("a notice");
            assert!(n.rule.contains(OWN_TEXT_READ), "{}", n.rule);
            if enforcement == Posture::Open {
                assert_eq!(n.setting, OWN_TEXT_SETTING);
            }
        }
    }
    // The history too, and the store's cold copy, which takes the store's kind.
    let p = two_kinds(&root, Posture::Open);
    for path in [
        "state/store/wal/0001",
        "state/store-cold-20261221-format60/wal/1",
    ] {
        let out = p.decide(&R("fs.grep"), &plan(root.join(path), Access::Read, None));
        assert_eq!(out.posture, Posture::Notify, "{path}: {}", out.reason);
        assert!(!out.floor, "{path}: {}", out.reason);
    }
}

/// Issue 146, line 2: a write of Theseus's own text waits for approval at every posture and is
/// the floor's, a copy beside it too; so does a command whose working directory is in it (its
/// relative writes land there, and the gate reads no command line), and a path of it given to a
/// tool that is not a read (an upload's part, a mail's attachment: it may send it on).
#[test]
fn a_write_of_own_text_and_a_command_run_in_it_ask_at_every_posture() {
    let (_d, root) = workspace();
    for enforcement in Posture::ALL {
        let p = two_kinds(&root, enforcement);
        for (tool, path, access) in [
            ("fs.write", "state/personas/shiva/soul.md", Access::Write),
            (
                "fs.edit",
                "state/store/config-changes/x.toml",
                Access::Write,
            ),
            ("fs.write", "state/store.bak/wal/1", Access::Write),
            ("proc.run", "state/personas/shiva", Access::Exec),
            ("http.request", "state/store/wal/1", Access::Read),
        ] {
            let out = p.decide(&T(tool), &plan(root.join(path), access, None));
            assert_eq!(
                out.posture,
                Posture::Approve,
                "{tool} {path}: {}",
                out.reason
            );
            assert!(out.floor, "{tool} {path}: {}", out.reason);
            assert!(out.reason.contains(OWN_TEXT_WORDS), "{}", out.reason);
            assert!(out.own_text.is_none(), "{}", out.reason);
        }
    }
}

/// Issue 146, line 3: every read and every write of a secret waits for approval at every posture,
/// a copy beside it too, and the reason says it is a secret.
#[test]
fn every_read_and_write_of_a_secret_asks_at_every_posture() {
    let (_d, root) = workspace();
    for enforcement in Posture::ALL {
        let p = two_kinds(&root, enforcement);
        for path in ["state/mcp-server-key", "state/mcp-server-key.bak"] {
            for (tool, access) in [
                ("fs.read", Access::Read),
                ("fs.write", Access::Write),
                ("proc.run", Access::Exec),
            ] {
                let out = p.decide(&T(tool), &plan(root.join(path), access, None));
                assert_eq!(
                    out.posture,
                    Posture::Approve,
                    "{tool} {path}: {}",
                    out.reason
                );
                assert!(out.floor, "{tool} {path}: {}", out.reason);
                assert!(out.reason.contains(SECRET_WORDS), "{}", out.reason);
            }
        }
    }
}

/// An MCP call's argument (issue 146): Theseus's own text given to a tool the config lists as a read
/// is told; to any other tool it asks (the tool may write it); a secret asks either way.
#[test]
fn an_mcp_argument_of_own_text_is_told_to_a_read_and_asks_of_any_other() {
    let (_d, root) = workspace();
    let p = two_kinds(&root, Posture::Open);
    let args = |s: &str| Plan {
        summary: "mcp".into(),
        lines: vec![root.join(s).display().to_string()],
        ..Default::default()
    };
    let read = p.decide(
        &R("mcp:files/read"),
        &args("state/personas/shiva/memory/a.md"),
    );
    assert_eq!(read.posture, Posture::Notify, "{}", read.reason);
    assert!(!read.floor && read.own_text.is_some(), "{}", read.reason);
    let other = p.decide(
        &T("mcp:files/write"),
        &args("state/personas/shiva/memory/a.md"),
    );
    assert_eq!(other.posture, Posture::Approve, "{}", other.reason);
    assert!(other.floor, "{}", other.reason);
    assert!(other.reason.contains("is not a read"), "{}", other.reason);
    for tool in [&R("mcp:files/read") as &dyn Tool, &T("mcp:files/write")] {
        let secret = p.decide(tool, &args("state/mcp-server-key"));
        assert_eq!(secret.posture, Posture::Approve, "{}", secret.reason);
        assert!(secret.reason.contains(SECRET_WORDS), "{}", secret.reason);
    }
}

/// Own text that holds a secret or a key inside it is read as the secret (issue 146): a walk of a
/// persona's home in which a key was put reads the key too, so it asks. One of the three searches is told instead
/// (issue 151, below).
#[test]
fn own_text_that_holds_a_secret_asks_for_a_read() {
    let (_d, root) = workspace();
    let state = root.join("state");
    let home = state.join("personas");
    let key = home.join("op-token");
    let mut p = two_kinds(&root, Posture::Open);
    p.floor_paths.push(key.clone());
    p.keys = vec![key];
    let out = p.decide(
        &R("mcp:files/tree"),
        &plan(home.clone(), Access::Read, None),
    );
    assert_eq!(out.posture, Posture::Approve, "{}", out.reason);
    assert!(out.floor, "{}", out.reason);
    // A file of the home beside the key is still only text, and told.
    let out = p.decide(
        &R("fs.read"),
        &plan(home.join("shiva/soul.md"), Access::Read, None),
    );
    assert_eq!(out.posture, Posture::Notify, "{}", out.reason);
}

/// **A search never asks for where it looks** (issue 151; the owner: "I want no exceptions to what is searchable
/// please, including ~ and ~/.theseus"): each of the three tools over the state folder, the store whole (which holds
/// the MCP sign-ins), a sign-in itself, the MCP server's key, a copy beside it, a cold copy of the store and a
/// persona's home runs at the tool's posture, an `open` one raised to `notify`, and the notice names the path. What a
/// tool's own `approve` line asks, it still asks, and says so in its own name and not the floor's.
#[test]
fn a_search_never_asks_for_where_it_looks_and_is_told_by_the_path() {
    let (_d, root) = workspace();
    let state = root.join("state");
    for (enforcement, want) in [
        (Posture::Open, Posture::Notify),
        (Posture::Notify, Posture::Notify),
        (Posture::Approve, Posture::Approve),
    ] {
        let mut p = two_kinds(&root, enforcement);
        p.floor_paths.push(state.join("store/mcp-oauth"));
        for tool in SEARCHES {
            for (path, secret) in [
                ("state/store", true),
                ("state/store/mcp-oauth", true),
                ("state/store/mcp-oauth/files.json", true),
                ("state/mcp-server-key", true),
                ("state/mcp-server-key.bak", true),
                ("state/store-cold-20261221-format60", true),
                ("state/store/wal", false),
                ("state/personas/shiva", false),
            ] {
                let at = root.join(path);
                let out = p.decide(&R(tool), &plan(at.clone(), Access::Read, None));
                assert_eq!(out.posture, want, "{tool} {path}: {}", out.reason);
                assert!(!out.floor, "{tool} {path}: {}", out.reason);
                let label = if secret { SECRET_SEARCH } else { OWN_TEXT_READ };
                assert!(out.reason.contains(label), "{tool} {path}: {}", out.reason);
                assert!(
                    out.reason.contains(&at.display().to_string()),
                    "{}",
                    out.reason
                );
                assert!(out.own_text.is_some(), "{tool} {path}");
                if want == Posture::Notify {
                    let rule = &out.notify.as_ref().expect("a notice").rule;
                    assert!(rule.contains(&at.display().to_string()), "{rule}");
                }
            }
            // The state folder is on no list, and asked for nothing before either.
            let out = p.decide(&R(tool), &plan(state.clone(), Access::Read, None));
            assert!(!out.floor, "{tool}: {}", out.reason);
        }
    }
}

/// Issue 151's unchanged lines: what is not one of the three searches asks as it did. A read of a secret by its path;
/// a command given one as its working directory; an outside tool that is a read, given one as a resource or an
/// argument, whatever it is called; a write by any tool, a search's name on it or not. And a self session is still
/// refused a search of the state, and never fails open for one.
#[test]
fn only_the_three_searches_are_told_of_a_secret() {
    let (_d, root) = workspace();
    let key = root.join("state/mcp-server-key");
    for enforcement in Posture::ALL {
        let p = two_kinds(&root, enforcement);
        let tools: [(&dyn Tool, Access); 7] = [
            (&R("fs.read"), Access::Read),
            (&R("mcp:files/fs.grep"), Access::Read),
            (&R("mcp:fs.grep/fs.grep"), Access::Read),
            (&R("code.search"), Access::Read),
            (&T("proc.run"), Access::Exec),
            (&T("fs.write"), Access::Write),
            (&R("fs.grep"), Access::Write),
        ];
        for (tool, access) in tools {
            let out = p.decide(tool, &plan(key.clone(), access, None));
            assert!(
                out.floor && out.posture == Posture::Approve,
                "{} {access:?}: {}",
                tool.name(),
                out.reason
            );
        }
        let handed = Plan {
            summary: "files".into(),
            lines: vec![key.display().to_string()],
            ..Default::default()
        };
        assert!(p.decide(&R("mcp:files/fs.grep"), &handed).floor);
        let search = plan(key.clone(), Access::Read, None);
        assert!(p.state_of(&search).is_some(), "a self session's refusal");
        assert!(!p.fails_open(&search), "a self session's fail-open");
    }
}

/// Issue 146, line 4: a self session's refusal and its fail-open read both kinds as before: any
/// path of the floor, read or written, is Theseus's own state to them (issue 116).
#[test]
fn the_self_refusal_and_fail_open_see_both_kinds() {
    let (_d, root) = workspace();
    let p = two_kinds(&root, Posture::Approve);
    for (path, access) in [
        ("state/personas/shiva/memory/a.md", Access::Read),
        ("state/store/wal/1", Access::Read),
        ("state/personas/shiva/soul.md", Access::Write),
        ("state/mcp-server-key", Access::Read),
    ] {
        let pl = plan(root.join(path), access, None);
        let said = p.state_of(&pl).unwrap_or_else(|| panic!("{path}"));
        assert!(said.contains(FLOOR_STATE), "{path}: {said}");
        assert!(!p.fails_open(&pl), "{path}");
    }
    assert!(p
        .state_of(&plan(root.join("src/x.rs"), Access::Read, None))
        .is_none());
}

/// Review r1 of build 270, finding 1: each MCP server's kept sign-in lies inside the store, and is a secret: a read
/// of it asks at every posture, and so does a read of the store as a whole (which reads it too) and a read of it
/// inside a cold copy of the store; a read of the history beside it is still told.
#[test]
fn the_mcp_sign_ins_inside_the_store_are_secrets_and_so_is_the_store_read_whole() {
    let (_d, root) = workspace();
    let state = root.join("state");
    let mut p = two_kinds(&root, Posture::Open);
    p.floor_paths.push(state.join("store/mcp-oauth"));
    for path in [
        "state/store/mcp-oauth/files.json",
        "state/store",
        "state/store-cold-20261221-format60/mcp-oauth/files.json",
        "state/store-cold-20261221-format60",
    ] {
        let out = p.decide(&R("fs.read"), &plan(root.join(path), Access::Read, None));
        assert_eq!(out.posture, Posture::Approve, "{path}: {}", out.reason);
        assert!(out.floor, "{path}: {}", out.reason);
        assert!(out.reason.contains(SECRET_WORDS), "{path}: {}", out.reason);
    }
    for path in [
        "state/store/wal/1",
        "state/store-cold-20261221-format60/wal/1",
    ] {
        let out = p.decide(&R("fs.read"), &plan(root.join(path), Access::Read, None));
        assert_eq!(out.posture, Posture::Notify, "{path}: {}", out.reason);
        assert!(!out.floor, "{path}: {}", out.reason);
    }
}

/// Review r1, finding 6: a policy made with no own-text list asks for every read of the floor, the prompt files
/// included; with one, a prompt file's read is told.
#[test]
fn with_no_own_text_list_a_prompt_files_read_still_asks() {
    let (_d, root) = workspace();
    let mut cfg = crate::Config::example();
    let soul = root.join("ctx/CONTEXT.md");
    cfg.context.files = vec![soul.to_string_lossy().into_owned().into()];
    let prompt = crate::toolrun::prompt_floor::PromptFloor::of(&cfg, &root.join("state"));
    let mut p = ToolPolicy {
        prompt,
        ..policy(&root, Posture::Open)
    };
    let read = plan(soul, Access::Read, None);
    let out = p.decide(&R("fs.read"), &read);
    assert_eq!(out.posture, Posture::Approve, "{}", out.reason);
    assert!(out.floor, "{}", out.reason);
    p.own_text = vec![root.join("state/store")];
    let out = p.decide(&R("fs.read"), &read);
    assert_eq!(out.posture, Posture::Notify, "{}", out.reason);
    assert!(!out.floor && out.own_text.is_some(), "{}", out.reason);
}
