//! The pre-gate check (build 263, item 3) through the whole `self.propose_change` call: a
//! branch whose tests do not compile, or that clippy warns about, goes back to its builder with
//! what the check said, and never to its gate; no try is used. Fixed, it goes to its gate.

use super::*;

fn krate(tree: &std::path::Path, lib: &str) {
    std::fs::create_dir_all(tree.join("src")).unwrap();
    std::fs::write(
        tree.join("Cargo.toml"),
        "[package]\nname = \"mast\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[workspace]\n",
    )
    .unwrap();
    std::fs::write(tree.join("src/lib.rs"), lib).unwrap();
}

fn prechecked(r: &Rig) -> Vec<Value> {
    r.core
        .store
        .ledger_tail::<crate::ledger::LedgerRow>(100_000)
        .unwrap()
        .into_iter()
        .filter(|(_, row)| row.kind == "self.prechecked")
        .map(|(_, row)| row.data)
        .collect()
}

#[tokio::test]
async fn a_cheap_red_goes_back_to_the_builder_and_never_to_the_gate() {
    crate::rsi::precheck::allow_without_cgroup();
    let r = rig(SelfMode::Act, None);
    r.core.tools.self_pr.set_prechecked();
    let sid = r.session("self");
    let said = r.turn(&sid, WIRE, propose()).await;
    assert!(said.contains("Tree open for trim-the-sails"), "{said}");
    let tree =
        r.f.place
            .trees()
            .canonicalize()
            .unwrap()
            .join("trim-the-sails");
    krate(
        &tree,
        "pub fn sail(a: u32) -> u32 {\n    a + undefined_thing\n}\n",
    );
    let said = r.turn(&sid, WIRE, propose()).await;
    assert!(
        said.contains("Not gated yet") && said.contains("do not compile"),
        "{said}"
    );
    assert!(
        said.contains("E0425"),
        "the compiler's words go back: {said}"
    );
    assert!(!said.contains("the gate is"), "never to the gate: {said}");
    assert!(r.rows().is_empty(), "no attempt: {:?}", r.rows());
    let p = prechecked(&r);
    assert_eq!(
        (&p[0]["outcome"], &p[0]["phase"]),
        (&json!("back"), &json!("compile"))
    );
    assert_eq!(
        p[0]["class"], "l0",
        "as a builder's command on the machine runs"
    );
    krate(
        &tree,
        "pub fn sail(a: u32) -> u32 {\n    let b = a;\n    return b;\n}\n",
    );
    let said = r.turn(&sid, WIRE, propose()).await;
    assert!(said.contains("clippy found warnings"), "{said}");
    assert!(r.rows().is_empty());
    krate(&tree, "pub fn sail(a: u32) -> u32 {\n    a\n}\n");
    let said = r.turn(&sid, WIRE, propose()).await;
    assert!(said.contains("the gate is green"), "{said}");
    assert_eq!(r.rows().len(), 1, "one attempt, gated");
    assert_eq!(prechecked(&r).last().unwrap()["outcome"], "clean");
}

/// The check stands in line behind another compile, and he halts the loop: the call ends there, with no check and no gate.
#[tokio::test]
async fn a_halt_ends_the_checks_wait_for_its_turn() {
    crate::rsi::precheck::allow_without_cgroup();
    let r = rig(SelfMode::Act, None);
    r.core.tools.self_pr.set_prechecked();
    let sid = r.session("self");
    r.turn(&sid, WIRE, propose()).await;
    let trees = r.f.place.trees().canonicalize().unwrap();
    krate(
        &trees.join("trim-the-sails"),
        "pub fn sail(a: u32) -> u32 {\n    a\n}\n",
    );
    let turns = r.core.tools.self_pr.turns.clone();
    turns.set_memory(15);
    let other = turns.line_up("`cargo test` of self/tides", None);
    other.start().unwrap();
    let halts = async {
        while !turns.now().iter().any(|c| c.waits) {
            tokio::task::yield_now().await;
        }
        let who = Answerer::from("the CLI");
        r.core.self_halt(&SelfHaltParams::default(), &who).unwrap();
        r.goes_on(&sid).await;
    };
    let (said, ()) = tokio::join!(r.turn(&sid, WIRE, propose()), halts);
    assert!(
        said.contains("Stopped before the gate") && said.contains("halted"),
        "{said}"
    );
    assert_eq!(prechecked(&r)[0]["outcome"], "skipped");
    assert_eq!(turns.now().len(), 1, "it is out of the line");
}
