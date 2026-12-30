//! What a loan promises whatever the vault, the disk or the words of the call do: a slow read makes a
//! key ready for the turn that asked and no later one; a key's value is in no row, note or job record,
//! though the call's own words, its directory and its program's name hold it; and no program has a key
//! before the rows and the note that tell of it are on disk.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::tests_once::{
    counted, held, notes, proc, rig_once, rig_once_with, run_call, script, script_run, Once,
    COUNTS, VALUE,
};
use super::*;
use crate::config_change::tests::Rig;
use crate::content::OutsideMode;
use crate::node::{Body, ResultStatus};
use crate::secrets::look::tests::stub;

fn form() -> (&'static str, Value) {
    ("vault_use", run_call("./call_lantern.sh"))
}

/// The stub vault, whose one value is now `value`; with `waits`, it gives it once there is a file `go`
/// beside it.
pub(super) fn vault_gives(r: &Rig, dir: &std::path::Path, value: &str, waits: bool) {
    use std::os::unix::fs::PermissionsExt;
    let _names = stub(dir, "ok");
    std::fs::rename(dir.join("op"), dir.join("op-names")).unwrap();
    std::fs::write(dir.join("value"), value).unwrap();
    if !waits {
        std::fs::write(dir.join("go"), "").unwrap();
    }
    let d = dir.display();
    let bin = dir.join("op");
    let body = format!(
        "#!/bin/sh\nif [ \"$1\" = read ]; then\nwhile [ ! -f '{d}/go' ]; do sleep 0.02; done\n\
         cat '{d}/value'\nexit 0\nfi\nexec '{d}/op-names' \"$@\"\n"
    );
    std::fs::write(&bin, body).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let reader = crate::secrets::OpReader::with_bin("invented-token-not-real", bin);
    r.core.tools.look.set_vault(Arc::new(reader));
}

/// A rig whose vault waits to be let go of, a call that lets it go and ends once the read has settled,
/// and what sees that it has.
fn slow() -> (Once, (&'static str, Value)) {
    let o = rig_once_with(OutsideMode::default(), COUNTS, |c| {
        c.tools.proc_sync_secs = 5;
    });
    vault_gives(&o.r, &o.vault, VALUE, true);
    let (go, done) = (o.vault.join("go"), o.vault.join("done"));
    script(
        &o.work,
        "let_go.sh",
        &format!(
            "touch '{}'\nwhile [ ! -f '{}' ]; do sleep 0.02; done\n",
            go.display(),
            done.display()
        ),
    );
    (o, ("proc_run", proc(json!(["./let_go.sh"]))))
}

/// Mark the read settled, once it was let go of and no call goes on behind a turn.
async fn settled(o: &Once) {
    let (go, done) = (o.vault.join("go"), o.vault.join("done"));
    while !go.exists() || o.r.core.tools.behind.count() > 0 {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    std::fs::write(done, "").unwrap();
}

/// The vault answers after the turn that asked is over and the owner's next one is past its
/// catch-up: that turn's run of the same program gets nothing, nothing is held, and nobody is told that
/// a key was made ready.
#[tokio::test]
async fn a_read_that_ends_in_a_later_turn_gives_it_nothing() {
    let (o, let_go) = slow();
    let sid = o.r.session();
    o.r.steps(&sid, vec![form()]).await;
    assert_eq!(o.r.result_of(&sid, "p1").0, ResultStatus::Background);
    o.r.says("and now the script");
    let later = o.r.steps(&sid, vec![let_go, script_run()]);
    tokio::join!(later, settled(&o));
    assert_eq!(counted(&o), ["0"], "the later turn's run had no key");
    assert!(held(&o.r).is_empty() && notes(&o.r).is_empty());
    assert!(o.r.rows("vault.lent").is_empty());
    assert!(!o.r.core.tools.broker.has_once(&sid));
}

/// The same slow read, in a turn that goes on: the key is for that turn, and its run has it.
#[tokio::test]
async fn a_read_let_go_by_a_turn_that_goes_on_is_still_that_turns() {
    let (o, let_go) = slow();
    let sid = o.r.session();
    let turn = o.r.steps(&sid, vec![form(), let_go, script_run()]);
    tokio::join!(turn, settled(&o));
    assert_eq!(o.r.result_of(&sid, "p1").0, ResultStatus::Background);
    assert_eq!(counted(&o), [VALUE.len().to_string()]);
    assert_eq!(notes(&o.r).len(), 1);
}

/// A value with everything that quoting, folding and cutting change: an apostrophe, quotes, a
/// backslash, spaces and lines.
pub(super) const KNOTTED: &str = "it's an \"INVENTED\\lamp\"  key\nof two-long-lines, 42";

/// Every string in `v`, decoded.
pub(super) fn strings(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Array(a) => a.iter().for_each(|v| strings(v, out)),
        Value::Object(o) => o.iter().for_each(|(k, v)| {
            out.push(k.clone());
            strings(v, out);
        }),
        _ => {}
    }
}

/// Whether `s` holds [`KNOTTED`], or a line of it, however its spaces were folded.
pub(super) fn holds(s: &str) -> bool {
    let folded = s.split_whitespace().collect::<Vec<_>>().join(" ");
    ["INVENTED", "two-long-lines"]
        .iter()
        .any(|p| folded.contains(p))
}

/// Every string of every ledger row, decoded, with its row's kind.
fn rows(r: &Rig) -> Vec<(String, String)> {
    let all = r
        .core
        .store
        .ledger_tail::<crate::ledger::LedgerRow>(100_000);
    let mut out = Vec::new();
    for (_, row) in all.unwrap() {
        let mut s = Vec::new();
        strings(&row.data, &mut s);
        out.extend(s.into_iter().map(|s| (row.kind.clone(), s)));
    }
    out
}

/// The value in the reason, in an argument, and in the names of the program and of the directory it
/// runs in: no decoded string of a row, of the note, of its closed line or of the form's result holds
/// it, or a line of it, and the program is run with the arguments the call gave.
#[tokio::test]
async fn the_value_is_in_no_record_though_the_calls_words_hold_it() {
    let o = rig_once();
    vault_gives(&o.r, &o.vault, KNOTTED, false);
    let dir: PathBuf = o.work.join(KNOTTED);
    std::fs::create_dir(&dir).unwrap();
    let name = format!("{KNOTTED}.sh");
    let says = format!(
        "printf '%s' \"$1\" > '{0}/arg'\nprintf '%s' \"$LANTERN_TOKEN\" > '{0}/key'\n",
        o.work.display()
    );
    script(&dir, &name, &says);
    let program = format!("./{KNOTTED}/{name}");
    let mut call = run_call(&program);
    call["reason"] = json!(format!("light it with {KNOTTED}\nonce"));
    let arg = format!("--key={KNOTTED}");
    let sid = o.r.session();
    let run = json!({"argv": [format!("./{name}"), arg], "cwd": KNOTTED});
    o.r.steps(&sid, vec![("vault_use", call), ("proc_run", run)])
        .await;
    let (status, text) = o.r.result_of(&sid, "p1");
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert!(!holds(&text), "{text}");
    let (status, text) = o.r.result_of(&sid, "p2");
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert!(!holds(&text), "{text}");
    let got = |f: &str| std::fs::read_to_string(o.work.join(f)).unwrap();
    assert_eq!((got("arg"), got("key")), (arg, KNOTTED.to_string()));
    let all = rows(&o.r);
    for kind in [
        "vault.lent",
        "tool.notified",
        "tool.job_started",
        "secret.granted",
    ] {
        let mine: Vec<_> = all.iter().filter(|(k, _)| k == kind).collect();
        assert!(
            mine.iter().any(|(_, s)| s.contains("[redacted:")),
            "{kind}: {mine:?}"
        );
    }
    for (kind, s) in &all {
        assert!(!holds(s), "{kind}: {s}");
    }
    let posts = o.r.core.outbox.open_for(crate::outbox::OPERATOR_TARGET);
    let bodies: Vec<&Value> = posts.iter().map(crate::outbox::body_of).collect();
    assert_eq!(bodies.len(), 1, "{bodies:?}");
    for key in ["text", "closed"] {
        let said = bodies[0][key].as_str().unwrap();
        assert!(said.contains("[redacted:") && !holds(said), "{key}: {said}");
    }
    let closed = bodies[0]["closed"].as_str().unwrap();
    assert!(closed.starts_with("a key was made ready for one run: \"Lantern key\""));
}

/// A variable named as the value itself would say it in every row: refused, with nothing given.
#[tokio::test]
async fn a_variable_named_as_the_value_is_refused() {
    let o = rig_once();
    vault_gives(&o.r, &o.vault, "INVENTED_NAME_42", false);
    let sid = o.r.session();
    let mut call = run_call("./call_lantern.sh");
    call["run"]["variable"] = json!("INVENTED_NAME_42");
    o.r.steps(&sid, vec![("vault_use", call)]).await;
    let (status, text) = o.r.result_of(&sid, "p1");
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert_eq!(text, once::NAMED);
    assert!(held(&o.r).is_empty() && notes(&o.r).is_empty());
}

/// The rows were answered and the disk did not take them: the program is not started, with a key or
/// without one, and the call says why.
#[tokio::test]
async fn a_run_whose_rows_are_not_on_disk_does_not_start() {
    let o = rig_once();
    let sid = o.r.session();
    o.r.core.store.fail_durable();
    o.r.steps(&sid, vec![form(), script_run()]).await;
    let (status, text) = o.r.result_of(&sid, "p2");
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(text.contains(once::NOT_ON_DISK), "{text}");
    assert!(
        counted(&o).is_empty(),
        "it did not start: {:?}",
        counted(&o)
    );
    assert!(o.r.rows("secret.granted").is_empty());
}

/// The turn's clock line, written between an outside read and the form, is the harness's own and does
/// not end what the conversation has read: the note still says it.
#[tokio::test]
async fn a_clock_line_after_outside_text_does_not_end_the_warning() {
    let o = rig_once();
    let r = &o.r;
    let sid = r.session();
    let read = super::tests_once_read::guest(r);
    // A deadline whose whole minutes left change between the turn's first loop and its second.
    crate::turn::clock_step::set_helper_deadline(&sid, Instant::now() + Duration::from_secs(61));
    r.when_the_turn_asks_the_model(|| std::thread::sleep(Duration::from_millis(1500)));
    r.steps(&sid, vec![read, form()]).await;
    let nodes = r.core.store.session_nodes(&sid).unwrap();
    let outside = nodes
        .iter()
        .position(
            |(_, n)| matches!(&n.body, Body::ToolResult { tool_use_id, .. } if tool_use_id == "p1"),
        )
        .expect("the outside read's result");
    let clock = nodes
        .iter()
        .rposition(|(_, n)| n.author.as_deref() == Some(crate::turn::clock_step::CLOCK_AUTHOR));
    assert!(
        clock.is_some_and(|c| c > outside),
        "the clock's line is after it"
    );
    let told = notes(r);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains("had read text from outside"),
        "{}",
        told[0]
    );
}
