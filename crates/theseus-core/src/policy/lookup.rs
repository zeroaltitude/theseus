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
//! **The rest of the call is read by what it MAY hold, never by what it may not ([`alongside`]).** A call
//! is exempt only when every command in it is a lookup in its own form, a program of [`ALONGSIDE`] (text
//! filters and answers that run nothing they are handed), `set` with the options that stop a shell on an
//! error, or a shell given one line to run, whose commands are read in their turn. Each program must be
//! named outright (no variable, no substitution: `$(pgrep -lx theseusd | cut -d' ' -f2) --version` runs
//! what the lookup found), be the system's own, name no path but a device, and carry no variable in front
//! of it but a locale's or the like ([`PREFIXES`]); an assignment alone may not set one that chooses what
//! runs ([`RESERVED`]). Anything else, known or not, keeps the whole call asking, as it did: `kill`,
//! `xargs`, a wrapper, `eval`, `trap`, a function or an alias defined in the line, `set -x`, a reserved
//! word in front of a `ps` that prints the environment. Round 1 of the review broke a guard that listed
//! what may NOT stand beside a lookup three ways in one afternoon; a list of what may cannot be broken by
//! a name nobody listed, only made to ask more often than it must. Round 2 then held each program on the
//! list to what it can do with what it is handed: `test`, `[` and `[[` evaluate a subscript in a quoted
//! argument and are off it, and a filter that can read a file may not be named one the shell computes
//! ([`FILE_READERS`]), nor carry a closing word's redirect from one ([`CLOSERS`]). Round 3 found that a
//! computed word can BE options (the shell splits an unquoted expansion into words): a word the shell
//! computes, or a glob or a brace expansion the shell makes words of, is allowed only where it is inert,
//! as data to `echo`, `printf` (after a format written out) and the like, as `grep`'s quoted pattern
//! that starts written out, and as an assignment's value; a lookup takes none, a long option is read
//! under any start of its name, and a redirect may read only a file written out ([`SPLIT`], [`READS`]). Nor may an exempted call write a
//! file, since a file written in one command is read by the next (a shell's startup file, then the
//! shell): a redirect that writes may name only a descriptor or a device ([`WRITES`]), and `uniq` no
//! file at all.
//!
//! **What this never was, said plainly.** The floor holds a NAME. A lookup in one call and `kill <pid>`
//! in a later one was never held (`ps -ef`, then `kill N`, needs no floored word), and nor was a lookup
//! whose name is spelled any other way (`pgrep -x 'theseus[d]'`, a unit named `theseusd.service`). A
//! program of the same name planted where the shell looks first was never seen either. So what this
//! exempts reaches nothing a respelling did not already reach unasked: the reading keeps the plain
//! compositions asking as they did, and it is a reading, not a boundary. L1 is the boundary.
//!
//! **Two readings must agree.** The floor's own split (`shell_commands`) ends a command at `$(`, so in
//! `ps -p $(pgrep -x theseusd) e` the `e` lands in a command of its own and `ps` looks clean. So every
//! command is read again with each substitution kept in its place ([`commands_of`]), and an exemption
//! needs both readings: every command the floor holds for the daemon is a lookup, and every command of
//! the faithful reading may stand beside one. A reading that cannot be finished exempts nothing.

use super::{code_lines, normalized_argv, runs_program, shell_commands, DAEMON_BINARY, LINES_READ};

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

/// The programs that may stand beside a lookup in a call it exempts: text filters and answers that read
/// their input, or the host's name tables or sockets, and run nothing they are handed; and the shell's
/// words that close a compound ([`CLOSERS`]). Not here, on purpose: `sort` (`--compress-program` runs
/// one), `sed` (its `e` runs one), `awk` (`system()`), `rg` (`--pre`), `find` (`-exec`), `xargs`, every
/// interpreter, and `test`, `[` and `[[`, which evaluate an array subscript or an arithmetic operand
/// they are handed, a command substitution inside a quote included (review round 2:
/// `test -v 'a[$(kill "$PID")0]'` runs the `kill`).
const ALONGSIDE: [&str; 26] = [
    ":", "cat", "column", "cut", "date", "done", "echo", "egrep", "esac", "false", "fgrep", "fi",
    "getent", "grep", "head", "nl", "printf", "sleep", "ss", "tac", "tail", "tr", "true", "uniq",
    "wc", "}",
];

/// The programs of [`ALONGSIDE`] that can read a file they are named, or their input redirected from
/// one (`tr a b < "$F"`): none may be named one the shell computes (`cat "$F"`, where `F` was built
/// from what a lookup found: review round 2's `/proc/<pid>/environ` spelled with `printf` and no slash),
/// and none may be told to read its patterns or dates from one. `grep`'s own pattern may be computed
/// (`grep "pid=$PID,"`).
const FILE_READERS: [&str; 15] = [
    "cat", "column", "cut", "date", "egrep", "fgrep", "grep", "head", "nl", "ss", "tac", "tail",
    "tr", "uniq", "wc",
];

/// The shell's words that close a compound: they run nothing, and may carry only a redirect to a
/// descriptor or a device (`done < "$F"` would feed a file to the loop).
const CLOSERS: [&str; 4] = ["done", "esac", "fi", "}"];

/// The shells a call may give one line to run: its commands are read in their turn.
const SHELLS: [&str; 5] = ["bash", "sh", "dash", "zsh", "ksh"];

/// The only paths a word of an exempted call may name: the null device and the standard streams. A
/// filter given any other path could read one (`/proc/<pid>/environ` is the daemon's environment).
const DEVICES: [&str; 4] = ["/dev/null", "/dev/stdin", "/dev/stdout", "/dev/stderr"];

/// The variables a command may be given for itself (`LC_ALL=C grep …`): the locale (and `LC_*`), the
/// time zone, the screen's size, colour. Any other (`PATH=`, `LD_PRELOAD=`, `BASH_ENV=`,
/// `SYSTEMD_PAGER=`) can choose what runs, and keeps the call asking.
const PREFIXES: [&str; 7] = [
    "LANG",
    "LANGUAGE",
    "TZ",
    "COLUMNS",
    "LINES",
    "NO_COLOR",
    "SYSTEMD_COLORS",
];

/// The shell variables an assignment alone may not set in an exempted call, each of which chooses what a
/// later command runs, loads or prints first (with the families `LD_*`, `BASH_*`, `SYSTEMD_*` and
/// `LESS*`, [`reserved`]).
const RESERVED: [&str; 14] = [
    "PATH",
    "ENV",
    "PS0",
    "PS1",
    "PS4",
    "PROMPT_COMMAND",
    "IFS",
    "SHELLOPTS",
    "BASHOPTS",
    "CDPATH",
    "GLOBIGNORE",
    "HOME",
    "FPATH",
    "PAGER",
];

/// How deep the faithful reading follows substitutions inside substitutions.
const DEPTH: usize = 8;

/// What a substitution leaves in its command's word: one word that holds no `$(`, backtick or
/// parenthesis, so `shell_commands` reads it as text.
const SUBSTITUTED: &str = "…";

/// What an expansion outside quotes leaves beside itself in its word (`$P`, `$(…)`, `${…}`): the shell
/// splits and globs such a word, so it may become several words, options among them (review round 3:
/// `P="<pid> eww"; ps -p $P` prints the environment).
const SPLIT: char = '⧖';

/// What an input redirect leaves in front of the word it reads from (`cat < "$F"`, `grep < "$F" -a .`):
/// that word is a file the command reads, wherever it stands among the others.
const READS: char = '⇐';

/// What a redirect that writes leaves in front of the word it names (`>`, `>>`, `>|`, `>&`, `&>`, `<>`):
/// a file the command writes, or a descriptor.
const WRITES: char = '⇒';

/// What `${` becomes, since `shell_commands` would end a command at it: the expansion stays one word.
const BRACE: char = '⦃';

/// The shell's reserved words a command follows (`if pgrep -x theseusd; then …`): not the command's
/// program. `for` and `case` are not here, since a WORD follows them (`WORDS_NO_COMMAND_FOLLOWS`), and a
/// call holding either is not exempted.
const KEYWORDS: [&str; 9] = [
    "!", "{", "if", "then", "elif", "else", "do", "while", "until",
];

/// Whether every command of this call that names the daemon's binary at a program position only looks
/// it up, and every command of the call may stand beside a lookup ([`alongside`]). `floor_argvs` is the
/// floor's own reading of what the call runs; `runs` is the call's own argv and each step's, as given.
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
    read.iter().all(|c| alongside(c))
        && read
            .iter()
            .map(|c| proper(command_of(c)))
            .filter(|c| runs_program(&normalized_argv(c), &daemon))
            .all(|c| is_lookup(&normalized_argv(c)))
}

/// A command without the reserved words in front of it ([`KEYWORDS`]).
fn proper(argv: &[String]) -> &[String] {
    let at = argv
        .iter()
        .position(|w| !KEYWORDS.contains(&w.as_str()))
        .unwrap_or(argv.len());
    &argv[at..]
}

/// A command without the `NAME=value` words a shell sets for it.
fn command_of(argv: &[String]) -> &[String] {
    let at = argv
        .iter()
        .position(|w| assigned(w).is_none())
        .unwrap_or(argv.len());
    &argv[at..]
}

/// The name a `NAME=value` word assigns, when it is one.
fn assigned(w: &str) -> Option<&str> {
    let (name, _) = w.split_once('=')?;
    let mut chars = name.chars();
    let first = chars.next()?;
    ((first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_'))
    .then_some(name)
}

/// Whether an assignment alone may not set `name` in an exempted call ([`RESERVED`]).
fn reserved(name: &str) -> bool {
    RESERVED.contains(&name)
        || ["LD_", "BASH_", "SYSTEMD_", "LESS"]
            .iter()
            .any(|p| name.starts_with(p))
}

/// Whether the command `c` (as the faithful reading gives it, assignments and reserved words included)
/// may stand in a call this exempts. See the module doc.
fn alongside(c: &[String]) -> bool {
    let vars = &c[..c.len() - command_of(c).len()];
    let cmd = proper(command_of(c));
    // A redirect may feed a command only a file named outright, since a computed one is any file at
    // all, and may write only to a descriptor or a device.
    if c.iter().any(|w| {
        w.contains("environ")
            || !plain_expansions(w)
            || w.strip_prefix(READS).is_some_and(computed)
            || w.strip_prefix(WRITES)
                .is_some_and(|f| !descriptor_or_device(f))
    }) {
        return false;
    }
    let Some(program) = cmd.first() else {
        // Assignments alone set shell variables for the commands after them: never one that
        // chooses what runs, and never a path (`F=/proc/…/environ; cat $F`).
        return vars
            .iter()
            .all(|v| assigned(v).is_some_and(|n| !reserved(n)) && !names_a_path(v));
    };
    let prefixes_ok = vars
        .iter()
        .filter_map(|v| assigned(v))
        .all(|n| PREFIXES.contains(&n) || n.starts_with("LC_"));
    if !prefixes_ok || computed(program) || !system_program(program) {
        return false;
    }
    let n = normalized_argv(cmd);
    // A shell's line is not a path: its commands are read, and judged, in their turn.
    let line = match SHELLS.contains(&n[0].as_str()) {
        true => code_lines(&n).first().map(|l| l.to_string()),
        false => None,
    };
    if vars
        .iter()
        .chain(&cmd[1..])
        .any(|w| Some(w.as_str()) != line.as_deref() && names_a_path(w))
    {
        return false;
    }
    match n[0].as_str() {
        p if SHELLS.contains(&p) => one_line(&n),
        "set" => n[1..].iter().all(|w| stops_on_errors(w)),
        "printf" => printf_inert(&n[1..]),
        "grep" | "egrep" | "fgrep" => grep_inert(&n[1..]),
        p if CLOSERS.contains(&p) => n[1..]
            .iter()
            .all(|w| descriptor_or_device(w.trim_start_matches([READS, WRITES]))),
        // `uniq`'s second operand is a file it writes (`uniq - F`).
        "uniq" => reads_no_computed_word(&n) && names_no_file(&n[1..]),
        p if FILE_READERS.contains(&p) => reads_no_computed_word(&n),
        // `getent -s` names the module that answers: a computed word could be that option.
        "getent" => !n[1..].iter().any(|w| computed(w)),
        p if ALONGSIDE.contains(&p) => true,
        // A lookup is given no computed word: one can carry options in (`ps -p $P`).
        _ => !n[1..].iter().any(|w| computed(w)) && is_lookup(&n),
    }
}

/// `printf` whose format is written out: a computed first word can be `-v`, which assigns, and
/// evaluates a subscript in the name it assigns (`V=-v; printf "$V" 'a[$(…)0]' x`). Its other words
/// are data: printf evaluates none of them (measured for every conversion).
fn printf_inert(args: &[String]) -> bool {
    let args = match args.first() {
        Some(w) if w == "--" => &args[1..],
        _ => args,
    };
    args.first()
        .is_none_or(|format| !computed(format) && !format.starts_with('-'))
}

/// `grep` with only options that read nothing and take no value ([`GREP_LETTERS`], [`GREP_LONG`]),
/// written out; its pattern, the first other word, written out or computed inside quotes; and any
/// file after it written out. Not `-e`/`-f` (a pattern or a file of them by option), not `-r`, not an
/// abbreviated long option (`--reg=.` is `--regexp`), and not a pattern the shell splits into options.
fn grep_inert(args: &[String]) -> bool {
    let mut pattern_seen = false;
    for w in args {
        if w.starts_with(READS) {
            continue;
        }
        if w.starts_with('-') && w.len() > 1 {
            let known = match w.strip_prefix("--") {
                Some(_) => GREP_LONG.contains(&w.as_str()),
                None => w[1..].chars().all(|c| GREP_LETTERS.contains(c)),
            };
            if !known || computed(w) {
                return false;
            }
            continue;
        }
        // A computed pattern is one word only inside quotes, and an option still when its value
        // starts with `-` (`grep "$X"`, `X=--file=…`): it must start written out.
        let as_pattern = !pattern_seen && !w.contains(SPLIT) && !starts_computed(w);
        if computed(w) && !as_pattern {
            return false;
        }
        pattern_seen = true;
    }
    true
}

/// Whether every `${…}` in a word is a plain one, `${NAME}` or `${NAME-…}`, `${NAME:-…}`, `${NAME+…}`,
/// `${NAME:+…}`, and it holds no `$[…]`. The others can evaluate what a variable holds: an offset
/// (`${S:X}`) or a subscript (`${A[X]}`) is arithmetic, and arithmetic runs a command substitution in
/// an array subscript of the value (`X='a[$(…)]'; echo ${S:X}`); `${X@P}` expands the value as a
/// prompt, substitutions included; `$[…]` is arithmetic. (`$((…))` is read as commands, and asks.)
fn plain_expansions(w: &str) -> bool {
    if w.replace(SPLIT, "").contains("$[") {
        return false;
    }
    let mut rest = w;
    while let Some(at) = rest.find(BRACE) {
        let after = &rest[at + BRACE.len_utf8()..];
        let end = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(after.len());
        let (name, op) = after.split_at(end);
        if name.is_empty()
            || !["}", "-", ":-", "+", ":+"]
                .iter()
                .any(|o| op.starts_with(o))
        {
            return false;
        }
        rest = op;
    }
    true
}

/// Whether a word's first character is the shell's to choose (`$X`, `$'…'`, a substitution).
fn starts_computed(w: &str) -> bool {
    w.starts_with(['$', '`', SPLIT]) || w.starts_with(SUBSTITUTED)
}

/// Whether `w` is a long option that `getopt_long` reads as `long`: any unique start of it, a value
/// after `=` included (`--reg=.` is `--regexp=.`, `--di=F` is `--diag=F`).
fn abbreviates(w: &str, long: &str) -> bool {
    let name = w.split_once('=').map_or(w, |(n, _)| n);
    name.len() > 2 && long.starts_with(name)
}

/// grep's short options that read nothing and take no value.
const GREP_LETTERS: &str = "acEFGhHiIlLnoPqsvwxzZ";

/// grep's long options that read nothing and take no value, each spelled whole.
const GREP_LONG: [&str; 22] = [
    "--color",
    "--colour",
    "--color=auto",
    "--color=never",
    "--color=always",
    "--count",
    "--extended-regexp",
    "--fixed-strings",
    "--basic-regexp",
    "--perl-regexp",
    "--ignore-case",
    "--invert-match",
    "--word-regexp",
    "--line-regexp",
    "--line-number",
    "--no-filename",
    "--with-filename",
    "--only-matching",
    "--quiet",
    "--silent",
    "--text",
    "--files-with-matches",
];

/// A file reader of [`FILE_READERS`] given no computed word at all (a file, or an option's value), and
/// not told to read dates (`date -f`), socket filters (`ss -F`) or the files to read (`wc
/// --files0-from`) from a file, nor to write one (`ss -D`) or kill sockets (`ss -K`), under any start
/// of the long option's name ([`abbreviates`]).
fn reads_no_computed_word(n: &[String]) -> bool {
    let cluster_has = |w: &str, cs: &str| {
        w.strip_prefix('-')
            .is_some_and(|f| !f.starts_with('-') && f.chars().any(|c| cs.contains(c)))
    };
    let refused = |w: &String| match n[0].as_str() {
        "date" => cluster_has(w, "f") || abbreviates(w, "--file"),
        // A file that lists the files to read: their names are never read here.
        "wc" => abbreviates(w, "--files0-from"),
        "ss" => {
            cluster_has(w, "FDK")
                || ["--filter", "--diag", "--kill"]
                    .iter()
                    .any(|l| abbreviates(w, l))
        }
        _ => false,
    };
    !n[1..].iter().any(|w| computed(w) || refused(w))
}

/// Whether a redirect's word is a descriptor (`2`, or `-` to close one) or a device ([`DEVICES`]).
fn descriptor_or_device(w: &str) -> bool {
    digits(w) || w == "-" || DEVICES.contains(&w)
}

/// A program given options and no operand (`uniq -c`): every word an option, a count after one that
/// takes it, or a redirect's, and no `--` after which an option's spelling names a file.
fn names_no_file(args: &[String]) -> bool {
    let mut count_next = false;
    args.iter().all(|w| {
        let counted = std::mem::take(&mut count_next) && digits(w);
        count_next = matches!(w.as_str(), "-f" | "-s" | "-w");
        counted || w.starts_with([READS, WRITES]) || (w.starts_with('-') && w != "-" && w != "--")
    })
}

/// A word the shell computes: a variable, a substitution, or a quote around one.
fn computed(w: &str) -> bool {
    w.contains('$') || w.contains('`') || w.contains(SUBSTITUTED) || w.contains(SPLIT)
}

/// Whether a word names a path other than a device ([`DEVICES`]): one with a `/` in it or that starts
/// with `~`, judged by its value when it is `NAME=value` or `--flag=value`.
fn names_a_path(w: &str) -> bool {
    let w = w.trim_start_matches([READS, WRITES]);
    let v = w.split_once('=').map_or(w, |(_, v)| v);
    (v.contains('/') || v.starts_with('~') || w.contains('/')) && !DEVICES.contains(&v)
}

/// A shell given exactly one line to run, and no other word but its own few flags: words after the
/// line would be the line's `$1`, `$2`, … (`bash -c '"$@"' _ theseusd --version` runs the daemon). The
/// flags are `-c` with `-e`, `-u` or `-l` (a login shell reads the user's own profile, as any shell
/// the owner starts does), and `--norc` or `--noprofile`: not `-i` or `--rcfile` (a file of commands
/// named in the call), not `-o`/`-O` (an option's name follows), not `-x` (`PS4`).
fn one_line(argv: &[String]) -> bool {
    let lines = code_lines(argv);
    let [line] = lines.as_slice() else {
        return false;
    };
    let flag = |w: &str| {
        ["--norc", "--noprofile"].contains(&w)
            || w.strip_prefix('-')
                .is_some_and(|f| !f.is_empty() && f.chars().all(|c| "celu".contains(c)))
    };
    argv[1..].iter().all(|w| w.as_str() == *line || flag(w))
}

/// `set` with only the options that make a shell stop on an error (`-e`, `-u`, `-o pipefail`): not `-x`,
/// whose trace runs what `PS4` holds.
fn stops_on_errors(w: &str) -> bool {
    let flags = w
        .strip_prefix('-')
        .or_else(|| w.strip_prefix('+'))
        .is_some_and(|f| !f.is_empty() && f.chars().all(|c| "euo".contains(c)));
    flags || ["pipefail", "errexit", "nounset"].contains(&w)
}

/// Whether `argv` (its program by base name) is a lookup that only names what it is given: `pgrep`,
/// `pidof`, `ps`, `journalctl` or `systemctl`, each in the form the module doc gives.
pub(super) fn is_lookup(argv: &[String]) -> bool {
    let Some((program, args)) = argv.split_first() else {
        return false;
    };
    // `--env` matches on a process's environment, under any start of its name (`--en`).
    let asks_the_environment = || {
        args.iter()
            .any(|w| w.to_ascii_lowercase().contains("env") || abbreviates(w, "--env"))
    };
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
/// SysV, so that re-reading has nothing to start from. `tests_floor_lookups`'s oracle runs `ps` on a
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

/// Every command of the call, read faithfully: its own argv and each step's, every command of the line
/// a shell among them is given, and every substitution's commands, each line read with its
/// substitutions kept in their place ([`commands_of`]). Only a shell's line is read as commands: any
/// other program that takes a line (`perl -e`, `find -exec`) may not stand beside a lookup at all
/// ([`alongside`]), and a filter's `-e` takes a pattern. None when there is more to read than the floor's
/// own `LINES_READ` lines: the call is then not exempted, as the floor holds rather than passes what it
/// did not read.
fn faithful(runs: &[&[String]]) -> Option<Vec<Vec<String>>> {
    let mut commands: Vec<Vec<String>> = vec![];
    let mut lines: Vec<String> = vec![];
    let mut take = |argv: Vec<String>, lines: &mut Vec<String>| -> Option<()> {
        let shell = proper(command_of(&argv)).first().is_some_and(|p| {
            SHELLS.contains(&normalized_argv(std::slice::from_ref(p))[0].as_str())
        });
        if shell {
            for line in code_lines(proper(command_of(&argv))) {
                if !lines.iter().any(|l| l == line) {
                    lines.push(line.to_string());
                }
            }
        }
        if !argv.is_empty() {
            commands.push(argv);
        }
        (lines.len() <= LINES_READ).then_some(())
    };
    for a in runs.iter().filter(|a| !a.is_empty()) {
        take(a.to_vec(), &mut lines)?;
    }
    let mut next = 0;
    while let Some(line) = lines.get(next).cloned() {
        next += 1;
        for c in commands_of(&line, 0)? {
            take(c, &mut lines)?;
        }
    }
    Some(commands)
}

/// The commands of a line as a shell runs them, with each substitution (`$(…)`, backticks, `<(…)`,
/// `>(…)`) kept in its place as [`SUBSTITUTED`] and its own commands read in their turn, so a command
/// does not end where a substitution begins (`ps -p $(pgrep -x theseusd) e` is one `ps`). A redirect to
/// or from a descriptor (`2>&1`, `&>`, `|&`) is a redirect, not a `&` that ends a command. None past
/// [`DEPTH`] substitutions deep.
pub(super) fn commands_of(line: &str, depth: usize) -> Option<Vec<Vec<String>>> {
    if depth > DEPTH {
        return None;
    }
    let (outer, inner) = lift(line);
    let mut out = shell_commands(&outer);
    for text in inner {
        out.extend(commands_of(&text, depth + 1)?);
    }
    Some(out)
}

/// `line` with each outermost substitution replaced by [`SUBSTITUTED`], and the text of each; a
/// descriptor redirect's `&` taken out, so `2>&1` reads as `2>1` and `&>` as `>`.
fn lift(line: &str) -> (String, Vec<String>) {
    let chars: Vec<char> = line.chars().collect();
    let mut outer = String::with_capacity(line.len());
    let mut inner: Vec<String> = vec![];
    let mut quote: Option<char> = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1);
        // `$(` and a backtick substitute inside double quotes as well; `<(` and `>(` only outside
        // quotes; nothing does inside single quotes.
        let opens = match (c, next, quote) {
            (_, _, Some('\'')) => false,
            ('$', Some('('), _) | ('`', _, _) => true,
            ('<' | '>', Some('('), None) => true,
            _ => false,
        };
        match (c, next, quote) {
            ('\\', _, q) if q != Some('\'') => {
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
                if quote.is_none() {
                    outer.push(SPLIT);
                }
                outer.push_str(SUBSTITUTED);
                i = end;
                continue;
            }
            // A variable (`$P`, `${P}`, `$1`, `$@`): computed, and split and globbed outside quotes.
            ('$', Some(&n), q)
                if q != Some('\'')
                    && (n == '{' || n.is_ascii_alphanumeric() || "_@*#?$!-".contains(n)) =>
            {
                // `"$@"` is several words even inside double quotes.
                if q.is_none() || n == '@' {
                    outer.push(SPLIT);
                }
                outer.push('$');
                i += 1;
                if n == '{' {
                    outer.push(BRACE);
                    i += 1;
                }
                continue;
            }
            // A redirect (`<`, `<&`; `>`, `>>`, `>|`, `>&`, `<>`; not `<<`, nor `<(` or `>(`, opened
            // above): the word after it is a file read or written, or a descriptor. A `&` or `|` in
            // the operator is taken out, so it neither ends the command nor chains another.
            ('<' | '>', n, None) if !(c == '<' && n == Some(&'<')) => {
                let mut mark = if c == '<' { READS } else { WRITES };
                outer.push(c);
                i += 1;
                match chars.get(i) {
                    Some('>') => {
                        outer.push('>');
                        mark = WRITES;
                        i += 1;
                    }
                    Some('&' | '|') => i += 1,
                    _ => {}
                }
                while matches!(chars.get(i), Some(' ' | '\t')) {
                    i += 1;
                }
                outer.push(mark);
                continue;
            }
            ('|', Some('&'), None) => {
                outer.push(c);
                i += 2;
                continue;
            }
            ('&', Some('>'), None) => {
                outer.push(' ');
                i += 1;
                continue;
            }
            ('\'' | '"', _, None) => quote = Some(c),
            (_, _, Some(q)) if c == q => quote = None,
            // A glob or a brace expansion outside quotes: the shell may make several words of it,
            // options among them (`ps -o {args,e}` is `ps -o args e`). A brace group's `{` stands
            // alone.
            ('*' | '?' | '[', _, None) => outer.push(SPLIT),
            ('{', Some(n), None) if !n.is_whitespace() => outer.push(SPLIT),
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
