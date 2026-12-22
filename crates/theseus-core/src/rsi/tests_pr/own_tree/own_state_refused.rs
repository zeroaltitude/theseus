//! A self-improvement session is never the source of a card about Theseus's own state (issue 116):
//! its look into the store, the spool, the bindings file or the settings file is refused, in words
//! that name the tool to use, and asks no one. The case that started it: an unattended self review
//! ran `fs.list` and `fs.grep` over the store for an action's id, and each look made a card.
//! No other session changes: an operator's same look still asks. A key Theseus was given is no
//! state: a self session's read of the token file runs, told.
//!
//! Planted: `own_state::refusal` taken out of `refusal_at`, every look below made a card
//! (`a_self_sessions_look_into_the_state_is_refused_and_asks_no_one` reds at its first `asked`).

use super::*;

/// Every way the review looked, and the rest of the state the floor holds, under a posture that
/// asks for everything: refused, no card, the tool named, nothing shown.
#[tokio::test]
async fn a_self_sessions_look_into_the_state_is_refused_and_asks_no_one() {
    let r = held(|_| {});
    let state = r.f.place.state.canonicalize().unwrap();
    std::fs::create_dir_all(state.join("store/blobs")).unwrap();
    std::fs::write(state.join("store/blobs/b1"), "act_needle-91 in the store\n").unwrap();
    std::fs::create_dir_all(state.join("spool")).unwrap();
    std::fs::write(state.join("bindings.toml"), "# bindings\n").unwrap();
    let store = state.join("store");
    let mut made = Vec::new();
    for (i, (what, tool, input)) in [
        ("fs.list of the store", "fs_list", json!({"path": store})),
        (
            "fs.grep of the store for an action's id",
            "fs_grep",
            json!({"pattern": "act_needle-91", "path": store}),
        ),
        (
            "fs.read of a blob",
            "fs_read",
            json!({"path": store.join("blobs/b1")}),
        ),
        (
            "fs.list of the spool",
            "fs_list",
            json!({"path": state.join("spool")}),
        ),
        (
            "fs.read of the bindings file",
            "fs_read",
            json!({"path": state.join("bindings.toml")}),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let sid = task_record(&r, &format!("looks{i}"));
        let said = r.turn(&sid, tool, input).await;
        // The result as the model read it, a JSON string: the refusal's words once, after the gate's.
        let refused = said.contains(&format!("Not run: {}", own_state::LEAD))
            && !said.contains("Not run: Not run")
            && said.contains("`self.evidence`")
            && !said.contains("in the store\n");
        if asked(&r, &sid) || !refused {
            made.push(format!("{what}: {said}"));
        }
    }
    assert!(
        made.is_empty(),
        "not refused, or carded:\n{}",
        made.join("\n")
    );
}

/// No other session changes: an operator's read of one of Theseus's secrets (a crash file) still
/// asks, by the floor, and is not refused. (Its look into the store is Theseus's own text, told and
/// not asked since issue 146, and its search of either is told since issue 151; a self session's are
/// still refused, above.)
#[tokio::test]
async fn another_sessions_look_into_the_state_still_asks() {
    let r = held(|_| {});
    let state = r.f.place.state.canonicalize().unwrap();
    std::fs::create_dir_all(state.join("crashes")).unwrap();
    let crash = state.join("crashes/one.txt");
    std::fs::write(&crash, "what a crash caught\n").unwrap();
    let op = r.session("operator");
    let said = r.turn(&op, "fs_read", json!({"path": crash})).await;
    assert!(asked(&r, &op), "{said}");
    assert!(r.core.pending_confirms(&op).unwrap()[0].floor);
    assert!(!said.contains(own_state::LEAD), "{said}");
}

/// A key Theseus was given is not its state: a self session's read of the token file runs, and
/// is told, never asked and never refused.
#[tokio::test]
async fn a_self_sessions_read_of_a_given_key_runs_and_is_told() {
    let keys = tempfile::tempdir().unwrap();
    let token = keys.path().canonicalize().unwrap().join("op-token");
    std::fs::write(&token, "a decoy\n").unwrap();
    let given = token.clone();
    let r = held(move |cfg| cfg.op_token_file = Some(given));
    let sid = task_record(&r, "keyed");
    let said = r.turn(&sid, "fs_read", json!({"path": token})).await;
    assert!(!asked(&r, &sid), "{said}");
    assert!(said.contains("a decoy"), "{said}");
    assert!(!said.contains("Not run"), "{said}");
}
