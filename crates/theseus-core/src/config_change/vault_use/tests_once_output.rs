//! The output of a run that was lent a key and printed it: clean before it is stored or read, so no
//! board need know the key for what is kept to hold none of it. Each test reads what is stored, not
//! what the exits would send of it (`tests_once_exits.rs`).

use serde_json::{json, Value};

use super::tests_once::{rig_once_with, run_call, script_run, Once, VALUE};
use super::tests_once_exits::{a_word, quick, ran, restarted, PRINTS_AND_WAITS};
use super::tests_once_loan::{holds, strings, vault_gives, KNOTTED};
use crate::config_change::tests::Rig;
use crate::content::OutsideMode;
use crate::node::{Body, ResultStatus};
use crate::toolrun::loaned::LOST;

/// The key as it is, with a prefix on each line, as `set -x` and `export -p` write it, in JSON, and in
/// base64; `lamp lit` between them.
const EVERY_WAY: &str = "printf '%s\\n' \"$LANTERN_TOKEN\"\n\
     printf '%s\\n' \"$LANTERN_TOKEN\" | sed 's/^/  | /'\n\
     (set -x; : \"$LANTERN_TOKEN\") 2>&1\n\
     export -p\n\
     bash -c 'set -x; : \"$LANTERN_TOKEN\"; printf \"%q\\n\" \"$LANTERN_TOKEN\"' 2>&1\n\
     printf '%s' \"$LANTERN_TOKEN\" | base64\n\
     echo 'lamp lit'\n";

/// Every string stored in `sid`'s results, decoded.
fn stored(r: &Rig, sid: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (_, n) in r.core.store.session_nodes(sid).unwrap() {
        if matches!(n.body, Body::ToolResult { .. }) {
            strings(&serde_json::to_value(&n.body).unwrap(), &mut out);
        }
    }
    out
}

fn is_clean(r: &Rig, sid: &str) {
    use base64::Engine as _;
    let b64 = base64::engine::general_purpose::STANDARD.encode(KNOTTED);
    for s in stored(r, sid) {
        assert!(!holds(&s) && !s.contains(&b64[..40]), "{s}");
        assert!(!s.contains(VALUE), "{s}");
    }
}

fn rig(body: &str, max: usize) -> Once {
    let o = rig_once_with(OutsideMode::default(), body, move |c| {
        quick(c);
        c.tools.result_max_chars = max;
    });
    vault_gives(&o.r, &o.vault, KNOTTED, false);
    o
}

fn form() -> (&'static str, Value) {
    ("vault_use", run_call("./call_lantern.sh"))
}

/// A run's result, a batch's earlier step and its last.
#[tokio::test]
async fn a_key_printed_in_any_form_is_in_no_stored_result_and_no_step() {
    let step = json!({"argv": ["./call_lantern.sh"]});
    for run in [
        script_run().1,
        json!({"steps": [step, {"argv": ["true"]}]}),
        json!({"steps": [{"argv": ["true"]}, step]}),
    ] {
        let o = rig(EVERY_WAY, 30_000);
        let sid = o.r.session();
        o.r.steps(&sid, vec![form(), ("proc_run", run.clone())])
            .await;
        let (status, text) = o.r.result_of(&sid, "p2");
        assert_eq!(status, ResultStatus::Ok, "{text}");
        assert!(text.contains("lamp lit"), "{run}: {text}");
        assert!(
            text.matches("[redacted:LANTERN_TOKEN]").count() >= 6,
            "{text}"
        );
        is_clean(&o.r, &sid);
    }
}

/// A running job's tail, and the file a cut result's whole output is kept in.
#[tokio::test]
async fn a_key_is_in_no_tail_and_no_kept_file() {
    let o = rig(&format!("{EVERY_WAY}sleep 2\n"), 30_000);
    let sid = o.r.session();
    let read = ("job_read", json!({"job": "j1"}));
    o.r.steps(&sid, vec![form(), script_run(), read]).await;
    let (_, text) = o.r.result_of(&sid, "p3");
    assert!(
        text.contains("lamp lit") && text.contains("[redacted:"),
        "{text}"
    );
    is_clean(&o.r, &sid);

    let filler =
        "i=0; while [ $i -lt 100 ]; do echo 'filler filler filler filler'; i=$((i+1)); done\n";
    let o = rig(&format!("{filler}{EVERY_WAY}{filler}"), 2_000);
    let sid = o.r.session();
    o.r.steps(&sid, vec![form(), script_run()]).await;
    is_clean(&o.r, &sid);
    let kept = o.r.core.store.session_nodes(&sid).unwrap();
    let kept = kept.into_iter().find_map(|(_, n)| match n.body {
        Body::ToolResult { full_ref, .. } => full_ref,
        _ => None,
    });
    let file = std::fs::read_to_string(kept.expect("its whole output is kept")).unwrap();
    assert!(
        file.contains("lamp lit") && file.contains("[redacted:"),
        "{file}"
    );
    assert_eq!(file.matches("filler filler filler filler").count(), 200);
    assert!(!holds(&file), "{file}");
}

/// The daemon starts again while the job runs. The vault gives the same key again: its output is
/// shown, clean. It gives none, or another: the output is not shown, to a look or in the result, which
/// says so and how the run ended.
#[tokio::test]
async fn after_a_restart_the_output_is_clean_or_not_shown() {
    for (mode, given) in [
        ("ok", VALUE),
        ("fail-read", ""),
        ("ok", "INVENTED-NEW-VALUE-10"),
    ] {
        let o = rig_once_with(OutsideMode::default(), PRINTS_AND_WAITS, quick);
        let sid = o.r.session();
        o.r.steps(&sid, vec![form(), script_run()]).await;
        let o = restarted(o, mode).await;
        if !given.is_empty() {
            // The start's own hold of the item, whose value the vault gives now.
            let v = crate::secrets::Secret::new(given.into());
            let name = format!("{}0", super::used::HANDLE);
            o.r.core.secrets.hold(&name, v);
        }
        o.r.steps(&sid, vec![("job_read", json!({"job": "j1"}))])
            .await;
        ran(&o, 1).await;
        a_word(&o.r, &sid).await;
        let all = stored(&o.r, &sid);
        let shown = all
            .iter()
            .filter(|s| s.contains("token=[redacted:"))
            .count();
        let lost = all.iter().filter(|s| s.contains(LOST)).count();
        let known = given == VALUE;
        assert_eq!((shown > 0, lost > 0), (known, !known), "{given}: {all:?}");
        assert!(
            all.iter().any(|s| s.starts_with("[exit code 0")),
            "how it ended is said: {all:?}"
        );
        is_clean(&o.r, &sid);
    }
}
