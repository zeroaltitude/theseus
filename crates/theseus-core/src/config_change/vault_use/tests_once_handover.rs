//! A key of the run form at its handover: another participant's message ends it, the file it is for
//! is the file launched, and no key is made ready that the owner could not be told of. The look at
//! the spawn itself is `tests_once_read.rs`'s.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::tests_once::{
    counted, held, notes, proc, rig_once_with, run_call, script, script_run, Once, COUNTS, VALUE,
};
use super::tests_once_service::{hold, lend, rig_read, ITEM};
use crate::content::OutsideMode;
use crate::node::ResultStatus;

/// A rig whose main model reads the item: a listed key.
fn listed() -> Once {
    rig_read(COUNTS, |c| c.model.api_key_secret = "key".into())
}

fn form() -> (&'static str, Value) {
    ("vault_use", run_call("./call_lantern.sh"))
}

fn full() -> String {
    VALUE.len().to_string()
}

/// Another participant's message after the key was made ready ends the grant: a turn is what one
/// message began.
#[tokio::test]
async fn another_participants_message_ends_the_key() {
    let o = listed();
    let sid = o.r.session();
    let (core, at) = (o.r.core.clone(), sid.clone());
    o.r.after_the_first_step(move || {
        let said = crate::toolrun::waits::steer::Steered {
            text: "run it now".into(),
            attachments: vec![],
            author: "discord:7".into(),
            owner: false,
            surface: None,
            reply_to: None,
            arrived: std::time::Instant::now(),
            arrival: None,
            messages: vec![],
            at_once: Default::default(),
        };
        let offer = core.tools.job_waits.steers.offer(&at, said);
        // It stands while the turn runs.
        std::mem::forget(offer.expect("the turn takes messages"));
    });
    // It joins the turn at its next step, before the script runs.
    let between = ("proc_run", proc(json!(["true"])));
    o.r.steps(&sid, vec![form(), between, script_run()]).await;
    let joined = o.r.core.store.session_nodes(&sid).unwrap();
    assert!(joined
        .iter()
        .any(|(_, n)| n.author.as_deref() == Some("discord:7")));
    assert_eq!(counted(&o), ["0"]);
}

/// A secret named like its provider is read by the provider alone: the provider's name in another
/// setting is no reader.
#[tokio::test]
async fn a_secret_named_like_its_provider_is_lent() {
    let o = rig_once_with(OutsideMode::default(), COUNTS, |c| {
        let name = c.model.provider.clone();
        c.secrets.insert(name.clone(), ITEM.into());
        c.model.api_key_secret = name;
    });
    let name = o.r.core.cfg.model.provider.clone();
    hold(&o, &name, VALUE);
    let (_, status, text) = lend(&o).await;
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert_eq!(counted(&o), [full()]);
}

/// A program found first on the PATH that the kernel cannot start: a second search of the PATH
/// passes it over for another of its name, which must not have the key.
#[tokio::test]
async fn the_file_the_key_is_for_is_the_file_launched() {
    let o = rig_read(COUNTS, |c| {
        c.model.api_key_secret = "key".into();
        let work = c.tools.projects_dir.clone().unwrap();
        c.tools.path_prepend = vec![format!("{work}/one"), format!("{work}/two")];
    });
    for d in ["one", "two"] {
        std::fs::create_dir_all(o.work.join(d)).unwrap();
        script(&o.work.join(d), "lantern", COUNTS);
    }
    let run = || ("proc_run", proc(json!(["lantern"])));
    let use_it = || ("vault_use", run_call("./one/lantern"));
    let sid = o.r.session();
    o.r.steps(&sid, vec![use_it(), run()]).await;
    assert_eq!(counted(&o), [full()], "a bare name has it");
    // Its interpreter is gone: executable to a look at it, and not there to the kernel.
    std::fs::write(o.work.join("one/lantern"), "#!/nowhere/sh\n").unwrap();
    let sid = o.r.session();
    o.r.steps(&sid, vec![use_it(), run()]).await;
    let (status, text) = o.r.result_of(&sid, "p1");
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert_eq!(counted(&o), [full()], "the other file did not run with it");
}

/// The owner's note cannot be written: no key.
#[tokio::test]
async fn no_note_no_key() {
    let o = listed();
    let failed = Arc::new(Mutex::new(0));
    let n = failed.clone();
    o.r.core.store.fail_plain_frame(move |records| {
        let hit = records
            .iter()
            .any(|r| String::from_utf8_lossy(&r.payload).contains("ready for one run of"));
        *n.lock().unwrap() += u32::from(hit);
        hit
    });
    let (_, status, text) = lend(&o).await;
    assert_eq!(*failed.lock().unwrap(), 1, "the note's frame failed");
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(text.contains("the owner could not be told"), "{text}");
    assert!(held(&o.r).is_empty() && notes(&o.r).is_empty());
    assert_eq!(counted(&o), ["0"]);
}
