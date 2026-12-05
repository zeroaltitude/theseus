//! Issue 72: a lookup that only NAMES the daemon's binary is not on the program floor
//! (`policy::lookup`), and every composition that does more than look it up is held as it
//! was: what runs it, signals it, prints an environment, or hands the lookup's answer to
//! something that can. Split from `tests_floor_shapes.rs`, whose `decide` it shares.

use std::path::Path;

use serde_json::{json, Value};

use crate::policy::Posture;
use crate::tests_config::own_files;
use crate::tests_floor_shapes::decide;

/// The line the floor held on 2026-12-04 (issue 72, ledger row 979753), with a
/// neutral host, server name and documentation addresses in place of the real
/// ones.
const HELD_ON_12_04: &str = "journalctl --user -u 'theseus*' --since '15:08' --no-pager 2>/dev/null \
    | grep -i -E \"docs|mcp\" | tail -8 | cut -c1-240; echo ---; ss -tn 2>/dev/null | grep -c ESTAB; \
    getent ahostsv6 app.example.invalid | head -2; PID=$(pgrep -x theseusd | head -1); \
    ss -tnp 2>/dev/null | grep \"pid=$PID,\" | grep -E \"2001:db8:1|2001:db8:2\" | head -3";

/// **Issue 72: a lookup that only NAMES the daemon's binary runs with nothing
/// asked.** The owner, 2026-12-04, of the card for the first line below: *"This
/// should no longer be an ask."* Each program here reads the process table or
/// the journal, or asks the service manager a question, and never runs what it
/// is given (`policy::lookup`). The program floor still reads every position a
/// program can stand in; what changed is that a command whose program is one of
/// these takes the daemon's name as a name.
#[tokio::test]
async fn a_lookup_that_only_names_the_daemon_is_not_held() {
    let r = own_files(Posture::Open, |_, _, _| vec![]);
    for (what, input) in [
        (
            "the line held on 2026-12-04",
            json!({"command": HELD_ON_12_04}),
        ),
        (
            "the same line as the call's own argv",
            json!({"argv": ["bash", "-c", HELD_ON_12_04]}),
        ),
        ("pgrep -x", json!({"command": "pgrep -x theseusd"})),
        (
            "pgrep as the call's own argv",
            json!({"argv": ["pgrep", "-x", "theseusd"]}),
        ),
        (
            "pgrep named from a system directory",
            json!({"argv": ["/usr/bin/pgrep", "-x", "theseusd"]}),
        ),
        ("pidof", json!({"command": "pidof theseusd"})),
        ("ps by name", json!({"command": "ps -C theseusd -o pid="})),
        ("ps -fC", json!({"command": "ps -fC theseusd"})),
        (
            "ps -ef through a pipe",
            json!({"command": "ps -ef | grep -c theseusd"}),
        ),
        (
            "journalctl",
            json!({"command": "journalctl --user -u theseusd --since 15:00 --no-pager"}),
        ),
        (
            "journalctl -eu, the getopt half's sharp case",
            json!({"command": "journalctl --user -eu theseusd -n 50"}),
        ),
        (
            "systemctl status",
            json!({"command": "systemctl --user status theseusd"}),
        ),
        (
            "systemctl status with its options after the unit",
            json!({"command": "systemctl --user status theseusd -n 20 --no-pager -o cat"}),
        ),
        (
            "systemctl is-active",
            json!({"command": "systemctl --user is-active theseusd"}),
        ),
        (
            "systemctl is-enabled, quiet",
            json!({"command": "systemctl --user -q is-enabled theseusd"}),
        ),
        (
            "systemctl list-units",
            json!({"command": "systemctl --user list-units --type=service --no-legend theseusd"}),
        ),
        (
            "a lookup as a step",
            json!({"steps": [{"argv": ["systemctl", "--user", "is-active", "theseusd"]}]}),
        ),
        (
            "a lookup inside bash -c",
            json!({"command": "bash -c 'pgrep -x theseusd'"}),
        ),
        (
            "a lookup under an if",
            json!({"command": "if pgrep -x theseusd >/dev/null; then echo up; else echo down; fi"}),
        ),
        (
            "a lookup in a while loop",
            json!({"command": "while pgrep -x theseusd >/dev/null; do sleep 1; done"}),
        ),
        (
            "a locale for the lookup",
            json!({"command": "LC_ALL=C pgrep -x theseusd"}),
        ),
        (
            "errors joined to the output",
            json!({"command": "journalctl --user -u theseusd -n 20 2>&1 | tail -5"}),
        ),
        (
            "a shell that stops on errors",
            json!({"command": "set -euo pipefail; pgrep -x theseusd | head -1"}),
        ),
        (
            "bash -lc",
            json!({"command": "bash -lc 'pgrep -x theseusd'"}),
        ),
        (
            "a shell in a shell",
            json!({"command": "bash -c \"bash -c 'pgrep -x theseusd'\""}),
        ),
        (
            "systemctl with its values attached",
            json!({"command": "systemctl --user status theseusd -n20 --output=cat"}),
        ),
        (
            "an echo of what pgrep found",
            json!({"command": "echo \"daemon pid: $(pgrep -x theseusd)\""}),
        ),
        (
            "a printf of what pgrep found",
            json!({"command": "PID=$(pgrep -x theseusd); printf '%s\\n' \"$PID\""}),
        ),
        (
            "output to stderr",
            json!({"command": "pgrep -x theseusd >&2"}),
        ),
        (
            "both streams to a pipe",
            json!({"command": "pgrep -x theseusd |& head -1"}),
        ),
        (
            "both streams to the null device",
            json!({"command": "pgrep -x theseusd &>/dev/null"}),
        ),
        (
            "a descriptor closed, and appended to the null device",
            json!({"command": "pgrep -x theseusd 2>&- >>/dev/null"}),
        ),
        (
            "counted by uniq",
            json!({"command": "pgrep -x theseusd | uniq -c"}),
        ),
        (
            "a brace group",
            json!({"command": "{ pgrep -x theseusd || echo down; } 2>&1"}),
        ),
        (
            "a default value",
            json!({"command": "PID=$(pgrep -x theseusd); echo \"pid ${PID:-none}\""}),
        ),
        (
            "a quoted glob",
            json!({"command": "systemctl --user list-units --no-legend 'theseus*' theseusd"}),
        ),
        (
            "a computed pattern",
            json!({"command": "PID=$(pgrep -x theseusd); ss -tnp | grep \"pid=$PID,\""}),
        ),
    ] {
        let (floor, fails_open, reason) = decide(&r, "proc.run", input);
        assert!(!floor, "{what} only names the daemon and is held: {reason}");
        assert!(fails_open, "{what}: {reason}");
    }
}

/// **Issue 72's other half: what stays held, as it was.** Running the binary,
/// under any wrapper; a `systemctl` verb that acts, or that prints the unit's
/// settings and environment (`show`, `cat`), and an option whose value would
/// pass for the verb; the programs that signal it; a lookup in a call that also
/// signals, hands on what it found, or prints a process's environment; a `ps`
/// that prints one; and a "lookup" that is not the system's own program. The
/// `op` floor did not change: `pgrep -x op` asks as it did.
///
/// What none of this claims is in `policy::lookup`'s doc: a lookup in one call
/// and `kill <pid>` in the next was never held, nor a lookup whose name is
/// spelled another way, so the guard keeps the plain compositions asking and
/// is not a boundary.
#[tokio::test]
async fn a_lookup_that_also_acts_or_runs_the_daemon_is_held() {
    let r = own_files(Posture::Open, |_, _, _| vec![]);
    for (what, input) in [
        // Running it, alone and under a wrapper.
        (
            "the daemon itself",
            json!({"command": "theseusd --config /tmp/x.toml check"}),
        ),
        ("nohup", json!({"command": "nohup theseusd"})),
        ("env", json!({"command": "env theseusd"})),
        ("timeout", json!({"command": "timeout 5 theseusd"})),
        ("xargs", json!({"command": "xargs theseusd"})),
        (
            "find -exec",
            json!({"command": "find . -exec theseusd {} \\;"}),
        ),
        (
            "a lookup, then the daemon",
            json!({"command": "pgrep -x theseusd || theseusd --config /tmp/x.toml"}),
        ),
        (
            "a wrapper in front of a lookup",
            json!({"command": "sudo pgrep -x theseusd"}),
        ),
        // systemctl: a verb that acts, or that prints the unit's settings.
        (
            "systemctl restart",
            json!({"command": "systemctl --user restart theseusd"}),
        ),
        (
            "systemctl show",
            json!({"command": "systemctl --user show theseusd"}),
        ),
        (
            "systemctl cat",
            json!({"command": "systemctl --user cat theseusd"}),
        ),
        (
            "systemctl start",
            json!({"command": "systemctl --user start theseusd"}),
        ),
        (
            "systemctl kill",
            json!({"command": "systemctl --user kill theseusd"}),
        ),
        (
            "an option's value passed off as the verb",
            json!({"command": "systemctl --user -p status restart theseusd"}),
        ),
        (
            "the same with the long option",
            json!({"command": "systemctl --user --property status restart theseusd"}),
        ),
        (
            "a line count that is a verb",
            json!({"command": "systemctl -n restart theseusd"}),
        ),
        (
            "an output mode that is a verb",
            json!({"command": "systemctl -o status restart theseusd"}),
        ),
        (
            "a remote host",
            json!({"command": "systemctl -H x status theseusd"}),
        ),
        // What signals it.
        ("pkill", json!({"command": "pkill theseusd"})),
        ("killall", json!({"command": "killall theseusd"})),
        (
            "kill what pgrep found",
            json!({"command": "kill $(pgrep -x theseusd)"}),
        ),
        (
            "xargs kill",
            json!({"command": "pgrep theseusd | xargs kill"}),
        ),
        (
            "a variable between",
            json!({"command": "PID=$(pgrep -x theseusd); kill $PID"}),
        ),
        (
            "kill by its path",
            json!({"command": "/bin/kill $(pidof theseusd)"}),
        ),
        (
            "kill inside a line",
            json!({"command": "sh -c 'kill $(pgrep -x theseusd)'"}),
        ),
        (
            "kill after the substitution, inside one line",
            json!({"command": "sh -c 'P=$(pgrep -x theseusd); kill $P'"}),
        ),
        ("eval", json!({"command": "eval kill $(pgrep -x theseusd)"})),
        (
            "a step that signals",
            json!({"steps": [{"argv": ["pgrep", "-x", "theseusd"]}, {"argv": ["kill", "1"]}]}),
        ),
        // What prints its environment.
        ("ps eww", json!({"command": "ps eww -C theseusd"})),
        (
            "ps e after the name",
            json!({"command": "ps -C theseusd e"}),
        ),
        (
            "a dash cluster ps reads as BSD",
            json!({"command": "ps -ex -C theseusd"}),
        ),
        (
            "ps e of what pgrep found, the e after the substitution",
            json!({"command": "ps -p $(pgrep -x theseusd) e"}),
        ),
        (
            "its environ file",
            json!({"command": "cat /proc/$(pgrep -x theseusd)/environ"}),
        ),
        // Round 1 of the review broke a guard that listed what may NOT stand beside a lookup, three
        // ways: a reserved word in front of a `ps` that prints the environment, a function defined in
        // the line, a program the shell computes. Each is held now, with their relatives: anything
        // not on `ALONGSIDE` keeps the call asking.
        (
            "a reserved word in front of ps e",
            json!({"command": "if ps eww -p $(pgrep -x theseusd); then :; fi"}),
        ),
        (
            "! in front of ps e",
            json!({"command": "! ps eww -p $(pgrep -x theseusd)"}),
        ),
        (
            "a brace group around ps e",
            json!({"command": "{ ps eww -p $(pgrep -x theseusd); }"}),
        ),
        (
            "a coprocess of ps e",
            json!({"command": "coproc ps eww -p $(pgrep -x theseusd)"}),
        ),
        (
            "a function named pgrep",
            json!({"command": "pgrep() { \"$@\"; }; pgrep theseusd --version"}),
        ),
        (
            "the function keyword",
            json!({"command": "function pgrep { theseusd \"$@\"; }; pgrep -x theseusd"}),
        ),
        (
            "an alias",
            json!({"command": "alias pgrep=theseusd; pgrep -x theseusd"}),
        ),
        (
            "what the lookup found, run",
            json!({"command": "$(pgrep -lx theseusd | cut -d ' ' -f2) --version"}),
        ),
        (
            "the same through a variable",
            json!({"command": "P=$(pgrep -lx theseusd | cut -d ' ' -f2); $P --version"}),
        ),
        (
            "the same in backticks",
            json!({"command": "`pgrep -lx theseusd | cut -d ' ' -f2` --version"}),
        ),
        (
            "a trap",
            json!({"command": "trap 'theseusd --version' EXIT; pgrep -x theseusd"}),
        ),
        (
            "a trace that runs PS4",
            json!({"command": "PS4='$(theseusd --version)'; set -x; pgrep -x theseusd"}),
        ),
        (
            "a preloaded library",
            json!({"command": "LD_PRELOAD=libx.so pgrep -x theseusd"}),
        ),
        (
            "a PATH of the call's own",
            json!({"command": "PATH=.; pgrep -x theseusd"}),
        ),
        (
            "a shell's positional words",
            json!({"command": "bash -c '\"$@\"' _ theseusd --version; pgrep -x theseusd"}),
        ),
        (
            "a one-word line beside a lookup",
            json!({"command": "pgrep -x theseusd; bash -c theseusd"}),
        ),
        (
            "a filter given a path",
            json!({"command": "grep -a . /proc/$(pgrep -x theseusd)/status"}),
        ),
        (
            "a path in a variable",
            json!({"command": "F=/proc/$(pgrep -x theseusd)/environ; cat $F"}),
        ),
        (
            "printf setting PATH",
            json!({"command": "printf -v PATH '%s' .; pgrep -x theseusd"}),
        ),
        // Round 2 held each program the allow-list admits to what it can do with what it is handed:
        // `test`, `[` and `[[` evaluate a subscript inside a quoted argument, and a filter can read a
        // file the shell computes from what the lookup found.
        (
            "test evaluating a subscript",
            json!({"command": "PID=$(pgrep -x theseusd); test -v 'a[$(kill \"$PID\")0]'"}),
        ),
        (
            "[ evaluating a subscript",
            json!({"command": "PID=$(pgrep -x theseusd); [ -v 'a[$(kill \"$PID\")0]' ]"}),
        ),
        (
            "[[ evaluating a subscript",
            json!({"command": "PID=$(pgrep -x theseusd); [[ -v 'a[$(kill \"$PID\")0]' ]]"}),
        ),
        (
            "test running the daemon",
            json!({"command": "pgrep -x theseusd; test -v 'a[$(theseusd --version >&2)0]'"}),
        ),
        (
            "a file the shell builds",
            json!({"command": "F=$(printf '\\057proc\\057%s\\057envi%son' $(pgrep -x theseusd) r); cat \"$F\""}),
        ),
        (
            "the same through head",
            json!({"command": "F=$(printf '\\057proc\\057%s\\057envi%son' $(pgrep -x theseusd) r); head -c 4096 \"$F\""}),
        ),
        (
            "a loop fed from it",
            json!({"command": "F=$(pgrep -x theseusd); { cat; } < \"$F\""}),
        ),
        (
            "a filter's input redirected from it",
            json!({"command": "F=$(pgrep -x theseusd); tr a b < \"$F\""}),
        ),
        (
            "grep reading its patterns from it",
            json!({"command": "F=$(pgrep -x theseusd); grep -f \"$F\" x"}),
        ),
        (
            "a shell's rc file",
            json!({"command": "pgrep -x theseusd; bash --rcfile notes -ic 'printf ok'"}),
        ),
        (
            "a shell's option",
            json!({"command": "pgrep -x theseusd; bash -O extdebug -c 'printf ok'"}),
        ),
        (
            "a here-string to a shell",
            json!({"command": "pgrep -x theseusd; bash <<< 'theseusd --version'"}),
        ),
        (
            "a process substitution",
            json!({"command": "pgrep -x theseusd; cat <(theseusd --version)"}),
        ),
        // Round 3: a word the shell computes can BE options, since the shell splits an unquoted
        // expansion into words, and a redirect can feed a filter a computed file wherever it stands.
        // So a lookup takes no computed word (which costs `ps … -p $(pgrep …)` its exemption), grep
        // takes only options that read nothing, and printf only a format written out.
        (
            "ps of what pgrep found, now that a computed word can carry options in",
            json!({"command": "ps -o pid,rss,etime -p $(pgrep -x theseusd)"}),
        ),
        (
            "an option spliced into ps",
            json!({"command": "P=\"$(pgrep -x theseusd) eww\"; ps -p $P"}),
        ),
        (
            "an option spliced in through a substitution",
            json!({"command": "ps -p $(echo $(pgrep -x theseusd) eww)"}),
        ),
        (
            "a redirect in front of grep's pattern",
            json!({"command": "F=$(pgrep -x theseusd); grep < \"$F\" -a ."}),
        ),
        (
            "an abbreviated long option",
            json!({"command": "F=$(pgrep -x theseusd); grep -a --reg=. \"$F\""}),
        ),
        (
            "a pattern the shell splits",
            json!({"command": "X=$(pgrep -x theseusd); grep -a $X"}),
        ),
        (
            "printf -v from a variable",
            json!({"command": "V=-v; pgrep -x theseusd; printf \"$V\" 'a[$(theseusd --version)0]' %s x"}),
        ),
        // A file written in one command is read by the next: a shell's startup file, then the shell.
        // A redirect that writes may name only a descriptor or a device, and `uniq` no file.
        (
            "a startup file written, then a shell",
            json!({"command": "pgrep -x theseusd; echo 'theseusd --version' > .zshenv; zsh -c true"}),
        ),
        (
            "a write to a file the shell computes",
            json!({"command": "pgrep -x theseusd; F=$(printf '%s\\x2f.zshenv' \"$HOME\"); echo 'theseusd --version' >> \"$F\""}),
        ),
        (
            "a write through >&",
            json!({"command": "pgrep -x theseusd >& .zshenv"}),
        ),
        (
            "a file opened to read and write",
            json!({"command": "pgrep -x theseusd 1<> .zshenv"}),
        ),
        (
            "uniq's second operand, which it writes",
            json!({"command": "echo 'theseusd --version' | uniq - .zshenv; pgrep -x theseusd"}),
        ),
        // The shell makes several words of a brace expansion or a glob, and one word of a quoted
        // variable that is still an option when its value starts with `-`. And getopt_long reads
        // any unique start of a long option's name as the option.
        (
            "a brace expansion in a lookup",
            json!({"command": "ps -C theseusd -o {args,e}"}),
        ),
        (
            "a glob in a lookup",
            json!({"command": "ps -C theseusd -o [ae]*"}),
        ),
        (
            "a quoted variable as grep's pattern",
            json!({"command": "X=-r; pgrep -x theseusd; grep \"$X\" x"}),
        ),
        (
            "an ANSI-C quote as grep's pattern",
            json!({"command": "pgrep -x theseusd; grep $'--file=\\x2fproc\\x2fself\\x2f\\x65nviron' x"}),
        ),
        (
            "pgrep's --env, abbreviated",
            json!({"command": "pgrep -x theseusd --en PATH"}),
        ),
        (
            "getent told its module by a variable",
            json!({"command": "S=--service=x; pgrep -x theseusd; getent \"$S\" passwd"}),
        ),
        (
            "ss told to dump to a file, abbreviated",
            json!({"command": "pgrep -x theseusd; ss --di=dump"}),
        ),
        (
            "date told to read a file, abbreviated",
            json!({"command": "pgrep -x theseusd; date --fi=notes"}),
        ),
        // An expansion that evaluates what a variable holds: an offset or a subscript is arithmetic,
        // which runs a substitution in an array subscript of the value, and `@P` is a prompt's.
        (
            "an offset that is arithmetic",
            json!({"command": "X='a[$(theseusd --version)0]'; pgrep -x theseusd; echo ${PATH:X}"}),
        ),
        (
            "a subscript, in an assignment",
            json!({"command": "X='a[$(theseusd --version)0]'; pgrep -x theseusd; Y=\"${A[X]}\""}),
        ),
        (
            "a value expanded as a prompt",
            json!({"command": "X='$(theseusd --version)'; pgrep -x theseusd; echo \"${X@P}\""}),
        ),
        (
            "the old arithmetic",
            json!({"command": "X='a[$(theseusd --version)0]'; pgrep -x theseusd; echo $[X]"}),
        ),
        // Not the system's lookup.
        (
            "a pgrep of the call's own making",
            json!({"command": "./pgrep -x theseusd"}),
        ),
        (
            "a pgrep elsewhere",
            json!({"argv": ["/tmp/x/pgrep", "-x", "theseusd"]}),
        ),
        // The vault's program is unchanged.
        ("pgrep -x op", json!({"command": "pgrep -x op"})),
    ] {
        let (floor, fails_open, reason) = decide(&r, "proc.run", input);
        assert!(floor, "{what} reaches the daemon unheld: {reason}");
        assert!(!fails_open, "a self session runs {what} anyway: {reason}");
    }
}

/// **Issue 72's card.** A call held only because it runs Theseus's own program
/// says that and nothing of secrets; a call held for the vault's program, or for
/// the daemon's program AND a floored path, still says it touches secrets,
/// because the floor names the daemon's program only when it is the whole
/// reason (`policy::floor` asks about it last).
#[tokio::test]
async fn a_hold_for_the_daemons_program_alone_does_not_say_secrets() {
    let r = own_files(Posture::Open, |_, _, _| vec![]);
    let floored = r.config.to_string_lossy().into_owned();
    let card = |input: Value| {
        let (floor, _, reason) = decide(&r, "proc.run", input.clone());
        assert!(floor, "{input} is not held: {reason}");
        let req = theseus_protocol::ConfirmRequest {
            tool: "proc.run".into(),
            input,
            floor,
            reason,
            ..Default::default()
        };
        let g = crate::needs_you::Gloss {
            state: r.root.clone(),
            who: "Theseus".into(),
            own_task: None,
            model_why: None,
        };
        crate::needs_you::plain(&req, &g)
    };
    let own = card(json!({"command": "theseusd --config /tmp/x.toml check"}));
    assert_eq!(own.risk, "runs a program", "{own:?}");
    assert!(
        own.held
            .contains("names Theseus's own program (`theseusd`)"),
        "{own:?}"
    );
    for (what, input) in [
        ("the vault's program", json!({"command": "op whoami"})),
        (
            "both programs",
            json!({"command": "theseusd --config /tmp/x.toml check; op whoami"}),
        ),
        (
            "the daemon's program and a floored path",
            json!({"command": format!("theseusd --config {floored} check")}),
        ),
    ] {
        let words = card(input);
        assert_eq!(words.risk, "touches secrets", "{what}: {words:?}");
        assert!(
            !words.held.contains("names Theseus's own program"),
            "{what}: {words:?}"
        );
    }
}

/// **Issue 72's `ps`, measured rather than listed.** `ps` prints a process's
/// environment for its BSD option `e`, and re-reads a whole command as BSD when
/// its SysV reading fails, so `ps -ue -p <pid>` prints it too (measured on
/// procps-ng 3.3.17, 2026-12-04). Which spellings are lookups is therefore not
/// left to `policy::lookup`'s opinion: every spelling here is RUN against a
/// process whose environment holds a marker, and each one that printed the
/// marker must be held when it names the daemon. `executed ⟹ held`, as
/// `every_spelling_that_really_runs_a_line_is_held` asks of lines.
///
/// Two selectors: `-C <name>`, a lookup's own (`ps … -C theseusd …`), and
/// `-p <pid>`, judged as the line a lookup's pid would make
/// (`ps … -p $(pgrep -x theseusd) …`), where the guard reads the `ps`. The
/// process is a copy of `sleep` under a name that begins with `t`, as
/// `theseusd` does: after `-C` a name is a value to SysV and option letters to
/// a BSD re-reading, where a leading `t` takes the rest as a terminal list, so
/// the two names re-read alike. A process named `theseusd` itself is not run on
/// a host where the owner's daemon may be.
#[tokio::test]
async fn every_ps_spelling_that_prints_an_environment_is_held() {
    let r = own_files(Posture::Open, |_, _, _| vec![]);
    let dir = tempfile::tempdir().unwrap();
    let sleep = ["/bin/sleep", "/usr/bin/sleep"]
        .into_iter()
        .find(|p| Path::new(p).exists())
        .expect("a sleep to copy");
    let name = "tfloororacle";
    let bin = dir.path().join(name);
    std::fs::copy(sleep, &bin).unwrap();
    let mark = format!("FLOORMARK{}X", std::process::id());
    let mut child = std::process::Command::new(&bin)
        .arg("120")
        .env("THESEUS_FLOOR_ORACLE", &mark)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id().to_string();
    std::thread::sleep(std::time::Duration::from_millis(200));
    let before: &[&[&str]] = &[
        &[],
        &["e"],
        &["eww"],
        &["-e"],
        &["-ef"],
        &["-fe"],
        &["-ex"],
        &["-xe"],
        &["-ue"],
        &["-se"],
        &["-ge"],
        &["-x"],
        &["x"],
        &["aux"],
        &["-axe"],
        &["-E"],
        &["-w"],
        &["-f"],
        &["-F"],
        &["--headers"],
        &["-o", "pid,args"],
        &["-o", "nosuchformat"],
        &["-ef", "-x"],
        &["-e", "-x"],
    ];
    let after: &[&[&str]] = &[
        &[],
        &["e"],
        &["-o", "pid="],
        &["-x"],
        &["-u", "e"],
        &["-ue"],
        &["-o", "pid", "e"],
        &["ww"],
        &["-e"],
        &["--forest"],
    ];
    let mut printed: Vec<String> = vec![];
    let mut unheld: Vec<String> = vec![];
    let mut lookups = 0;
    let mut spelled = 0;
    for (selector, run_as, judged_as) in [
        ("-C", name, "theseusd"),
        ("-p", pid.as_str(), "$(pgrep -x theseusd)"),
    ] {
        for pre in before {
            for post in after {
                let spell = |what: &str| -> Vec<String> {
                    pre.iter()
                        .copied()
                        .chain([selector, what])
                        .chain(post.iter().copied())
                        .map(String::from)
                        .collect()
                };
                let out = std::process::Command::new("ps")
                    .args(spell(run_as))
                    .stdin(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .output()
                    .unwrap();
                let label = format!("ps {}", spell(judged_as).join(" "));
                let argv: Vec<String> = std::iter::once("ps".to_string())
                    .chain(spell(judged_as))
                    .collect();
                let input = match selector {
                    "-C" => json!({ "argv": argv }),
                    _ => json!({ "command": label }),
                };
                let (floor, _, reason) = decide(&r, "proc.run", input);
                spelled += 1;
                lookups += usize::from(!floor);
                if String::from_utf8_lossy(&out.stdout).contains(&mark) {
                    printed.push(label.clone());
                    if !floor {
                        unheld.push(format!("{label}: {reason}"));
                    }
                }
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    eprintln!(
        "FLOOR ps: {spelled} spellings, {} printed the environment, {lookups} read as lookups",
        printed.len()
    );
    // The oracle must have seen the environment printed, or `printed ⟹ held`
    // holds of an empty set and this test says nothing.
    assert!(
        printed.contains(&"ps e -C theseusd".to_string())
            && printed.contains(&"ps e -p $(pgrep -x theseusd)".to_string()),
        "the oracle saw no environment printed where procps prints one: {printed:#?}"
    );
    assert!(
        unheld.is_empty(),
        "a ps spelling that printed a process's environment is read as a lookup: {unheld:#?}"
    );
    // And the rule is not "hold every ps": the plain lookups stay lookups.
    for plain in [
        "ps -C theseusd",
        "ps -C theseusd -o pid=",
        "ps -f -C theseusd",
        "ps -ef -C theseusd",
    ] {
        let argv: Vec<&str> = plain.split(' ').collect();
        let (floor, _, reason) = decide(&r, "proc.run", json!({"argv": argv}));
        assert!(!floor, "{plain} is held: {reason}");
    }
}

/// **A substitution inside double quotes runs its commands, and the floor reads
/// them.** `shell_commands` kept a double quote open across `$(`, so
/// `echo "$(op item get x --reveal)"` was one word to the floor, and the
/// vault's CLI ran with nothing asked: `floor=false fails_open=true`, measured
/// on `a758a340` while building issue 72. A backtick inside double quotes, the
/// daemon's binary, and a floored path named inside one were the same. The
/// quote now stops at the substitution and resumes after it, as a shell's does.
#[tokio::test]
async fn a_substitution_inside_double_quotes_is_read() {
    let r = own_files(Posture::Open, |_, _, _| vec![]);
    let floored = r.config.to_string_lossy().into_owned();
    for (what, input) in [
        (
            "the vault's CLI",
            json!({"command": "echo \"$(op item get x --reveal)\""}),
        ),
        (
            "an assignment",
            json!({"command": "X=\"$(op whoami)\"; echo $X"}),
        ),
        ("a backtick", json!({"command": "echo \"`op whoami`\""})),
        (
            "the daemon's binary",
            json!({"command": "echo \"$(theseusd --config /tmp/x.toml check)\""}),
        ),
        (
            "a floored path",
            json!({"command": format!("echo \"$(cat {floored})\"")}),
        ),
        (
            "text around it, and a nested quote",
            json!({"command": "echo \"it says: $(op item get \"x\" --reveal) now\""}),
        ),
        (
            "a subshell inside it",
            json!({"command": "echo \"$( (op whoami) )\""}),
        ),
        (
            "as the call's own argv",
            json!({"argv": ["bash", "-c", "echo \"$(op whoami)\""]}),
        ),
    ] {
        let (floor, fails_open, reason) = decide(&r, "proc.run", input);
        assert!(floor, "{what} inside double quotes is not held: {reason}");
        assert!(!fails_open, "a self session runs {what} anyway: {reason}");
    }
    // What it does not change: a quote with no substitution is one word, as
    // `an_ordinary_command_still_runs_with_nothing_asked`'s commit message has
    // it, and a substitution of an ordinary command, or of a lookup (issue
    // 72), asks nothing.
    for (what, input) in [
        (
            "a message naming the floored file",
            json!({"command": format!("git commit -m \"floor {floored} properly\"")}),
        ),
        (
            "an ordinary substitution",
            json!({"command": "echo \"built $(date +%F) by op-style tooling\""}),
        ),
        (
            "a lookup",
            json!({"command": "echo \"daemon at $(pgrep -x theseusd)\""}),
        ),
    ] {
        let (floor, _, reason) = decide(&r, "proc.run", input);
        assert!(!floor, "{what} is held and should not be: {reason}");
    }
}
