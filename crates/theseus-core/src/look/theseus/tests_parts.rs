//! `look.theseus`'s `process` and `log` parts (the owner's amendment to #230, 2026-12-05): what they are asked, the
//! argument list of the programs they run, their words, and what is masked, cleaned, cut and never shown. The whole
//! core playing them, behind the wall, is `config_change/tests_look_parts.rs`.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::json;

use super::journal::{self, LogAsk, Since};
use super::process;
use super::system::{self, Failed, System};
use super::*;
use crate::scrub::{Cuts, Scrubber};

// ------------------------------------------------------------------ what is asked

/// `process` and `log` are parts that may be named and are not part of "everything", and keep the look's order.
#[test]
fn process_and_log_are_askable_and_not_in_the_default() {
    assert!(!PARTS.contains(&"process") && !PARTS.contains(&"log"));
    assert_eq!(parts_of(&json!({})).unwrap(), PARTS.to_vec());
    assert_eq!(
        parts_of(&json!({"what": ["log", "process", "build"]})).unwrap(),
        ["build", "process", "log"]
    );
    assert_eq!(parts_of(&json!({"what": ["log"]})).unwrap(), ["log"]);
    let e = parts_of(&json!({"what": ["journal"]})).unwrap_err();
    assert!(e.contains("process, log, view"), "{e}");
}

/// `since`, `match` and `limit` mean something for `log`, and a call that gives them without naming it is refused;
/// `limit` is a page of proposals or of lines, so a call that names both parts and gives it is refused too.
#[test]
fn the_logs_window_is_checked_and_shares_limit_with_proposals_only_one_at_a_time() {
    let ask = |v: serde_json::Value| ask_of(&v).and_then(|_| log_ask_of(&v));
    let a = ask(json!({"what": ["log"]})).unwrap().unwrap();
    assert_eq!(
        (a.since, a.contains.as_deref(), a.limit),
        (None, None, journal::DEFAULT)
    );
    let a = ask(json!({"what": ["log"], "since": "2h", "match": " ERROR ", "limit": 500}))
        .unwrap()
        .unwrap();
    assert_eq!(
        (a.since, a.contains.as_deref(), a.limit),
        (Some(Since::Ago(7200)), Some("ERROR"), 500)
    );
    assert!(
        ask(json!({"what": ["build"]})).unwrap().is_none(),
        "no log asked, no window"
    );
    for bad in [
        json!({"what": ["log"], "limit": 0}),
        json!({"what": ["log"], "limit": 501}),
        json!({"what": ["log"], "since": "yesterday"}),
        json!({"what": ["log"], "match": ""}),
        json!({"what": ["log"], "match": "x".repeat(201)}),
        json!({"what": ["build"], "since": "1h"}),
        json!({"what": ["build"], "match": "x"}),
        json!({"since": "1h"}),
        json!({"what": ["process"], "limit": 5}),
        json!({"what": ["log", "proposals"], "limit": 5}),
        json!({"what": ["log"], "min_confidence": 0.5}),
        json!({"what": ["log"], "env": true}),
    ] {
        assert!(ask(bad.clone()).is_err(), "{bad}");
    }
    // Proposals keep their own page and ceiling, and a log call is not held to it.
    assert!(ask(json!({"what": ["proposals"], "limit": 101})).is_err());
    assert!(ask(json!({"what": ["proposals"], "limit": 100})).is_ok());
    assert!(ask(json!({"what": ["log", "proposals"]})).is_ok());
    assert!(ask(json!({"what": ["log"], "limit": 300})).is_ok());
}

/// The schema names the parts and the window, and nothing that would ask for an environment.
#[test]
fn the_schema_offers_the_parts_and_the_window() {
    let s = schema();
    let what = s["properties"]["what"]["items"]["enum"].to_string();
    assert!(
        what.contains("\"process\"") && what.contains("\"log\""),
        "{what}"
    );
    for k in ["since", "match", "limit", "min_confidence"] {
        assert!(s["properties"].get(k).is_some(), "{k}");
    }
    for never in ["env", "environ", "environment", "unit", "command"] {
        assert!(s["properties"].get(never).is_none(), "{never}");
    }
    assert_eq!(s["additionalProperties"], false);
    for k in ["oneOf", "anyOf", "allOf"] {
        assert!(s.get(k).is_none(), "{k}");
    }
}

// ------------------------------------------------------------------ since

/// A duration is a count and a unit, a time is a date with an optional clock, in UTC; anything else is refused in
/// words that give the shape back and never a control character.
#[test]
fn since_is_a_duration_or_a_time_in_utc() {
    for (text, secs) in [
        ("90s", 90),
        (" 30m ", 1_800),
        ("2h", 7_200),
        ("1d", 86_400),
        ("1w", 604_800),
    ] {
        assert_eq!(journal::since_of(text).unwrap(), Since::Ago(secs), "{text}");
    }
    for (text, utc) in [
        ("2026-12-05", "2026-12-05 00:00:00Z"),
        ("2026-12-05 09:00", "2026-12-05 09:00:00Z"),
        ("2026-12-05T09:00:30Z", "2026-12-05 09:00:30Z"),
        ("2026-12-05 23:59:59", "2026-12-05 23:59:59Z"),
    ] {
        let Since::At(t) = journal::since_of(text).unwrap() else {
            panic!("{text} is a moment");
        };
        assert_eq!(theseus_tools::sys::utc(t), utc, "{text}");
    }
    assert_eq!(
        journal::since_of("2026-12-05 09:00").unwrap(),
        Since::At(1_796_461_200)
    );
    for bad in [
        "",
        "m",
        "0m",
        "-5m",
        "5x",
        "abc",
        "2026-13-01",
        "2026-00-10",
        "1969-12-31",
        "2026-12-05 25:00",
        "2026-12-05 09",
        "2026-12-05 09:60",
        "2026-12-05 09:00:00:00",
        "2026-12-05-01",
        "99999999999999999999d",
        "18446744073709551615w",
    ] {
        let e = journal::since_of(bad).unwrap_err();
        assert!(e.contains("is neither") && e.contains("30m"), "{bad}: {e}");
    }
    let e = journal::since_of("a\nb\u{1b}[31m").unwrap_err();
    assert!(!e.chars().any(char::is_control), "{e:?}");
}

/// The instant of a `since` is never before the epoch, whatever span was asked.
#[test]
fn a_since_is_an_instant_not_before_the_epoch() {
    assert_eq!(journal::since_secs(Since::Ago(1_800), 10_000), 8_200);
    assert_eq!(journal::since_secs(Since::Ago(1_800), 100), 0);
    assert_eq!(journal::since_secs(Since::Ago(u64::MAX), 100), 0);
    assert_eq!(journal::since_secs(Since::At(5), 100), 5);
}

/// The journal's program gets a fixed argument list: only the instant and the count are computed, and nothing a
/// model typed is a word of it (the function takes no text).
#[test]
fn the_journals_argument_list_is_fixed() {
    assert_eq!(
        journal::journal_args(None),
        [
            "--user",
            "--no-pager",
            "--quiet",
            "--output=short-iso",
            "-u",
            "theseus*",
            "-n",
            "5000"
        ]
    );
    let a = journal::journal_args(Some(1_796_461_200));
    assert_eq!(a.len(), 10);
    assert_eq!(a[8..].to_vec(), ["--since", "2026-12-05 09:00:00 UTC"]);
}

// ------------------------------------------------------------------ the journal's words

const NOW: i64 = 1_796_464_800; // 2026-12-05 10:00:00Z

fn plain(s: &str) -> String {
    s.to_string()
}

fn lines(n: usize) -> String {
    (0..n)
        .map(|i| {
            format!(
                "2026-12-05T09:{:02}:{:02}-0700 host theseusd[77]: line {i}\n",
                i / 60 % 60,
                i % 60
            )
        })
        .collect()
}

fn asked(since: Option<Since>, contains: Option<&str>, limit: u32) -> LogAsk {
    LogAsk {
        since,
        contains: contains.map(str::to_string),
        limit,
    }
}

fn say(raw: &str, ask: &LogAsk) -> (String, serde_json::Value) {
    journal::words(raw, ask, NOW, &plain, &Cuts::none())
}

/// The newest `limit` lines are shown, oldest first, after a header that says what was read and what is shown.
#[test]
fn the_newest_lines_are_shown_oldest_first_and_the_rest_is_counted() {
    let (t, meta) = say(&lines(10), &asked(None, None, 3));
    let mut it = t.lines();
    assert_eq!(
        it.next().unwrap(),
        "Journal of the theseus user units: 10 lines read, the newest 3 oldest first:"
    );
    let shown: Vec<&str> = it.by_ref().take(3).collect();
    assert!(
        shown[0].ends_with("line 7")
            && shown[1].ends_with("line 8")
            && shown[2].ends_with("line 9"),
        "{shown:?}"
    );
    assert_eq!(
        it.next().unwrap(),
        "[3 of 10 shown; `limit` (to 500), `since` or `match` narrow it]"
    );
    assert_eq!(it.next(), None);
    assert_eq!(meta, json!({"read": 10, "matched": 10, "shown": 3}));
    // All of them fit: no footer.
    let (t, _) = say(&lines(2), &asked(None, None, 100));
    assert_eq!(t.lines().count(), 3, "{t}");
    assert!(
        t.contains("2 lines read, the newest 2 oldest first:"),
        "{t}"
    );
}

/// `match` is a substring of the line, read before the limit: the newest `limit` of those that hold it.
#[test]
fn match_filters_before_the_limit_and_case_matters() {
    let raw = "a ERROR one\nb info two\nc ERROR three\nd info four\ne ERROR five\nf error six\n";
    let (t, meta) = say(raw, &asked(None, Some("ERROR"), 2));
    assert!(
        t.starts_with("Journal of the theseus user units: 6 lines read, 3 hold \"ERROR\", the newest 2 oldest first:\n"),
        "{t}"
    );
    assert!(t.contains("c ERROR three\ne ERROR five\n"), "{t}");
    assert!(
        !t.contains("a ERROR one") && !t.contains("error six"),
        "{t}"
    );
    assert!(t.contains("[2 of 3 shown;"), "{t}");
    assert_eq!(meta, json!({"read": 6, "matched": 3, "shown": 2}));
    let (t, meta) = say(raw, &asked(None, Some("nothing like it"), 10));
    assert!(
        t.contains("6 lines read, 0 hold \"nothing like it\", none to show."),
        "{t}"
    );
    assert_eq!(meta["matched"], 0);
}

/// A known value is masked, and `match` cannot be used to find one: it is read on the masked text.
#[test]
fn a_known_value_is_masked_and_match_cannot_find_it() {
    const V: &str = "kqzv-0417-wjxp-9932-hmfb";
    let scrubber = Scrubber::with_values(vec![(V.into(), "lantern_key".into())]);
    let (scrub, cuts) = (|s: &str| scrubber.scrub(s).0, scrubber.cuts());
    let raw =
        format!("2026-12-05T09:00:00-0700 host theseusd[77]: token {V} refused\nother line\n");
    let go = |c: Option<&str>| journal::words(&raw, &asked(None, c, 10), NOW, &scrub, &cuts);
    let (t, _) = go(None);
    assert!(t.contains("token [redacted:lantern_key] refused"), "{t}");
    assert!(!t.contains(V), "{t}");
    for probe in [V, "kqzv", "9932-hmfb", "token kqzv"] {
        let (t, meta) = go(Some(probe));
        assert_eq!(meta["matched"], 0, "{probe}: {t}");
        assert!(!t.contains(V) && !t.contains("refused"), "{probe}: {t}");
    }
    // What the mask put there is what there is to find.
    let (_, meta) = go(Some("[redacted:lantern_key]"));
    assert_eq!(meta["matched"], 1);
}

/// A line cannot add a line, move the cursor or colour what follows: each control character is a space.
#[test]
fn control_characters_cannot_add_a_line_or_colour_the_rest() {
    let raw = "2026-12-05T09:00:00-0700 host theseusd[77]: a\u{1b}[31mred\rb\u{7}c\td\n";
    let (t, meta) = say(raw, &asked(None, None, 10));
    assert!(!t.chars().any(|c| c != '\n' && c.is_control()), "{t:?}");
    assert!(t.contains("a [31mred b c d"), "{t:?}");
    assert_eq!(t.lines().count(), 2, "{t:?}");
    assert_eq!(meta["shown"], 1);
}

/// A known value that holds a line break or a tab is masked before the journal is split into lines and cleaned: it
/// is one value over two lines, and its pieces are in no answer and cannot be searched for.
#[test]
fn a_known_value_with_a_line_break_or_a_tab_is_masked_before_the_text_is_split_or_cleaned() {
    const V: &str = "-----BEGIN KEY-----\nMIIEvQIBADANBg\t-----END KEY-----";
    let scrubber = Scrubber::with_values(vec![(V.into(), "pem".into())]);
    let (scrub, cuts) = (|s: &str| scrubber.scrub(s).0, scrubber.cuts());
    let raw = format!("2026-12-05T09:00:00-0700 host theseusd[77]: key {V} refused\nnext line\n");
    let (t, meta) = journal::words(&raw, &asked(None, None, 10), NOW, &scrub, &cuts);
    assert!(t.contains("key [redacted:pem] refused"), "{t}");
    for part in ["BEGIN KEY", "MIIEvQ", "END KEY"] {
        assert!(!t.contains(part), "{part}: {t}");
    }
    assert_eq!(meta["read"], 2, "{t}");
    for probe in ["MIIEvQ", "BEGIN KEY", "END KEY-----"] {
        let (_, meta) = journal::words(&raw, &asked(None, Some(probe), 10), NOW, &scrub, &cuts);
        assert_eq!(meta["matched"], 0, "{probe}");
    }
}

/// A line is cut to 500 characters and marked; a line that was shorter is whole.
#[test]
fn a_long_line_is_cut_and_marked() {
    let raw = format!("{}\nshort\n", "x".repeat(1_200));
    let (t, _) = say(&raw, &asked(None, None, 10));
    let long = t.lines().nth(1).unwrap();
    assert_eq!(long.chars().count(), 501, "{}", long.len());
    assert!(long.ends_with('…'));
    assert_eq!(t.lines().nth(2).unwrap(), "short");
}

/// All the lines shown are held to 40,000 characters: the older ones go, and the words say how many.
#[test]
fn the_total_is_bounded_and_says_which_were_left_out() {
    let raw: String = (0..120)
        .map(|i| format!("L{i:03} {}\n", "y".repeat(480)))
        .collect();
    let (t, meta) = say(&raw, &asked(None, None, 120));
    assert!(t.chars().count() < 41_000, "{}", t.chars().count());
    let shown = meta["shown"].as_u64().unwrap();
    assert!(shown < 120 && shown > 70, "{shown}");
    assert!(
        t.contains("L119 ") && !t.contains("L000 "),
        "newest kept, oldest left out"
    );
    assert!(
        t.contains(&format!(
            "[{shown} of 120 shown, {} of the older ones left out to fit 40,000 characters;",
            120 - shown
        )),
        "{t}"
    );
}

/// The journal's own banners are not lines, and an empty journal is said to be one.
#[test]
fn the_programs_banners_are_not_lines_and_an_empty_journal_says_so() {
    let (t, meta) = say("-- No entries --\n", &asked(None, None, 10));
    assert_eq!(t, "Journal of the theseus user units: no lines.\n");
    assert_eq!(meta, json!({"read": 0, "matched": 0, "shown": 0}));
    let (t, _) = say("", &asked(None, None, 10));
    assert_eq!(t, "Journal of the theseus user units: no lines.\n");
    let raw = "-- Journal begins at Sat 2026-12-05 08:00:00 MST. --\nreal line\n\n";
    let (t, meta) = say(raw, &asked(None, None, 10));
    assert_eq!(meta["read"], 1, "{t}");
    assert!(
        t.contains("real line") && !t.contains("Journal begins"),
        "{t}"
    );
}

/// What the program was limited to is said: with 5,000 lines read, the call looked at no more than the newest.
#[test]
fn the_newest_five_thousand_are_said_to_be_all_it_reads() {
    let (t, meta) = say(&lines(journal::FETCH), &asked(None, None, 1));
    assert!(
        t.contains("5,000 lines read (the newest 5,000, which is all it reads: `since` narrows it), the newest 1 oldest first:"),
        "{t}"
    );
    assert_eq!(meta["read"], 5_000);
    let (t, _) = say(&lines(journal::FETCH - 1), &asked(None, None, 1));
    assert!(!t.contains("which is all it reads"), "{t}");
}

/// A `since` is said as the instant it was and how long ago that is.
#[test]
fn a_since_is_worded_with_its_instant_and_its_age() {
    let (t, _) = say(&lines(1), &asked(Some(Since::Ago(1_800)), None, 10));
    assert!(
        t.starts_with("Journal of the theseus user units, since 2026-12-05 09:30:00Z (30 min ago): 1 line read"),
        "{t}"
    );
    let (t, _) = say("", &asked(Some(Since::At(1_796_461_200)), None, 10));
    assert_eq!(
        t,
        "Journal of the theseus user units, since 2026-12-05 09:00:00Z (1 h ago): no lines.\n"
    );
}

// ------------------------------------------------------------------ the unit

const SHOW: &str = "NRestarts=0\nActiveState=active\nSubState=running\nActiveEnterTimestamp=Fri 2026-12-04 14:40:50 MST\n";

#[test]
fn the_unit_is_read_from_the_cgroup_and_only_when_plain() {
    let under = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/theseusd.service\n";
    assert_eq!(process::unit_of(under).as_deref(), Some("theseusd.service"));
    // A service that delegates a cgroup of its own: the unit is the service, not the sub-cgroup.
    let sub = format!("{}/jobs/job-1\n", under.trim_end());
    assert_eq!(process::unit_of(&sub).as_deref(), Some("theseusd.service"));
    // cgroup v1 lines; the first that names one.
    let v1 = "12:memory:/user.slice/theseus-x@7.service\n1:name=systemd:/user.slice/theseus-x@7.service\n";
    assert_eq!(process::unit_of(v1).as_deref(), Some("theseus-x@7.service"));
    for none in [
        // a session, a scope, the user manager alone, nothing
        "0::/user.slice/user-1000.slice/session-3.scope\n",
        "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-x.scope\n",
        "0::/user.slice/user-1000.slice/user@1000.service\n",
        "0::/\n",
        "",
        // a name that is not plain is never handed to systemctl
        "0::/user.slice/-x.service\n",
        "0::/user.slice/a b.service\n",
        "0::/user.slice/a;b.service\n",
        "0::/user.slice/a$(b).service\n",
    ] {
        assert_eq!(process::unit_of(none), None, "{none:?}");
    }
    let long = format!("0::/user.slice/{}.service\n", "a".repeat(130));
    assert_eq!(process::unit_of(&long), None);
}

#[test]
fn systemctl_is_asked_four_properties_of_one_unit_and_nothing_else() {
    assert_eq!(
        process::show_args("theseusd.service"),
        [
            "--user",
            "--no-pager",
            "show",
            "-p",
            "ActiveState",
            "-p",
            "SubState",
            "-p",
            "ActiveEnterTimestamp",
            "-p",
            "NRestarts",
            "--",
            "theseusd.service"
        ]
    );
    assert_eq!(process::property(SHOW, "ActiveState"), Some("active"));
    assert_eq!(process::property(SHOW, "Active"), None, "a key is whole");
    assert_eq!(process::property("ActiveState=\n", "ActiveState"), None);
    assert_eq!(process::property("", "NRestarts"), None);
}

#[test]
fn the_unit_line_says_state_last_start_and_restarts() {
    assert_eq!(
        process::unit_line("theseusd.service", SHOW),
        "theseusd.service · active (running) · last start Fri 2026-12-04 14:40:50 MST · restarted 0 time(s) by systemd"
    );
    assert_eq!(
        process::unit_line("x.service", "ActiveState=inactive\n"),
        "x.service · inactive"
    );
    assert_eq!(
        process::unit_line("x.service", ""),
        "x.service · state not given"
    );
    // What the program said is one short line, whatever it held.
    let l = process::unit_line(
        "x.service",
        "ActiveState=a\u{1b}[31m\nSubState=b\r\nNRestarts=3\n",
    );
    assert!(!l.chars().any(char::is_control), "{l:?}");
}

// ------------------------------------------------------------------ the programs

/// A stand-in program: a script.
fn stand_in(dir: &Path, name: &str, body: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

async fn run_script(body: &str, wait_ms: u64) -> Result<String, Failed> {
    let d = tempfile::tempdir().unwrap();
    let p = stand_in(d.path(), "prog", body);
    system::run(&p, &[], Duration::from_millis(wait_ms)).await
}

#[tokio::test]
async fn a_program_that_answers_is_read_and_one_that_does_not_is_a_class() {
    assert_eq!(
        run_script("printf 'a\\nb\\n'", 5_000).await,
        Ok("a\nb\n".into())
    );
    let e = run_script(
        "echo 'boom: it broke' >&2; echo 'second' >&2; exit 3",
        5_000,
    )
    .await
    .unwrap_err();
    assert_eq!(e, Failed::Stopped("boom: it broke".into()));
    assert_eq!(e.words("journalctl"), "journalctl stopped: boom: it broke");
    let e = run_script("exit 1", 5_000).await.unwrap_err();
    assert_eq!(e.words("systemctl"), "systemctl stopped with an error");
    let d = tempfile::tempdir().unwrap();
    let e = system::run(&d.path().join("nowhere"), &[], Duration::from_secs(5))
        .await
        .unwrap_err();
    assert_eq!(e, Failed::Missing);
    assert_eq!(e.words("journalctl"), "journalctl is not on this machine");
    let e = run_script("exec sleep 30", 300).await.unwrap_err();
    assert_eq!(e, Failed::Slow(Duration::from_millis(300)));
    assert_eq!(e.words("journalctl"), "journalctl did not answer in 1 s");
}

/// Past the cap the program is stopped, and it is said so: not a wait for a child that is blocked on a full pipe.
#[tokio::test]
async fn an_answer_past_the_cap_is_a_class_and_does_not_wait_for_the_program() {
    let t0 = std::time::Instant::now();
    let e = run_script(
        "head -c 6000000 /dev/zero | tr '\\0' 'x'; exec sleep 30",
        20_000,
    )
    .await
    .unwrap_err();
    assert_eq!(e, Failed::TooLong);
    assert!(e
        .words("journalctl")
        .contains("longer than it is read (4 MiB)"));
    assert!(t0.elapsed() < Duration::from_secs(15), "{:?}", t0.elapsed());
}

/// The program gets none of the daemon's environment but what it needs to find its bus and home: a value this
/// process holds is not in the child's, and its arguments are the list it was given and no more.
#[tokio::test]
async fn the_program_has_no_environment_of_the_daemons() {
    std::env::set_var("THESEUS_LOOK_PARTS_CANARY", "CANARY-3f9d1c");
    let d = tempfile::tempdir().unwrap();
    let p = stand_in(
        d.path(),
        "prog",
        "set | grep -c CANARY; printf 'LC_ALL=%s\\n' \"$LC_ALL\"; printf 'args=%s\\n' \"$*\"",
    );
    let out = system::run(
        &p,
        &["--user".into(), "-u".into(), "theseus*".into()],
        Duration::from_secs(5),
    )
    .await
    .unwrap();
    assert_eq!(out, "0\nLC_ALL=C\nargs=--user -u theseus*\n");
}

/// The default `System` points at the programs a user's systemd gives, by absolute path (never a `PATH` lookup).
#[test]
fn the_default_programs_are_absolute_paths() {
    let s = System::default();
    for p in [&s.systemctl, &s.journalctl] {
        assert!(p.is_absolute(), "{p:?}");
    }
    assert_eq!(s.cgroup, Path::new("/proc/self/cgroup"));
    assert_eq!(s.wait, system::WAIT);
}

/// `proc.run`'s description points at `proc_list`, `host_info` and `look_theseus` (`theseus-tools/src/proc.rs`): they
/// are called by those names.
#[test]
fn the_tools_proc_run_points_at_are_called_what_it_says() {
    use theseus_tools::Tool;
    assert_eq!(crate::look::LookTheseus.wire_name(), "look_theseus");
    assert_eq!(crate::look::machine::ProcList.wire_name(), "proc_list");
    assert_eq!(crate::look::machine::HostInfo.wire_name(), "host_info");
}
