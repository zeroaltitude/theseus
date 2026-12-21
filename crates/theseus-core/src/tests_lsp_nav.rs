//! Rename hardening and navigation (build 263, item 6) over the fake: `prepareRename`'s refusal
//! is the plan's error; a server's edit that does not replace the old name refuses the plan; a
//! shorthand's alias form passes; one session cannot apply another's plan by its digest;
//! implementations and the call hierarchy answer with each hit's line, to a depth, in pages.

use serde_json::{json, Value};
use theseus_lsp::fake::Config as FakeConfig;

use crate::tests_lsp_edits::{rig, Rig};

/// A call of `name` as the runtime makes it in `session` (its reads binding names the session).
async fn call_in(
    r: &Rig,
    session: &str,
    name: &str,
    input: Value,
) -> Result<(String, Value), String> {
    let rt = &r.core.tools;
    let t = rt.registry.get(name).unwrap().clone();
    let mut ctx = rt.ctx.clone();
    ctx.reads = Some(rt.reads.bind(session));
    t.plan(&input, &ctx)?;
    t.run_async(&input, &ctx)
        .await
        .map(|(o, _)| (o.text, o.meta))
        .map_err(|f| f.message)
}

fn plan(r: &Rig, line: u32, symbol: &str, new: &str) -> Value {
    json!({"path": r.work.join("a.fake"), "line": line, "symbol": symbol, "new_name": new})
}

/// The server's `prepareRename` refusal is the plan's error, and nothing is planned.
#[tokio::test]
async fn a_rename_the_server_refuses_is_the_plans_error() {
    let r = rig(vec![], FakeConfig::default(), |_, _| {});
    let e = call_in(&r, "s1", "lsp.rename.plan", plan(&r, 1, "def", "fn"))
        .await
        .unwrap_err();
    assert!(e.contains("fake will not rename `def`"), "{e}");
    assert!(e.contains("is a keyword"), "{e}");
}

/// A server whose edits land beside the old name (its view behind the disk) has its plan
/// refused, naming where; nothing is planned or written. The same rename from a server whose
/// view is current plans, and its digest applies.
#[tokio::test]
async fn edits_that_do_not_replace_the_old_name_refuse_the_plan() {
    let skewed = FakeConfig {
        rename_skew: true,
        ..FakeConfig::default()
    };
    let r = rig(vec![], skewed, |_, _| {});
    let e = call_in(&r, "s1", "lsp.rename.plan", plan(&r, 2, "total", "sum"))
        .await
        .unwrap_err();
    assert!(e.contains("where `total` was expected"), "{e}");
    assert!(e.contains("Nothing was planned"), "{e}");
    assert_eq!(
        std::fs::read_to_string(r.work.join("b.fake")).unwrap(),
        "use total here\n"
    );
    let r = rig(vec![], FakeConfig::default(), |_, _| {});
    let (text, meta) = call_in(&r, "s1", "lsp.rename.plan", plan(&r, 2, "total", "sum"))
        .await
        .unwrap();
    assert!(text.contains("3 edits in 2 files"), "{text}");
    assert_eq!(meta["old"], "total", "the identifier prepareRename gave");
}

/// A shorthand `{ total }` is renamed `{ total: sum }`: a form of the old name the check lets
/// through.
#[tokio::test]
async fn a_shorthands_alias_form_passes_the_check() {
    let r = rig(vec![], FakeConfig::default(), |_, w| {
        std::fs::write(w.join("c.fake"), "let p = { total }\n").unwrap();
    });
    let (text, _) = call_in(&r, "s1", "lsp.rename.plan", plan(&r, 1, "total", "sum"))
        .await
        .unwrap();
    assert!(text.contains("+let p = { total: sum }"), "{text}");
}

/// One session's plan is not another's: applied by its digest in another session it is refused
/// and nothing is written; in its own session it applies.
#[tokio::test]
async fn one_session_cannot_apply_anothers_plan() {
    let r = rig(vec![], FakeConfig::default(), |_, _| {});
    let (_, meta) = call_in(&r, "sA", "lsp.rename.plan", plan(&r, 2, "total", "sum"))
        .await
        .unwrap();
    let apply = json!({"digest": meta["digest"]});
    let e = call_in(&r, "sB", "lsp.rename", apply.clone())
        .await
        .unwrap_err();
    assert!(e.contains("no rename plan of this session"), "{e}");
    assert_eq!(
        std::fs::read_to_string(r.work.join("b.fake")).unwrap(),
        "use total here\n"
    );
    let (text, _) = call_in(&r, "sA", "lsp.rename", apply).await.unwrap();
    assert!(text.starts_with("Renamed `total` to `sum`"), "{text}");
    assert_eq!(
        std::fs::read_to_string(r.work.join("b.fake")).unwrap(),
        "use sum here\n"
    );
}

/// Implementations: each `impl` line naming the trait, with its line.
#[tokio::test]
async fn implementations_come_with_their_lines() {
    let r = rig(vec![], FakeConfig::default(), |_, w| {
        std::fs::write(
            w.join("c.fake"),
            "struct Shape\nimpl Shape for Circle\nlet x = 1\nimpl Shape for Square\n",
        )
        .unwrap();
    });
    let c = r.work.join("c.fake");
    let (text, meta) = call_in(
        &r,
        "s1",
        "lsp.implementations",
        json!({"path": c, "line": 1, "symbol": "Shape"}),
    )
    .await
    .unwrap();
    assert!(
        text.starts_with("Implementations of `Shape` (fake): 2 implementations in 1 file."),
        "{text}"
    );
    let p = c.display();
    assert!(
        text.contains(&format!("{p}:2: impl Shape for Circle\n")),
        "{text}"
    );
    assert!(
        text.contains(&format!("{p}:4: impl Shape for Square\n")),
        "{text}"
    );
    assert_eq!(meta["count"], 2);
    assert_eq!(meta["server"], "fake");
}

const CALLS: &str = "def leaf\nend\ndef mid\n    leaf\nend\ndef top\n    mid\n    mid\nend\n";

/// Who calls `leaf`: at depth 1 `mid`; at depth 2 `top` under it, twice; what `top` calls, at
/// depth 2: `mid` twice and `leaf` under it. Each hit with its line.
#[tokio::test]
async fn the_call_hierarchy_goes_to_its_depth_with_each_line() {
    let r = rig(vec![], FakeConfig::default(), |_, w| {
        std::fs::write(w.join("d.fake"), CALLS).unwrap();
    });
    let d = r.work.join("d.fake");
    let p = d.display();
    let at = |line: u32, symbol: &str, extra: Value| {
        let mut v = json!({"path": d, "line": line, "symbol": symbol});
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        v
    };
    let (one, meta) = call_in(&r, "s1", "lsp.calls", at(1, "leaf", json!({})))
        .await
        .unwrap();
    assert!(
        one.starts_with("Calls into `leaf` (fake, depth 1): 1 call from 1 function."),
        "{one}"
    );
    assert!(
        one.contains(&format!("← mid (function) {p}:4: leaf\n")),
        "{one}"
    );
    assert_eq!(meta["functions"], 1);
    let (two, _) = call_in(&r, "s1", "lsp.calls", at(1, "leaf", json!({"depth": 2})))
        .await
        .unwrap();
    assert!(two.contains("3 calls from 2 functions"), "{two}");
    assert!(
        two.contains(&format!(
            "← mid (function) {p}:4: leaf\n  ← top (function) {p}:7: mid\n  ← top (function) {p}:8: mid\n"
        )),
        "{two}"
    );
    let (out, _) = call_in(
        &r,
        "s1",
        "lsp.calls",
        at(6, "top", json!({"direction": "outgoing", "depth": 2})),
    )
    .await
    .unwrap();
    assert!(
        out.starts_with("Calls out of `top` (fake, depth 2):"),
        "{out}"
    );
    assert!(
        out.contains(&format!("→ mid (function) {p}:7: mid\n")),
        "{out}"
    );
    assert!(
        out.contains(&format!("  → leaf (function) {p}:4: leaf\n")),
        "{out}"
    );
    let e = call_in(&r, "s1", "lsp.calls", at(1, "leaf", json!({"depth": 4})))
        .await
        .unwrap_err();
    assert!(e.contains("depth is 1 to 3"), "{e}");
}

/// Many callers: the rows come in pages of 60 with the true count and the next page's call.
#[tokio::test]
async fn many_calls_come_in_pages() {
    let r = rig(vec![], FakeConfig::default(), |_, w| {
        let mut text = String::from("def hub\nend\n");
        for n in 0..65 {
            text.push_str(&format!("def caller{n}\n    hub\nend\n"));
        }
        std::fs::write(w.join("e.fake"), text).unwrap();
    });
    let e = r.work.join("e.fake");
    let (first, meta) = call_in(
        &r,
        "s1",
        "lsp.calls",
        json!({"path": e, "line": 1, "symbol": "hub"}),
    )
    .await
    .unwrap();
    assert!(
        first.contains("65 calls from 65 functions. Page 1 of 2."),
        "{first}"
    );
    assert!(
        first.contains("… 5 more rows: lsp_calls with the same input with \"page\": 2"),
        "{first}"
    );
    assert_eq!(meta["pages"], 2);
    let (second, _) = call_in(
        &r,
        "s1",
        "lsp.calls",
        json!({"path": e, "line": 1, "symbol": "hub", "page": 2}),
    )
    .await
    .unwrap();
    assert_eq!(
        second.lines().filter(|l| l.contains("← caller")).count(),
        5,
        "{second}"
    );
}

/// Every `lsp.*` and `code.*` result's meta says what answered (item 7): the board's name for
/// the server, its own name and version, the root, its index ready, and the file's diagnostics
/// freshness; an applied rename's, by the file it wrote.
#[tokio::test]
async fn every_result_says_its_server_version_root_and_freshness() {
    use crate::provider::Scripted;
    use crate::tests_lsp_edits::{result_of, session, turn};
    let script = vec![
        Scripted::tools(
            "Looking.",
            &[
                (
                    "h1",
                    "lsp_hover",
                    json!({"path": "a.fake", "line": 1, "symbol": "total"}),
                ),
                ("s1", "lsp_symbols", json!({"path": "a.fake"})),
            ],
        ),
        Scripted::text("Done."),
    ];
    let r = rig(script, FakeConfig::default(), |c, _| {
        c.tools.defer.enabled = false
    });
    let sid = session(&r.core, None);
    turn(&r.core, &sid, "look").await;
    for id in ["h1", "s1"] {
        let (_, meta) = result_of(&r.core, &sid, id);
        let s = &meta["server_state"];
        assert_eq!(s["server"], "fake", "{id}: {meta}");
        assert_eq!(s["name"], "theseus-lsp-fake", "{id}: {meta}");
        assert_eq!(s["version"], "1", "{id}: {meta}");
        assert_eq!(s["root"], json!(r.work), "{id}: {meta}");
        assert_eq!(s["index"], "ready", "{id}: {meta}");
        let d = s["diagnostics"].as_str().unwrap();
        assert!(["fresh", "stale", "none"].contains(&d), "{id}: {meta}");
    }
    // A call outside a turn, by the board's own stamp: an applied rename names no path, so its
    // state is found by the file it wrote; a file whose server is not connected to says so.
    let (_, meta) = call_in(&r, "s1", "lsp.rename.plan", plan(&r, 2, "total", "sum"))
        .await
        .unwrap();
    let (_, wrote) = call_in(&r, "s1", "lsp.rename", json!({"digest": meta["digest"]}))
        .await
        .unwrap();
    let board = r.core.tools.lsp.as_ref().unwrap();
    let s = board
        .state_of(
            &json!({"digest": meta["digest"]}),
            &wrote,
            &r.core.tools.ctx,
        )
        .unwrap();
    assert_eq!(
        (&s["server"], &s["index"]),
        (&json!("fake"), &json!("ready")),
        "{s}"
    );
    let sub = r.work.join("sub/c.far");
    let s = board
        .state_of(&json!({"path": sub}), &json!({}), &r.core.tools.ctx)
        .unwrap();
    assert_eq!(s["index"], "not connected", "{s}");
    assert_eq!(s["version"], Value::Null);
}

/// A server names any path it likes: here, through links under the root, a file outside the
/// roots and one on the floor. Neither is read for `lsp.implementations`, `lsp.calls` or
/// `lsp.references` (review r1, finding 3: their lines were read in the daemon with no check):
/// their rows are left out, and the answer says how many.
#[tokio::test]
async fn a_server_named_file_outside_the_roots_or_on_the_floor_is_not_read() {
    let r = rig(vec![], FakeConfig::default(), |_, w| {
        std::fs::write(
            w.join("c.fake"),
            "struct Shape\nimpl Shape for Circle\nfn run\nend\nfn ok\n    run\nend\n",
        )
        .unwrap();
        let out = w.parent().unwrap().join("outside");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::create_dir_all(w.join("vault")).unwrap();
        for (dir, name, secret) in [
            (&out, "s.fake", "SecretOutside"),
            (&w.join("vault"), "k.fake", "SecretFloor"),
        ] {
            let body = format!("impl Shape for {secret}\nfn {secret}\n    run\nend\n");
            std::fs::write(dir.join(name), body).unwrap();
            std::os::unix::fs::symlink(dir.join(name), w.join(name)).unwrap();
        }
    });
    let rt = &r.core.tools;
    let mut ctx = rt.ctx.clone();
    ctx.reads = Some(rt.reads.bind("s1"));
    ctx.floor.push(r.work.join("vault"));
    let call = |name: &str, input: Value| {
        let (t, ctx) = (rt.registry.get(name).unwrap().clone(), ctx.clone());
        async move {
            t.plan(&input, &ctx).unwrap();
            let (o, _) = t
                .run_async(&input, &ctx)
                .await
                .map_err(|f| f.message)
                .unwrap();
            (o.text, o.meta)
        }
    };
    let c = r.work.join("c.fake");
    let (text, meta) = call(
        "lsp.implementations",
        json!({"path": c, "line": 1, "symbol": "Shape"}),
    )
    .await;
    assert!(
        text.starts_with("Implementations of `Shape` (fake): 1 implementation in 1 file. 2 results in places this session may not read are left out."),
        "{text}"
    );
    assert_eq!(
        (meta["count"].as_u64(), meta["left_out"].as_u64()),
        (Some(1), Some(2))
    );
    let (calls, meta) = call("lsp.calls", json!({"path": c, "line": 3, "symbol": "run"})).await;
    assert!(
        calls.contains("← ok (function)") && calls.contains("2 results in places"),
        "{calls}"
    );
    assert_eq!(meta["left_out"], 2);
    let (refs, meta) = call(
        "lsp.references",
        json!({"path": c, "line": 3, "symbol": "run"}),
    )
    .await;
    assert!(
        refs.contains("2 results in places this session may not read are left out."),
        "{refs}"
    );
    assert_eq!(meta["left_out"], 2);
    for t in [&text, &calls, &refs] {
        assert!(
            !t.contains("Secret") && !t.contains("s.fake") && !t.contains("k.fake"),
            "{t}"
        );
    }
}
