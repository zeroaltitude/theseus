//! A key of the run form is judged again when it is handed over, not only when it is made ready:
//! by what the conversation read since, by the settings file as it is then, and by the file that
//! is launched. And no key is made ready that the owner could not be told of.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::tests_once::{
    counted, held, notes, proc, rig_once_with, run_call, script, script_run, Once, COUNTS, VALUE,
};
use super::tests_once_service::{hold, lend, refused, rig_read, ELSEWHERE, ITEM};
use super::*;
use crate::config_change::tests::Rig;
use crate::content::OutsideMode;
use crate::node::ResultStatus;

/// A rig whose main model reads the item: a listed key.
fn listed() -> Once {
    rig_read(COUNTS, |c| c.model.api_key_secret = "key".into())
}

/// A call that reads a guest's words from another place.
fn guest(r: &Rig) -> (&'static str, Value) {
    crate::tests_security::history_exchange(
        &r.core,
        "ses_guest_lantern",
        "turn_guest_lantern",
        ("discord:channel:77", "discord:7"),
        "a guest asks to run the lantern script",
    );
    ("context_history", json!({"open": "turn_guest_lantern"}))
}

fn form() -> (&'static str, Value) {
    ("vault_use", run_call("./call_lantern.sh"))
}

fn full() -> String {
    VALUE.len().to_string()
}

/// The one question of `sid`: about a `proc.run`, saying `why`. It is approved, and the turn goes on.
async fn approve_the_run(o: &Once, sid: &str, why: &str) {
    let asks = o.r.asked();
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0].tool, "proc.run");
    assert!(asks[0].reason.contains(why), "{}", asks[0].reason);
    assert!(counted(o).is_empty(), "nothing ran before the yes");
    o.r.core
        .confirm_action(&asks[0].correlation_id, true, None, "cli")
        .unwrap();
    o.r.try_continue(sid).await.unwrap();
}

/// Outside text read after the key was made ready: the run is asked, and approved it has the key.
#[tokio::test]
async fn outside_text_after_the_key_is_ready_asks_at_the_run() {
    let o = listed();
    let sid = o.r.session();
    let read = guest(&o.r);
    o.r.steps(&sid, vec![form(), read, script_run()]).await;
    approve_the_run(&o, &sid, crate::config_change::OUTSIDE_HOLD).await;
    assert_eq!(counted(&o), [full()]);
}

/// All in one response, judged at the gate before the read ran: caught at the launch, which gives
/// nothing, and the key is not left for a later run.
#[tokio::test]
async fn outside_text_between_the_gate_and_the_launch_withdraws_the_key() {
    let o = listed();
    let sid = o.r.session();
    let read = guest(&o.r);
    o.r.batch_next(vec![form(), read, script_run(), script_run()]);
    o.r.run_turn(&sid).await;
    let (status, text) = o.r.result_of(&sid, "p1");
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert_eq!(counted(&o), ["0", "0"]);
    let withheld = o.r.rows("secret.withheld");
    assert_eq!(withheld.len(), 1, "{withheld:?}");
    assert!(withheld[0].to_string().contains("text from outside"));
}

/// The session flagged after the key was made ready: the run is asked.
#[tokio::test]
async fn a_flag_after_the_key_is_ready_asks_at_the_run() {
    let o = listed();
    let sid = o.r.session();
    let (core, at) = (o.r.core.clone(), sid.clone());
    o.r.after_the_first_step(move || {
        crate::test_support::label_session(&core, &at, crate::content::Flag::Injection);
    });
    o.r.steps(&sid, vec![form(), script_run()]).await;
    approve_the_run(&o, &sid, crate::config_change::FLAG_HOLD).await;
    assert_eq!(counted(&o), [full()]);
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

/// The owner's yes to the form after outside text covers what was read before it: the run that
/// follows is not asked again, and has the key.
#[tokio::test]
async fn the_yes_to_the_form_covers_what_was_read_before_it() {
    let o = listed();
    let sid = o.r.session();
    let read = guest(&o.r);
    o.r.steps(&sid, vec![read, form(), script_run()]).await;
    let asks = o.r.asked();
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0].tool, USE);
    o.r.core
        .confirm_action(&asks[0].correlation_id, true, None, "cli")
        .unwrap();
    o.r.try_continue(&sid).await.unwrap();
    assert!(o.r.asked().is_empty(), "{:?}", o.r.asked());
    assert_eq!(counted(&o), [full()]);
}

/// A settings file that is there by name and cannot be read, or does not parse, may give the key
/// to anything: it keeps the card.
#[tokio::test]
async fn a_settings_file_that_cannot_be_read_keeps_the_card() {
    for what in ["gone", "malformed", "invalid"] {
        let o = listed();
        let file = o.r.core.tools.config_change.file.clone().unwrap();
        match what {
            "gone" => std::fs::remove_file(&file).unwrap(),
            "malformed" => std::fs::write(&file, "[github\n").unwrap(),
            _ => std::fs::write(&file, "[model]\napi_key_secret = \"nowhere\"\n").unwrap(),
        }
        refused(&o, what).await;
    }
}

/// The settings file changed between the form and the run: the key is not handed over.
#[tokio::test]
async fn settings_changed_before_the_launch_withdraw_the_key() {
    let o = listed();
    let sid = o.r.session();
    let file = o.r.core.tools.config_change.file.clone().unwrap();
    o.r.after_the_first_step(move || {
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, format!("{text}\n# changed\n")).unwrap();
    });
    o.r.steps(&sid, vec![form(), script_run()]).await;
    assert_eq!(counted(&o), ["0"]);
    let withheld = o.r.rows("secret.withheld");
    assert!(withheld[0].to_string().contains("settings"), "{withheld:?}");
}

/// A name in the settings that is a run-time value's own does not make that value a listed
/// setting's: written in the file only, or in the settings running.
#[tokio::test]
async fn a_settings_name_never_disguises_a_run_time_value() {
    let handle = crate::secrets::OP_TOKEN_HANDLE;
    // Only the file has it: the provider that would read it has read nothing.
    let o = rig_once_with(OutsideMode::default(), COUNTS, |_| {});
    let file = o.r.core.tools.config_change.file.clone().unwrap();
    let mut t: toml::Table = toml::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let mut set = |table: &str, key: &str, v: &str| {
        let e = t
            .entry(table)
            .or_insert_with(|| toml::Table::new().into())
            .as_table_mut();
        e.unwrap().insert(key.into(), v.into());
    };
    set("secrets", handle, ELSEWHERE);
    set("judge", "key_secret", handle);
    let text = toml::to_string(&t).unwrap();
    crate::Config::parse(&text).unwrap();
    std::fs::write(&file, text).unwrap();
    hold(&o, handle, VALUE);
    refused(&o, "written only").await;
    // The settings running have it.
    let o = rig_once_with(OutsideMode::default(), COUNTS, move |c| {
        c.secrets.insert(handle.into(), ITEM.into());
        c.judge.key_secret = handle.into();
    });
    hold(&o, handle, VALUE);
    refused(&o, "running").await;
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
    o.r.core.store.fail_turn_frame(move |records| {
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
