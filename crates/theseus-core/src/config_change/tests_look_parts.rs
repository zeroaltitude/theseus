//! `look.theseus`'s `process` and `log` parts played through the whole core (the owner's amendment to #230,
//! 2026-12-05), on the settings rig with stand-ins for the two programs they ask: the owner's own turn looks at the
//! daemon's process and at its journal and is asked nothing; a task is refused in the tool's own words and no
//! program runs; each program is run with the fixed argument list and none of the daemon's environment; and a
//! program that gives no answer is said in the part's place. The words themselves are
//! `look/theseus/tests_parts.rs`; the outside-text hold is `tests_quiet.rs`.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::json;

use super::tests::{rig, Rig};
use super::tests_look::everything;
use crate::look::System;
use crate::node::ResultStatus;

/// A script, as a program.
fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

const UNIT: &str = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/theseusd.service\n";

/// The rig, its two programs replaced: `systemctl` answers a unit's four properties and logs its arguments and how
/// many variables named like the canary it was given; `journalctl` logs the same and prints `journal`.
fn rig_with_programs(journal: &str) -> (Rig, tempfile::TempDir) {
    let r = rig();
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().display();
    std::fs::write(d.path().join("journal.txt"), journal).unwrap();
    std::fs::write(d.path().join("cgroup"), UNIT).unwrap();
    let log = |p: &str| {
        format!("printf '%s\\n' \"$*\" >> '{dir}/{p}.argv'; set | grep -c CANARY >> '{dir}/{p}.canary';")
    };
    let systemctl = script(
        d.path(),
        "systemctl",
        &format!(
            "{} printf 'ActiveState=active\\nSubState=running\\nActiveEnterTimestamp=Fri 2026-12-04 14:40:50 MST\\nNRestarts=0\\n'",
            log("systemctl")
        ),
    );
    let journalctl = script(
        d.path(),
        "journalctl",
        &format!("{} cat '{dir}/journal.txt'", log("journalctl")),
    );
    r.core.tools.look.set_system(System {
        systemctl,
        journalctl,
        cgroup: d.path().join("cgroup"),
        wait: Duration::from_secs(10),
    });
    (r, d)
}

fn argv(d: &tempfile::TempDir, program: &str) -> String {
    std::fs::read_to_string(d.path().join(format!("{program}.argv")))
        .unwrap()
        .trim()
        .to_string()
}

/// The owner's own clean turn asks for the daemon as a process: it is asked nothing, `systemctl` is asked four
/// properties of the one unit this process runs in, and no environment reaches the program, the answer or the record.
#[tokio::test]
async fn the_owner_looks_at_the_process_and_is_asked_nothing() {
    std::env::set_var("THESEUS_PROCESS_PART_CANARY", "ENV-CANARY-77c1e0");
    let (r, d) = rig_with_programs("");
    let sid = r.session();
    r.turn_with("look_theseus", &sid, json!({"what": ["process"]}))
        .await;
    let (status, text) = r.result(&sid);
    assert_eq!(status, ResultStatus::Ok, "{text}");
    let pid = format!("- pid {} · up ", std::process::id());
    for part in [
        "Process:\n",
        pid.as_str(),
        " · memory ",
        "- binary: ",
        "- build: Theseus ",
        "- unit: theseusd.service · active (running) · last start Fri 2026-12-04 14:40:50 MST · restarted 0 time(s) by systemd",
    ] {
        assert!(text.contains(part), "{part} in {text}");
    }
    assert!(
        !text.contains("Profiles") && !text.contains("Journal"),
        "{text}"
    );
    assert!(r.asked().is_empty(), "no card: {:?}", r.asked());
    assert_eq!(
        argv(&d, "systemctl"),
        "--user --no-pager show -p ActiveState -p SubState -p ActiveEnterTimestamp -p NRestarts -- theseusd.service"
    );
    assert_eq!(
        std::fs::read_to_string(d.path().join("systemctl.canary"))
            .unwrap()
            .trim(),
        "0",
        "the program was given the daemon's environment"
    );
    assert!(
        !d.path().join("journalctl.argv").exists(),
        "the journal was not asked for"
    );
    let all = everything(&r, &sid);
    assert!(
        !all.contains("ENV-CANARY-77c1e0") && !all.contains("THESEUS_PROCESS_PART_CANARY"),
        "the environment reached the record"
    );
}

/// The journal: the owner's turn names the window, the program gets the fixed argument list, and the newest lines
/// that match are said with what was read.
#[tokio::test]
async fn the_owner_reads_the_journal_and_is_asked_nothing() {
    std::env::set_var("THESEUS_LOG_PART_CANARY", "ENV-CANARY-9b2d41");
    let journal = "\
2026-12-05T09:00:00-0700 host theseusd[77]: started\n\
2026-12-05T09:01:00-0700 host theseusd[77]: ERROR first\n\
2026-12-05T09:02:00-0700 host theseusd[77]: info between\n\
2026-12-05T09:03:00-0700 host theseusd[77]: ERROR second\n\
2026-12-05T09:04:00-0700 host theseusd[77]: ERROR third\n";
    let (r, d) = rig_with_programs(journal);
    let sid = r.session();
    r.turn_with(
        "look_theseus",
        &sid,
        json!({"what": ["log"], "since": "30m", "match": "ERROR", "limit": 2}),
    )
    .await;
    let (status, text) = r.result(&sid);
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert!(
        text.contains("5 lines read, 3 hold \"ERROR\", the newest 2 oldest first:\n"),
        "{text}"
    );
    assert!(
        text.contains("ERROR second\n") && text.contains("ERROR third\n"),
        "{text}"
    );
    assert!(
        !text.contains("ERROR first") && !text.contains("info between"),
        "{text}"
    );
    assert!(text.contains("[2 of 3 shown;"), "{text}");
    assert!(r.asked().is_empty(), "no card: {:?}", r.asked());
    let args = argv(&d, "journalctl");
    assert!(
        args.starts_with(
            "--user --no-pager --quiet --output=short-iso -u theseus* -n 5000 --since "
        ) && args.ends_with(" UTC"),
        "{args}"
    );
    assert!(
        !args.contains("ERROR"),
        "the filter is not the program's: {args}"
    );
    assert_eq!(
        std::fs::read_to_string(d.path().join("journalctl.canary"))
            .unwrap()
            .trim(),
        "0"
    );
    assert!(
        !d.path().join("systemctl.argv").exists(),
        "the unit was not asked for"
    );
    // The result's meta says how many.
    let nodes = r.core.store.session_nodes(&sid).unwrap();
    let meta = nodes
        .iter()
        .find_map(|(_, n)| match &n.body {
            crate::node::Body::ToolResult { tool, meta, .. } if tool == "look.theseus" => {
                Some(meta.clone())
            }
            _ => None,
        })
        .expect("the result");
    assert_eq!(meta["look"], "look.theseus");
    assert_eq!(meta["log"], json!({"read": 5, "matched": 3, "shown": 2}));
    let all = everything(&r, &sid);
    assert!(
        !all.contains("ENV-CANARY-9b2d41") && !all.contains("THESEUS_LOG_PART_CANARY"),
        "the environment reached the record"
    );
}

/// The parts keep their order when several are asked, and the default look is as it was.
#[tokio::test]
async fn the_parts_come_in_their_order_and_the_default_look_is_unchanged() {
    let (r, d) = rig_with_programs("2026-12-05T09:00:00-0700 host theseusd[77]: started\n");
    let sid = r.session();
    r.turn_with(
        "look_theseus",
        &sid,
        json!({"what": ["log", "process", "build"]}),
    )
    .await;
    let (status, text) = r.result(&sid);
    assert_eq!(status, ResultStatus::Ok, "{text}");
    let at = |p: &str| text.find(p).unwrap_or_else(|| panic!("{p} in {text}"));
    assert!(
        at("Build:") < at("Process:") && at("Process:") < at("Journal of the theseus user units")
    );
    let sid = r.session();
    r.turn_with("look_theseus", &sid, json!({})).await;
    let (status, text) = r.result(&sid);
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert!(
        text.contains("Profiles") && text.contains("Build:"),
        "{text}"
    );
    assert!(
        !text.contains("Process:") && !text.contains("Journal of"),
        "{text}"
    );
    // The default look ran no program: each was asked once, by the first turn.
    assert_eq!(argv(&d, "systemctl").lines().count(), 1);
    assert_eq!(argv(&d, "journalctl").lines().count(), 1);
}

/// A program that gives no answer is said in the part's place, in a line, and the rest of the call is answered.
#[tokio::test]
async fn a_program_that_gives_no_answer_is_said_in_words() {
    let r = rig();
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("cgroup"), UNIT).unwrap();
    let broken = script(
        d.path(),
        "broken",
        "echo 'Failed to connect to bus: No medium found' >&2; echo 'INVENTED-STDOUT-WORDS'; exit 1",
    );
    r.core.tools.look.set_system(System {
        systemctl: broken.clone(),
        journalctl: d.path().join("not-here"),
        cgroup: d.path().join("cgroup"),
        wait: Duration::from_secs(10),
    });
    let sid = r.session();
    r.turn_with(
        "look_theseus",
        &sid,
        json!({"what": ["build", "process", "log"]}),
    )
    .await;
    let (status, text) = r.result(&sid);
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert!(text.contains("Build:"), "{text}");
    assert!(
        text.contains("- unit: theseusd.service (its state is not known: systemctl stopped: Failed to connect to bus: No medium found)"),
        "{text}"
    );
    assert!(
        text.contains(
            "Journal of the theseus user units: not read, journalctl is not on this machine."
        ),
        "{text}"
    );
    assert!(!text.contains("INVENTED-STDOUT-WORDS"), "{text}");
    // Run by no unit, the process says so and asks no program.
    std::fs::write(
        d.path().join("cgroup"),
        "0::/user.slice/user-1000.slice/session-3.scope\n",
    )
    .unwrap();
    let sid = r.session();
    r.turn_with("look_theseus", &sid, json!({"what": ["process"]}))
        .await;
    let (_, text) = r.result(&sid);
    assert!(
        text.contains("- unit: not run by a systemd user unit (a shell or a session started it)"),
        "{text}"
    );
}

/// A task's session is refused in the tool's own words, and no program runs for it.
#[tokio::test]
async fn a_task_is_not_given_the_process_or_the_journal() {
    let (r, d) = rig_with_programs("secret-looking journal line\n");
    let parent = r.session();
    let mut rec =
        crate::session::SessionRecord::new(theseus_protocol::SessionKind::Conversation, None);
    rec.task = Some(crate::session::TaskOf {
        parent_session: parent,
        parent_execution: "exe_x".into(),
        by: "tool_x".into(),
        target: None,
        arrangement: None,
        check: None,
        notify_done: false,
    });
    r.core.store.put_session(&rec.session_id, &rec).unwrap();
    r.turn_with(
        "look_theseus",
        &rec.session_id,
        json!({"what": ["process", "log"]}),
    )
    .await;
    let (status, text) = r.result(&rec.session_id);
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(
        text.contains("look.theseus is not for a task's session"),
        "{text}"
    );
    assert!(
        !text.contains("secret-looking journal line") && !text.contains("Process:"),
        "{text}"
    );
    assert!(
        !d.path().join("systemctl.argv").exists() && !d.path().join("journalctl.argv").exists(),
        "a program ran for a refused call"
    );
}

/// A bad call is the model's mistake, said in words and not run: a window without its part, a limit past the
/// ceiling, a span that is not one, a key no one asks with.
#[tokio::test]
async fn a_bad_call_is_refused_in_words_and_runs_nothing() {
    let (r, d) = rig_with_programs("INVENTED-JOURNAL-LINE\n");
    for bad in [
        json!({"since": "1h"}),
        json!({"what": ["process"], "match": "x"}),
        json!({"what": ["log"], "limit": 501}),
        json!({"what": ["log"], "since": "yesterday"}),
        json!({"what": ["log"], "match": ""}),
        json!({"what": ["log", "proposals"], "limit": 5}),
        json!({"what": ["log"], "unit": "other.service"}),
        json!({"what": ["log"], "env": true}),
        json!({"what": ["journal"]}),
    ] {
        let sid = r.session();
        r.turn_with("look_theseus", &sid, bad.clone()).await;
        let (status, text) = r.result(&sid);
        assert_eq!(status, ResultStatus::Error, "{bad}: {text}");
        assert!(!text.contains("INVENTED-JOURNAL-LINE"), "{bad}: {text}");
    }
    assert!(
        !d.path().join("journalctl.argv").exists(),
        "a program ran for a bad call"
    );
}
