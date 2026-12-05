//! A lookup that only NAMES the daemon's binary is not on the program floor (issue 72).
//!
//! The floor reads every word that could be a program as one (`runs_program`), so `pgrep -x theseusd`
//! waited for the owner exactly as `theseusd --config x check` does, and its card said it touched secrets.
//! The owner, 2026-12-04: "This should no longer be an ask." The programs here read the process table or
//! the journal, or ask the service manager a question: they take the daemon's name and never run it.
//!
//! - `pgrep` and `pidof`: always, so long as no word asks about the environment (a newer `pgrep` can
//!   match on it).
//! - `ps`: only in a strict SysV spelling, because `ps` prints a process's environment for the BSD option
//!   `e`, and re-reads a whole command as BSD when its SysV reading fails (`-ex`, `-ef -x`), so no BSD
//!   word is read as a lookup at all ([`ps_prints_no_environment`]).
//! - `journalctl`: any form, since it runs nothing.
//! - `systemctl` with a verb that only answers ([`SYSTEMCTL_ANSWERS`]). Every other verb acts, and `show`
//!   and `cat` print the unit's settings and its environment, which can hold secrets on a unit elsewhere.
//!
//! Each is the system's own program, named bare or from a system directory: `./pgrep` is a program of
//! that name and not the lookup.
//!
//! **The guard ([`acts`]).** A call that also signals, runs a program it is handed, wraps one, prints a
//! process's environment, or uses `ps` or `systemctl` in any other form stays held whole, as it was:
//! `kill $(pgrep -x theseusd)`, `pgrep theseusd | xargs kill` and `PID=$(pgrep -x theseusd); kill $PID`
//! still ask. Those names are read at every position a program can stand in, through any wrapper, and
//! in a line that is one word.
//!
//! **What this never was, said plainly.** The floor holds a NAME. A lookup in one call and `kill <pid>`
//! in a later one was never held (`ps -ef`, then `kill N`, needs no floored word), and nor was a lookup
//! whose name is spelled any other way (`pgrep -x 'theseus[d]'`, a unit named `theseusd.service`). So
//! what this exempts reaches nothing a respelling did not already reach unasked: the guard keeps the
//! plain compositions asking as they did, and is a reading, not a boundary. L1 is the boundary.
//!
//! **Two readings must agree.** The floor's own split (`shell_commands`) ends a command at `$(`, so in
//! `ps -p $(pgrep -x theseusd) e` the `e` lands in a command of its own and `ps` looks clean. So the
//! guard reads every command again with each substitution kept in its place ([`commands_of`]), and an
//! exemption needs both readings: every command the floor holds for the daemon is a lookup, and every
//! command of the faithful reading that names it is one too. A reading the guard cannot finish holds.

use super::{
    code_lines, introduces_a_program, normalized_argv, program_positions, runs_program,
    shell_commands, DAEMON_BINARY, LINES_READ,
};

/// Where a lookup may be named from besides its bare name: the system's own program directories.
const SYSTEM_DIRS: [&str; 4] = ["/usr/bin/", "/bin/", "/usr/sbin/", "/sbin/"];

/// systemctl's verbs that only answer. Every other verb acts (`start`, `restart`, `kill`, `edit`,
/// `enable`, `mask`, …), and `show` and `cat` print the unit's settings and its environment.
const SYSTEMCTL_ANSWERS: [&str; 5] = [
    "status",
    "is-active",
    "is-enabled",
    "is-failed",
    "list-units",
];

/// systemctl's options a lookup may carry, each taking no value. Any other option holds the call: one
/// that takes a value as the next word could otherwise pass that value off as the verb
/// (`systemctl -p status restart theseusd` restarts it).
const SYSTEMCTL_FLAGS: [&str; 14] = [
    "--user",
    "--system",
    "-q",
    "--quiet",
    "--no-pager",
    "-l",
    "--full",
    "--no-legend",
    "-a",
    "--all",
    "--plain",
    "-r",
    "--recursive",
    "--failed",
];

/// The journal's output modes, the only values `systemctl -o` is read with.
const JOURNAL_OUTPUTS: [&str; 16] = [
    "short",
    "short-full",
    "short-iso",
    "short-iso-precise",
    "short-precise",
    "short-monotonic",
    "short-delta",
    "short-unix",
    "verbose",
    "export",
    "json",
    "json-pretty",
    "json-sse",
    "json-seq",
    "cat",
    "with-unit",
];

/// ps's SysV option letters that take no value: every process (`e`, `A`), its selections (`a`, `d`),
/// and its formats (`f`, `F`, `H`, `j`, `l`, `L`, `T`, `w`, `y`).
const PS_LETTERS: &str = "AadefFHjlLTwy";

/// ps's option letters whose value is the next word: a command name (`C`), a format (`o`, `O`) or a
/// process list (`p`). Only as a cluster's last letter: an attached value is never read.
const PS_VALUE_LETTERS: &str = "CoOp";

/// The names that act on what a lookup finds, read at every position a program can stand in, by base
/// name: those that signal (`kill`, `pkill`, `killall`, `skill`); those that run a program with what
/// they are handed or their words as a line (`xargs`, `parallel`, `eval`); and the wrappers that run
/// the program after them, the floor's own (`tests_floor_shapes`'s `WRAPPERS`, `sudo`, `ionice`) and
/// their kin. A wrapper missing here is no hole of this row's making: the signallers are read through
/// any wrapper, and whatever else a wrapper runs, it ran before with nothing floored named.
const ACTS: [&str; 28] = [
    "kill",
    "pkill",
    "killall",
    "skill",
    "xargs",
    "parallel",
    "eval",
    "exec",
    "command",
    "builtin",
    "nohup",
    "env",
    "timeout",
    "time",
    "sudo",
    "doas",
    "su",
    "runuser",
    "setsid",
    "stdbuf",
    "nice",
    "ionice",
    "chrt",
    "taskset",
    "flock",
    "watch",
    "script",
    "systemd-run",
];

/// How deep the faithful reading follows substitutions inside substitutions.
const DEPTH: usize = 8;

/// What a substitution leaves in its command's word: one word that holds no `$(`, backtick or
/// parenthesis, so `shell_commands` reads it as text.
const SUBSTITUTED: &str = "…";

/// The shell's reserved words a command follows (`if pgrep -x theseusd; then …`): not the command's
/// program. `for` and `case` are not here, since a WORD follows them (`WORDS_NO_COMMAND_FOLLOWS`).
const KEYWORDS: [&str; 9] = [
    "!", "{", "if", "then", "elif", "else", "do", "while", "until",
];

/// Whether every command of this call that names the daemon's binary at a program position only looks
/// it up, and nothing of the call acts on what it finds ([`acts`]). `floor_argvs` is the floor's own
/// reading of what the call runs; `runs` is the call's own argv and each step's, as given.
pub(super) fn only_looked_up(floor_argvs: &[Vec<String>], runs: &[&[String]]) -> bool {
    let daemon = [DAEMON_BINARY.to_string()];
    let mut named = floor_argvs.iter().filter(|a| runs_program(a, &daemon));
    // Nothing to excuse, and nothing more to read: most calls end here.
    let Some(first) = named.next() else {
        return false;
    };
    if !std::iter::once(first)
        .chain(named)
        .all(|a| is_lookup(&normalized_argv(proper(a))))
    {
        return false;
    }
    let Some(read) = faithful(runs) else {
        return false;
    };
    // A line that is one word gives no program, as the floor's own reading has it (`shell_argvs`):
    // `journalctl -eu theseusd` hands `theseusd` to a code flag's reading as a line of one word.
    read.iter()
        .filter(|(c, program)| *program && runs_program(&normalized_argv(c), &daemon))
        .all(|(c, _)| {
            let c = proper(c);
            c.first().is_some_and(|p| system_program(p)) && is_lookup(&normalized_argv(c))
        })
        && !acts(read.iter().map(|(c, _)| c))
}

/// A command without the reserved words in front of it ([`KEYWORDS`]).
fn proper(argv: &[String]) -> &[String] {
    let at = argv
        .iter()
        .position(|w| !KEYWORDS.contains(&w.as_str()))
        .unwrap_or(argv.len());
    &argv[at..]
}

/// Whether `argv` (its program by base name) is a lookup that only names what it is given: `pgrep`,
/// `pidof`, `ps`, `journalctl` or `systemctl`, each in the form the module doc gives.
pub(super) fn is_lookup(argv: &[String]) -> bool {
    let Some((program, args)) = argv.split_first() else {
        return false;
    };
    let asks_the_environment = || args.iter().any(|w| w.to_ascii_lowercase().contains("env"));
    match program.as_str() {
        "pgrep" | "pidof" => !asks_the_environment(),
        "journalctl" => true,
        "ps" => ps_prints_no_environment(args),
        "systemctl" => systemctl_answers(args),
        _ => false,
    }
}

/// A program word that is the system's own: a bare name, or a name in a system program directory.
fn system_program(word: &str) -> bool {
    !word.contains('/')
        || SYSTEM_DIRS.iter().any(|d| {
            word.strip_prefix(d)
                .is_some_and(|n| !n.is_empty() && !n.contains('/'))
        })
}

/// Whether `ps` with these arguments prints no process's environment, read strictly: every word is a
/// SysV cluster of [`PS_LETTERS`], ending at most in one of [`PS_VALUE_LETTERS`] whose value is the next
/// word; `--format`/`--pid` with theirs; or `--no-headers`, `--headers`, `--forest`. A format may not
/// name the environment. Any other word, a BSD word above all (`e`, `eww`, `aux e`), is not read.
///
/// Why so strict: `ps` re-reads a whole command as BSD when its SysV reading fails, and then a dash
/// cluster's `e` is the environment (`ps -ex`, `ps -ef -x`, both measured). Every word here is valid
/// SysV, so that re-reading has nothing to start from. `tests_floor_shapes`'s oracle runs `ps` on a
/// process whose environment holds a marker and holds this to every spelling that printed it
/// (`every_ps_spelling_that_prints_an_environment_is_held`).
pub(super) fn ps_prints_no_environment(args: &[String]) -> bool {
    let mut i = 0;
    while i < args.len() {
        let Some(takes_value) = ps_word(&args[i]) else {
            return false;
        };
        if takes_value {
            if args.get(i + 1).is_some_and(|v| names_env(v)) {
                return false;
            }
            i += 1;
        }
        i += 1;
    }
    true
}

/// One word of a strict `ps` reading: `Some(true)` when its value is the next word, `Some(false)` when it
/// takes none, `None` when it is not read.
fn ps_word(w: &str) -> Option<bool> {
    match w {
        "--no-headers" | "--headers" | "--forest" => return Some(false),
        "--format" | "--pid" => return Some(true),
        _ => {}
    }
    if let Some(v) = w
        .strip_prefix("--format=")
        .or_else(|| w.strip_prefix("--pid="))
    {
        return (!names_env(v)).then_some(false);
    }
    let cluster = w
        .strip_prefix('-')
        .filter(|c| !c.is_empty() && !c.starts_with('-'))?;
    let last = cluster.chars().last()?;
    let body = &cluster[..cluster.len() - last.len_utf8()];
    if !body.chars().all(|c| PS_LETTERS.contains(c)) {
        return None;
    }
    match (PS_LETTERS.contains(last), PS_VALUE_LETTERS.contains(last)) {
        (true, _) => Some(false),
        (_, true) => Some(true),
        _ => None,
    }
}

fn names_env(v: &str) -> bool {
    v.to_ascii_lowercase().contains("env")
}

/// Whether `systemctl` with these arguments only answers: its verb, the first word that is no option, is
/// one of [`SYSTEMCTL_ANSWERS`], and every option is one of [`SYSTEMCTL_FLAGS`], a number of journal lines
/// (`-n 20`, `--lines=20`), a journal output mode (`-o cat`), or a unit type or state (`--type=service`).
/// A value is read only where it can be checked, so no value passes for the verb.
pub(super) fn systemctl_answers(args: &[String]) -> bool {
    let mut verb: Option<&str> = None;
    let mut i = 0;
    while i < args.len() {
        let w = args[i].as_str();
        if !w.starts_with('-') {
            verb.get_or_insert(w);
        } else if w == "-n" || w == "--lines" || w == "-o" || w == "--output" {
            i += 1;
            let lines = w == "-n" || w == "--lines";
            let ok = args.get(i).is_some_and(|v| match lines {
                true => digits(v),
                false => JOURNAL_OUTPUTS.contains(&v.as_str()),
            });
            if !ok {
                return false;
            }
        } else if !systemctl_option(w) {
            return false;
        }
        i += 1;
    }
    verb.is_some_and(|v| SYSTEMCTL_ANSWERS.contains(&v))
}

/// One of systemctl's options a lookup may carry, with its value attached when it has one.
fn systemctl_option(w: &str) -> bool {
    if SYSTEMCTL_FLAGS.contains(&w) {
        return true;
    }
    if let Some(n) = w
        .strip_prefix("--lines=")
        .or_else(|| w.strip_prefix("-n").filter(|n| !n.is_empty()))
    {
        return digits(n);
    }
    if let Some(o) = w.strip_prefix("--output=") {
        return JOURNAL_OUTPUTS.contains(&o);
    }
    w.strip_prefix("--type=")
        .or_else(|| w.strip_prefix("--state="))
        .is_some_and(|v| {
            !v.is_empty()
                && v.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == ',' || c == '-')
        })
}

fn digits(v: &str) -> bool {
    !v.is_empty() && v.chars().all(|c| c.is_ascii_digit())
}

/// Whether anything of the call acts on what a lookup finds: a name of [`ACTS`] at a program position
/// of any command, by base name and trimmed (`"kill "` is what a substitution leaves of a quoted
/// line); a flag whose argument is a program (`find -exec`); a word naming a process's environment
/// (`/proc/<pid>/environ`); or a `ps` or `systemctl` that is not a lookup's.
pub(super) fn acts<'a>(mut commands: impl Iterator<Item = &'a Vec<String>>) -> bool {
    commands.any(|c| {
        let n = normalized_argv(c);
        let base = |w: &str| {
            std::path::Path::new(w.trim())
                .file_name()
                .map(|b| b.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        program_positions(&n).any(|i| ACTS.contains(&base(&n[i]).as_str()))
            || n.iter().any(|w| introduces_a_program(w))
            || c.iter().any(|w| w.contains("environ"))
            || match n.first().map(String::as_str) {
                Some("ps") => !ps_prints_no_environment(&n[1..]),
                Some("systemctl") => !systemctl_answers(&n[1..]),
                _ => false,
            }
    })
}

/// Every command of the call, read faithfully: its own argv and each step's, and every command of
/// every line any of them runs, a substitution's own commands among them, each line read with its
/// substitutions kept in their place ([`commands_of`]). Leading `VAR=value` words are dropped, as the
/// floor drops them. Each command says whether it is a program the floor would read: the call's own
/// and each step's are, and a line's are when the text they came from has two words or more. None
/// when there is more to read than the floor's own `LINES_READ` lines: the call is then not
/// exempted, as the floor holds rather than passes what it did not read.
fn faithful(runs: &[&[String]]) -> Option<Vec<(Vec<String>, bool)>> {
    let mut commands: Vec<(Vec<String>, bool)> = vec![];
    let mut lines: Vec<String> = vec![];
    let mut take = |argv: Vec<String>, program: bool, lines: &mut Vec<String>| -> Option<()> {
        for line in code_lines(&argv) {
            if !lines.iter().any(|l| l == line) {
                lines.push(line.to_string());
            }
        }
        let argv = without_assignments(argv);
        if !argv.is_empty() {
            commands.push((argv, program));
        }
        (lines.len() <= LINES_READ).then_some(())
    };
    for a in runs.iter().filter(|a| !a.is_empty()) {
        take(a.to_vec(), true, &mut lines)?;
    }
    let mut next = 0;
    while let Some(line) = lines.get(next).cloned() {
        next += 1;
        for (c, program) in commands_of(&line, 0)? {
            take(c, program, &mut lines)?;
        }
    }
    Some(commands)
}

/// `argv` without the `VAR=value` words a shell sets for its one command.
fn without_assignments(argv: Vec<String>) -> Vec<String> {
    let at = argv
        .iter()
        .position(|w| {
            !w.split_once('=')
                .is_some_and(|(k, _)| !k.is_empty() && !k.starts_with('-'))
        })
        .unwrap_or(argv.len());
    argv[at..].to_vec()
}

/// The commands of a line as a shell runs them, with each substitution (`$(…)`, backticks, `<(…)`,
/// `>(…)`) kept in its place as [`SUBSTITUTED`] and its own commands read in their turn, so a
/// command does not end where a substitution begins (`ps -p $(pgrep -x theseusd) e` is one `ps`).
/// Each command with whether its text (the line's, or a substitution's) has two words or more, the
/// floor's test for a line that gives programs. None past [`DEPTH`] substitutions deep.
pub(super) fn commands_of(line: &str, depth: usize) -> Option<Vec<(Vec<String>, bool)>> {
    if depth > DEPTH {
        return None;
    }
    let (outer, inner) = lift(line);
    let commands = shell_commands(&outer);
    let program = commands.iter().map(Vec::len).sum::<usize>() >= 2;
    let mut out: Vec<(Vec<String>, bool)> = commands.into_iter().map(|c| (c, program)).collect();
    for text in inner {
        out.extend(commands_of(&text, depth + 1)?);
    }
    Some(out)
}

/// `line` with each outermost substitution replaced by [`SUBSTITUTED`], and the text of each.
fn lift(line: &str) -> (String, Vec<String>) {
    let chars: Vec<char> = line.chars().collect();
    let mut outer = String::with_capacity(line.len());
    let mut inner: Vec<String> = vec![];
    let mut quote: Option<char> = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        // `$(` and a backtick substitute inside double quotes as well; `<(` and `>(` only outside
        // quotes; nothing does inside single quotes.
        let opens = match (c, chars.get(i + 1), quote) {
            (_, _, Some('\'')) => false,
            ('$', Some('('), _) | ('`', _, _) => true,
            ('<' | '>', Some('('), None) => true,
            _ => false,
        };
        match c {
            '\\' if quote != Some('\'') => {
                outer.extend(chars.get(i..i + 2).unwrap_or(&chars[i..]));
                i += 2;
                continue;
            }
            _ if opens => {
                let (text, end) = match c {
                    '`' => until_backtick(&chars, i + 1),
                    _ => until_close(&chars, i + 2),
                };
                inner.push(text);
                outer.push_str(SUBSTITUTED);
                i = end;
                continue;
            }
            '\'' | '"' if quote.is_none() => quote = Some(c),
            _ if quote == Some(c) => quote = None,
            _ => {}
        }
        outer.push(c);
        i += 1;
    }
    (outer, inner)
}

/// The text of a `$(` substitution from `from` to its closing `)`, and the index after it: parentheses
/// are counted outside quotes, so a subshell inside it does not close it. A text with no close runs to
/// the end of the line.
fn until_close(chars: &[char], from: usize) -> (String, usize) {
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut i = from;
    while i < chars.len() {
        match (chars[i], quote) {
            ('\\', q) if q != Some('\'') => i += 1,
            ('\'' | '"', None) => quote = Some(chars[i]),
            (c, Some(q)) if c == q => quote = None,
            ('(', None) => depth += 1,
            (')', None) if depth == 0 => return (chars[from..i].iter().collect(), i + 1),
            (')', None) => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    (chars[from..].iter().collect(), chars.len())
}

/// The text of a backtick substitution from `from` to its closing backtick, and the index after it.
fn until_backtick(chars: &[char], from: usize) -> (String, usize) {
    let mut i = from;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 1,
            '`' => return (chars[from..i].iter().collect(), i + 1),
            _ => {}
        }
        i += 1;
    }
    (chars[from..].iter().collect(), chars.len())
}
