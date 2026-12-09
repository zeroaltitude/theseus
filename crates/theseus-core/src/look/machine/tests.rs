//! `proc.list`'s words (the owner's amendment to #230, 2026-12-05) on a machine these tests describe: the filters,
//! the rows, what is masked and cleaned, the limits, and that no process's environment is read. What it is played
//! through the whole core, with the wall, is `config_change/tests_machine.rs`.

use serde_json::json;
use theseus_tools::sys::{Proc, Procs};

use super::*;
use crate::scrub::Scrubber;

/// A machine up 1,000 s with 100 ticks a second and 4 KiB pages.
fn machine(rows: Vec<Proc>) -> Machine {
    Machine {
        procs: Procs {
            rows,
            capped: false,
        },
        uptime: 1000.0,
        ticks: 100,
        page: 4096,
    }
}

fn proc(pid: u32, comm: &str, args: &[&str], rss_pages: u64) -> Proc {
    Proc {
        pid,
        ppid: 1,
        comm: comm.into(),
        state: 'S',
        start_ticks: 50_000,
        rss_pages,
        args: args.iter().map(|a| (*a).to_string()).collect(),
    }
}

fn plain(s: &str) -> String {
    s.to_string()
}

fn ask(input: serde_json::Value) -> ListAsk {
    list_ask(&input).unwrap()
}

fn words(m: &Machine, input: serde_json::Value) -> String {
    list_words(m, &ask(input), &plain, &Cuts::none()).0
}

/// A listing's rows, without its header, its column names or its footers: a line that begins with a pid and a
/// parent's pid.
fn rows(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|l| {
            let mut c = l.split_whitespace();
            c.next().is_some_and(|p| p.parse::<u32>().is_ok())
                && c.next().is_some_and(|p| p.parse::<u32>().is_ok())
        })
        .collect()
}

#[test]
fn with_no_filter_the_largest_by_memory_are_given_and_the_rest_counted() {
    let m = machine(vec![
        proc(10, "small", &["small"], 10),
        proc(11, "big", &["big"], 1000),
        proc(12, "mid", &["mid"], 100),
        proc(13, "tiny", &["tiny"], 1),
        proc(14, "huge", &["huge"], 5000),
    ]);
    let t = words(&m, json!({"limit": 2}));
    assert!(
        t.starts_with("The 2 largest of 5 processes on this machine, by resident memory:\n"),
        "{t}"
    );
    let r = rows(&t);
    assert_eq!(r.len(), 2, "{t}");
    assert!(r[0].contains("huge") && r[1].contains("big"), "{t}");
    assert!(t.contains("[2 of 5 shown, the largest by resident memory; `limit` (to 200), `name` or `match` narrow it]"), "{t}");
    // Within the limit, nothing is left out and no footer says so.
    let t = words(&m, json!({"limit": 5}));
    assert_eq!(rows(&t).len(), 5);
    assert!(!t.contains("shown,"), "{t}");
}

#[test]
fn a_name_is_exact_on_the_command_name_or_the_programs_base_name() {
    let m = machine(vec![
        proc(20, "cargo", &["/home/u/.cargo/bin/cargo", "test"], 10),
        proc(21, "cargo-nextest", &["cargo-nextest", "run"], 10),
        // The kernel cuts a name at 15 characters: the program's own base name finds it.
        proc(
            22,
            "openclaw-gatewa",
            &["/usr/bin/openclaw-gateway", "--port", "1"],
            10,
        ),
        proc(23, "sh", &["sh", "-c", "cargo build"], 10),
    ]);
    let t = words(&m, json!({"name": "cargo"}));
    assert!(
        t.starts_with("1 process named \"cargo\" (of 4 on this machine):\n"),
        "{t}"
    );
    assert_eq!(rows(&t).len(), 1, "{t}");
    assert!(rows(&t)[0].trim_start().starts_with("20 "), "{t}");
    let t = words(&m, json!({"name": "openclaw-gateway"}));
    assert_eq!(rows(&t).len(), 1, "{t}");
    assert!(rows(&t)[0].contains("--port 1"), "{t}");
    // Exact: a part of a name is no name, and the arguments are not the name.
    for none in ["carg", "nextest", "build", "CARGO"] {
        let t = words(&m, json!({"name": none}));
        assert!(
            t.starts_with(&format!(
                "No process named \"{none}\" (of 4 on this machine)."
            )),
            "{t}"
        );
        assert!(rows(&t).is_empty());
    }
}

#[test]
fn a_match_is_a_substring_of_the_arguments_in_pid_order() {
    let m = machine(vec![
        proc(33, "cargo", &["cargo", "test", "--workspace"], 5),
        proc(
            31,
            "rustc",
            &["rustc", "--crate-name", "x", "--workspace"],
            500,
        ),
        proc(32, "sleep", &["sleep", "9"], 900),
    ]);
    let t = words(&m, json!({"match": "--workspace"}));
    assert!(
        t.starts_with("2 processes whose arguments hold \"--workspace\" (of 3 on this machine):\n"),
        "{t}"
    );
    let r = rows(&t);
    assert!(
        r[0].trim_start().starts_with("31 ") && r[1].trim_start().starts_with("33 "),
        "pid order: {t}"
    );
    // Both together.
    let t = words(&m, json!({"name": "rustc", "match": "crate-name"}));
    assert!(
        t.starts_with(
            "1 process named \"rustc\" whose arguments hold \"crate-name\" (of 3 on this machine):"
        ),
        "{t}"
    );
}

/// A row is its pid, its parent, how long it has run, its resident memory, its state and its arguments.
#[test]
fn a_row_is_pid_ppid_elapsed_memory_state_and_arguments() {
    // Started at tick 50,000 of 100 a second: 500 s into a machine up 1,000 s, so 500 s ago.
    let m = machine(vec![proc(77, "worker", &["worker", "--fast"], 256)]);
    let t = words(&m, json!({"name": "worker"}));
    let r = rows(&t);
    assert_eq!(r.len(), 1, "{t}");
    let cols: Vec<&str> = r[0].split_whitespace().collect();
    assert_eq!(&cols[..2], ["77", "1"], "{}", r[0]);
    assert_eq!(&cols[2..6], ["8", "min", "20", "s"], "{}", r[0]);
    assert_eq!(&cols[6..8], ["1.0", "MB"], "{}", r[0]);
    assert_eq!(&cols[8..], ["S", "worker", "--fast"], "{}", r[0]);
    assert!(
        t.contains("    PID    PPID      ELAPSED       RSS  S  ARGS\n"),
        "{t}"
    );
}

#[test]
fn a_kernel_thread_is_its_name_in_brackets() {
    let m = machine(vec![proc(2, "kthreadd", &[], 0)]);
    let t = words(&m, json!({"name": "kthreadd"}));
    assert!(rows(&t)[0].ends_with("S  [kthreadd]"), "{t}");
}

/// No control character, a line break or an escape, adds a line or a colour to the answer.
#[test]
fn a_command_line_is_one_clean_line() {
    let m = machine(vec![proc(
        5,
        "evil",
        &["evil", "a\nb", "\u{1b}[31mred\u{7}"],
        1,
    )]);
    let t = words(&m, json!({"name": "evil"}));
    assert_eq!(rows(&t).len(), 1, "{t}");
    assert!(t.contains("evil a b  [31mred"), "{t:?}");
    assert!(!t.contains('\u{1b}') && !t.contains('\u{7}'), "{t:?}");
    assert_eq!(t.lines().count(), 3, "header, columns, row: {t}");
}

#[test]
fn a_long_command_line_is_cut_and_a_filter_is_read_past_the_cut() {
    let long = format!("{} needle-at-the-end", "x".repeat(900));
    let m = machine(vec![proc(8, "long", &["long", &long], 1)]);
    let t = words(&m, json!({"name": "long"}));
    let row = rows(&t)[0];
    assert!(row.ends_with('…'), "{row}");
    assert!(row.chars().count() < 260, "{}", row.chars().count());
    assert!(!t.contains("needle-at-the-end"));
    // `match` reads the line to 4,096 characters, not the 200 it shows.
    let t = words(&m, json!({"match": "needle-at-the-end"}));
    assert_eq!(rows(&t).len(), 1, "{t}");
}

/// A value the vault gave is masked in a command line, and `match` is read on the masked text: it cannot be used
/// to find the value, one character or the whole.
#[test]
fn a_known_value_is_masked_and_match_cannot_find_it() {
    const V: &str = "kqzv-0417-wjxp-9932-hmfb";
    let scrubber = Scrubber::with_values(vec![(V.into(), "lantern_key".into())]);
    let scrub = |s: &str| scrubber.scrub(s).0;
    let cuts = scrubber.cuts();
    let m = machine(vec![
        proc(41, "tool", &["tool", "--token", V, "--verbose"], 1),
        proc(42, "other", &["other", "--plain"], 1),
    ]);
    let go = |input: serde_json::Value| list_words(&m, &list_ask(&input).unwrap(), &scrub, &cuts).0;
    let t = go(json!({"name": "tool"}));
    assert!(
        t.contains("tool --token [redacted:lantern_key] --verbose"),
        "{t}"
    );
    assert!(!t.contains(V));
    for probe in [V, "kqzv", "9932-hmfb", "kqzv-0417-wjxp-9932-hmfb --verbose"] {
        let t = go(json!({"match": probe}));
        assert!(
            t.starts_with("No process whose arguments hold"),
            "{probe}: {t}"
        );
        assert!(rows(&t).is_empty() && !t.contains(V), "{probe}: {t}");
    }
    // The stand-in is what there is to find.
    let t = go(json!({"match": "[redacted:lantern_key]"}));
    assert_eq!(rows(&t).len(), 1, "{t}");
    // And a cut near the value does not split it.
    let m = machine(vec![proc(
        43,
        "cut",
        &["cut", &format!("{}{V}{}", "y".repeat(190), "z".repeat(40))],
        1,
    )]);
    let t = list_words(
        &m,
        &list_ask(&json!({"name": "cut"})).unwrap(),
        &scrub,
        &cuts,
    )
    .0;
    crate::tests_cut_sites::whole_or_absent("the row", &t, V);
}

#[test]
fn a_scan_that_met_its_limit_says_so() {
    let mut m = machine(vec![proc(1, "init", &["init"], 1)]);
    m.procs.capped = true;
    let t = words(&m, json!({}));
    assert!(
        t.contains("[this machine has more than the 20,000 processes looked at]"),
        "{t}"
    );
}

#[test]
fn the_ask_is_checked() {
    assert_eq!(
        ask(json!({})),
        ListAsk {
            name: None,
            contains: None,
            limit: LIMIT_DEFAULT
        }
    );
    assert_eq!(
        ask(json!({"name": " cargo ", "match": "x", "limit": 200})).limit,
        200
    );
    assert_eq!(
        ask(json!({"name": " cargo "})).name.as_deref(),
        Some("cargo")
    );
    for bad in [
        json!({"limit": 0}),
        json!({"limit": 201}),
        json!({"name": ""}),
        json!({"match": "   "}),
        json!({"name": "x".repeat(201)}),
        json!({"pid": 1}),
        json!({"env": true}),
    ] {
        assert!(list_ask(&bad).is_err(), "{bad}");
    }
}

/// The tool is a read, safe to repeat, an async one the runtime runs, and says in its description what it never
/// shows and that it is the owner's.
#[test]
fn the_tool_is_a_read_for_the_owner_and_never_shows_an_environment() {
    let t = ProcList;
    assert_eq!(t.class(), ToolClass::Read);
    assert_eq!(t.retry(), Retry::SafeToRepeat);
    assert_eq!(t.backend(), Backend::Async);
    assert_eq!(t.wire_name(), "proc_list");
    let d = t.description();
    assert!(
        d.contains("never a process's environment") && d.contains("Owner only, private place"),
        "{d}"
    );
    assert!(
        !d.contains("proc.list") && !d.contains("ps -"),
        "descriptions name tools by their wire names: {d}"
    );
    let s = t.input_schema();
    assert_eq!(s["additionalProperties"], false);
    assert_eq!(s["properties"]["limit"]["maximum"], LIMIT_MAX);
    assert!(s["properties"].get("env").is_none() && s["properties"].get("environ").is_none());
    for k in ["oneOf", "anyOf", "allOf"] {
        assert!(s.get(k).is_none(), "{k}");
    }
    let p = t
        .plan(
            &json!({"name": "cargo", "limit": 5}),
            &ToolCtx::for_tests(std::path::Path::new("/tmp")),
        )
        .unwrap();
    assert_eq!(p.summary, "list processes: named cargo");
    assert!(p.resources.is_empty(), "it names no path");
}

/// The wall's words, for the tool, in a shared place and for a job: the same wall as the looks.
#[test]
fn the_wall_refuses_in_the_tools_own_words() {
    use crate::config_change::wall;
    let shared = crate::look::worded(Some(wall::NOT_PRIVATE), PROC_LIST).unwrap();
    assert!(
        shared.contains("proc.list can list the processes on this machine")
            && shared.contains("not offered in a shared one"),
        "{shared}"
    );
    let task = crate::look::worded(Some(wall::NOT_A_TASK), PROC_LIST).unwrap();
    assert!(
        task.contains("proc.list is not for a task's session"),
        "{task}"
    );
    assert!(crate::look::worded(None, PROC_LIST).is_none());
}

/// A real listing: this test's own process is found by a `match` on an argument only it has, with the environment
/// of a child that carries a canary nowhere in the answer.
#[test]
fn the_real_machine_is_listed_and_an_environment_is_never_in_it() {
    let tag = format!("proclist-test-tag-{}", std::process::id());
    // `exec -a` makes the tag the program's own first argument: `sleep` takes no operand that is not a time.
    let mut child = std::process::Command::new("bash")
        .args(["-c", "exec -a \"$0\" sleep 120", &tag])
        .env("THESEUS_PROCLIST_CANARY", "ENVIRONMENT-CANARY-7f3a")
        .spawn()
        .expect("bash");
    // The machine is read once the child has run its `exec`: before it, the child is bash, whose
    // own arguments hold the tag too, and a read then lists it under bash's (issue 96: the race the
    // self loop's gates saw as a red on main). At most 10 s; the assertions below fail if it never
    // comes.
    let cmdline = format!("/proc/{}/cmdline", child.id());
    let t0 = std::time::Instant::now();
    while std::fs::read(&cmdline)
        .map(|c| c.split(|b| *b == 0).next() != Some(tag.as_bytes()))
        .unwrap_or(true)
        && t0.elapsed() < std::time::Duration::from_secs(10)
    {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let m = Machine::read();
    let t = list_words(
        &m,
        &list_ask(&json!({"match": &tag})).unwrap(),
        &plain,
        &Cuts::none(),
    )
    .0;
    let _ = child.kill();
    let _ = child.wait();
    let r = rows(&t);
    assert_eq!(r.len(), 1, "{t}");
    assert!(
        r[0].trim_start().starts_with(&format!("{} ", child.id())),
        "{t}"
    );
    assert!(r[0].contains(&format!("{tag} 120")), "{t}");
    assert!(
        !t.contains("ENVIRONMENT-CANARY") && !t.contains("THESEUS_PROCLIST_CANARY"),
        "{t}"
    );
    // And the whole listing of the machine holds neither.
    let all = list_words(
        &m,
        &list_ask(&json!({"limit": 200})).unwrap(),
        &plain,
        &Cuts::none(),
    )
    .0;
    assert!(!all.contains("ENVIRONMENT-CANARY"));
    assert!(m.procs.rows.len() > 1 && m.uptime > 0.0);
}

/// A known value that holds a tab or a line break is masked before the text is cleaned: its cleaned form is not in
/// the answer, and `match` cannot find it either.
#[test]
fn a_known_value_with_a_control_character_in_it_is_masked_before_it_is_cleaned() {
    const V: &str = "kqzv-0417\twjxp-9932\nhmfb-0001";
    let scrubber = Scrubber::with_values(vec![(V.into(), "lantern_key".into())]);
    let scrub = |s: &str| scrubber.scrub(s).0;
    let cuts = scrubber.cuts();
    let m = machine(vec![proc(
        41,
        "tool",
        &["tool", "--token", V, "--verbose"],
        1,
    )]);
    let go = |input: serde_json::Value| list_words(&m, &list_ask(&input).unwrap(), &scrub, &cuts).0;
    let t = go(json!({"name": "tool"}));
    assert!(
        t.contains("tool --token [redacted:lantern_key] --verbose"),
        "{t}"
    );
    for part in ["kqzv", "wjxp", "hmfb"] {
        assert!(!t.contains(part), "{part}: {t}");
    }
    for probe in ["kqzv-0417 wjxp-9932", "wjxp-9932 hmfb-0001", "kqzv"] {
        let t = go(json!({"match": probe}));
        assert!(
            t.starts_with("No process whose arguments hold"),
            "{probe}: {t}"
        );
    }
}

/// No code of this module opens a process's environment, or asks the machine for anything but its processes.
#[test]
fn this_module_never_names_an_environment() {
    let src = include_str!("../machine.rs");
    let code = src.split("#[cfg(test)]").next().unwrap();
    let live: String = code
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !live.replace("environment", "").contains("environ") && !live.contains("env::vars"),
        "{live}"
    );
}

// ------------------------------------------------------------------ host.info

const GIB: u64 = 1024 * 1024 * 1024;

fn facts() -> Facts {
    Facts {
        now_ms: 1_796_487_121_000,
        zone: Some("America/Phoenix".into()),
        host: Some("tank".into()),
        os: Some("Ubuntu 24.04.3 LTS".into()),
        kernel: Some("6.18.58.1-microsoft-standard-WSL2".into()),
        cpus: Some(16),
        uptime: Some(9.0 * 86_400.0 + 19.0 * 3600.0 + 5.0),
        load: Some([12.31, 11.87, 7.05]),
        mem: Some(sys::Mem {
            total: 16 * GIB,
            available: 8 * GIB,
            swap_total: 4 * GIB,
            swap_free: 2 * GIB,
        }),
        disks: sys::Disks {
            shown: vec![
                sys::Disk {
                    mount: sys::Mount {
                        device: "/dev/sdd".into(),
                        point: "/".into(),
                        fstype: "ext4".into(),
                    },
                    space: Ok(sys::Space {
                        total: 800 * GIB,
                        free: 200 * GIB,
                    }),
                },
                sys::Disk {
                    mount: sys::Mount {
                        device: "C:\\".into(),
                        point: "/mnt/c".into(),
                        fstype: "9p".into(),
                    },
                    space: Err("it did not answer in time".into()),
                },
            ],
            found: 2,
        },
    }
}

/// The machine in five short parts and a line a disk; the time is the daemon's clock in its zone and in UTC.
#[test]
fn the_host_is_said_in_five_parts_and_a_line_a_disk() {
    std::env::set_var("TZ", "UTC");
    let t = host_words(&facts());
    let want = format!(
        "Time: Sat 2026-12-05 16:12:01 +00:00 (America/Phoenix); 2026-12-05 16:12:01Z\n\
         Host: tank · Ubuntu 24.04.3 LTS · Linux 6.18.58.1-microsoft-standard-WSL2 · {} · 16 CPUs\n\
         Up: 9 d 19 h · load 12.31 11.87 7.05 (1, 5 and 15 minutes)\n\
         Memory: 8.0 GB available of 16.0 GB · swap 2.0 GB used of 4.0 GB\n\
         Disks (2):\n  / · ext4 · /dev/sdd · 200.0 GB free of 800.0 GB (75% used)\n  /mnt/c · 9p · C:\\ · space not read: it did not answer in time\n",
        std::env::consts::ARCH
    );
    assert_eq!(t, want);
}

/// More disks than the cap are said to be more: the inventory is never given as whole when it is not.
#[test]
fn a_cut_inventory_of_disks_says_how_many_there_are() {
    std::env::set_var("TZ", "UTC");
    let mut f = facts();
    f.disks.found = 31;
    let t = host_words(&f);
    assert!(
        t.contains("Disks (2 of 31; the others are not shown):\n"),
        "{t}"
    );
    assert!(host_words(&facts()).contains("Disks (2):\n"));
}

/// What the machine will not say is said so, never guessed; and what it says of itself is one line.
#[test]
fn a_part_the_machine_will_not_give_is_said_and_a_name_is_one_line() {
    std::env::set_var("TZ", "UTC");
    let bare = Facts {
        zone: None,
        host: None,
        os: None,
        kernel: None,
        cpus: None,
        uptime: None,
        load: None,
        mem: None,
        disks: sys::Disks::default(),
        ..facts()
    };
    let t = host_words(&bare);
    assert!(
        t.starts_with("Time: Sat 2026-12-05 16:12:01 +00:00; 2026-12-05 16:12:01Z\n"),
        "{t}"
    );
    assert!(
        t.contains(&format!("Host: {}\n", std::env::consts::ARCH)),
        "{t}"
    );
    assert!(
        t.contains("Up: unknown · load unknown\n") && t.contains("Memory: unknown\n"),
        "{t}"
    );
    assert!(t.ends_with("Disks: none found\n"), "{t}");
    let odd = Facts {
        host: Some("evil\nhost\u{1b}[31m".into()),
        ..facts()
    };
    let t = host_words(&odd);
    assert!(t.contains("Host: evil host [31m · Ubuntu"), "{t:?}");
    assert!(!t.contains('\u{1b}'));
    assert_eq!(t.lines().count(), 5 + 2 + 1 - 1, "no name adds a line: {t}");
}

/// The real machine: every part is there, and none holds an environment.
#[test]
fn the_real_machine_reads_and_says_all_five_parts() {
    let t = host_words(&Facts::read());
    for part in ["Time: ", "Host: ", "Up: ", "Memory: ", "Disks"] {
        assert!(t.contains(part), "{part} in {t}");
    }
    assert!(!t.contains("THESEUS_") && !t.contains("PATH="), "{t}");
}

#[test]
fn the_host_tool_takes_no_input_and_is_a_read_for_the_owner() {
    let t = HostInfo;
    assert_eq!(
        (t.class(), t.retry(), t.backend()),
        (ToolClass::Read, Retry::SafeToRepeat, Backend::Async)
    );
    assert_eq!(t.wire_name(), "host_info");
    let c = ToolCtx::for_tests(std::path::Path::new("/tmp"));
    assert_eq!(
        t.plan(&json!({}), &c).unwrap().summary,
        "read this machine's facts"
    );
    assert!(t.plan(&Value::Null, &c).is_ok());
    for bad in [json!({"name": "x"}), json!({"env": true}), json!([1])] {
        assert!(t.plan(&bad, &c).is_err(), "{bad}");
    }
    let s = t.input_schema();
    assert_eq!(s["additionalProperties"], false);
    assert!(s["properties"].as_object().unwrap().is_empty());
    let d = t.description();
    assert!(
        d.contains("Owner only, private place") && !d.contains("host.info"),
        "{d}"
    );
}
