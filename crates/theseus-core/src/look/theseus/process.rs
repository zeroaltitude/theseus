//! `look.theseus`'s `process` part (the owner's amendment to #230, 2026-12-05): the daemon as a process. Its pid, how
//! long it has run and since when, the memory it holds now and at most, the binary it runs (and whether that file
//! has been replaced since it started, so that a restart would run another build), the build it is, and its user
//! unit's state and last start, as systemd gives them. It is what `pgrep theseusd`, `ps -o rss`, `ls -l` of the
//! installed binary and `systemctl --user status theseusd` were run for.
//!
//! **What it never gives.** The daemon's environment, its arguments, its open files and its sockets: it reads its
//! own `stat` (`theseus_tools::sys::own_rss`) and its own resource usage, and the one program it asks is
//! `systemctl --user show`, for four properties of the one unit whose name it read from its own cgroup and checked
//! (`system.rs`).

use std::fmt::Write;

use theseus_tools::sys;

use super::system::{self, System};
use crate::Core;

/// The `.service` unit this process runs in, from `/proc/self/cgroup`: the deepest path component of the first line
/// that names one, but never the user manager's own (`user@1000.service` holds every program a login started). `None`
/// for a process a shell or a login session started. A name that is not plain (it starts with `-`, holds anything
/// but letters, digits and `:_.@\-`, or is over 128 characters) is not taken: it is handed to `systemctl` as an
/// argument.
pub(super) fn unit_of(cgroup: &str) -> Option<String> {
    cgroup.lines().find_map(|l| {
        let path = l.rsplit(':').next()?;
        let unit = path
            .rsplit('/')
            .find(|c| c.ends_with(".service") && !c.starts_with("user@"))?;
        let plain = unit.len() <= 128
            && unit
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric())
            && unit
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || ":_.@\\-".contains(c));
        plain.then(|| unit.to_string())
    })
}

/// A unit's property from `systemctl show`'s `Key=Value` lines; `None` for one it did not give or gave empty.
pub(super) fn property<'a>(show: &'a str, key: &str) -> Option<&'a str> {
    show.lines()
        .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

/// The arguments of `systemctl`: the unit's four properties and nothing else of it.
pub(super) fn show_args(unit: &str) -> Vec<String> {
    let mut a: Vec<String> = ["--user", "--no-pager", "show"]
        .into_iter()
        .map(String::from)
        .collect();
    for p in [
        "ActiveState",
        "SubState",
        "ActiveEnterTimestamp",
        "NRestarts",
    ] {
        a.push("-p".into());
        a.push(p.into());
    }
    a.push("--".into());
    a.push(unit.into());
    a
}

/// The part's words.
pub(super) async fn words(core: &Core, system: &System) -> String {
    let h = core.health();
    let now = i64::try_from(theseus_protocol::now_unix_ms() / 1000).unwrap_or(0);
    let up = i64::try_from(h.uptime_secs).unwrap_or(0);
    let memory = match (sys::own_rss(), sys::own_peak_rss()) {
        (Some(now), Some(peak)) => format!("{} (at most {})", sys::size(now), sys::size(peak)),
        (Some(now), None) => sys::size(now),
        _ => "unknown".to_string(),
    };
    let mut out = String::from("Process:\n");
    let _ = writeln!(
        out,
        "- pid {} · up {} (since {}) · memory {memory}",
        std::process::id(),
        sys::elapsed(h.uptime_secs),
        sys::utc(now - up),
    );
    let _ = writeln!(out, "- binary: {}", binary());
    let _ = writeln!(
        out,
        "- build: Theseus {} · commit {}",
        sys::clean(&h.build.version),
        h.build
            .commit
            .as_deref()
            .map_or("unknown".to_string(), |c| sys::clean(
                crate::scrub::safe::head(c, 12).0
            )),
    );
    let _ = writeln!(out, "- unit: {}", unit_words(system).await);
    out
}

/// The running binary, and whether its file has been replaced since the daemon started.
fn binary() -> String {
    let Ok(p) = std::env::current_exe() else {
        return "unknown".to_string();
    };
    let s = p.to_string_lossy().into_owned();
    let (path, replaced) = match s.strip_suffix(" (deleted)") {
        Some(path) => (path.to_string(), true),
        None => (s, false),
    };
    let shown = crate::scrub::safe::head_marked(&sys::clean(&path), 200);
    match replaced {
        true => format!(
            "{shown} (that file has been replaced since this daemon started: a restart runs another build)"
        ),
        false => shown,
    }
}

/// The user unit's state: its name, `active (running)`, when it last started and how many times systemd restarted it.
async fn unit_words(system: &System) -> String {
    let cgroup = std::fs::read_to_string(&system.cgroup).unwrap_or_default();
    let Some(unit) = unit_of(&cgroup) else {
        return "not run by a systemd user unit (a shell or a session started it)".to_string();
    };
    match system::run(&system.systemctl, &show_args(&unit), system.wait).await {
        Err(f) => format!("{unit} (its state is not known: {})", f.words("systemctl")),
        Ok(show) => unit_line(&unit, &show),
    }
}

/// The line for a unit, from what `systemctl show` said of it.
pub(super) fn unit_line(unit: &str, show: &str) -> String {
    let get = |k| property(show, k).map(|v| crate::scrub::safe::head_marked(&sys::clean(v), 80));
    let state = match (get("ActiveState"), get("SubState")) {
        (Some(a), Some(s)) => format!("{a} ({s})"),
        (Some(a), None) => a,
        _ => "state not given".to_string(),
    };
    let mut line = format!(
        "{} · {state}",
        crate::scrub::safe::head_marked(&sys::clean(unit), 128)
    );
    if let Some(t) = get("ActiveEnterTimestamp") {
        let _ = write!(line, " · last start {t}");
    }
    if let Some(n) = get("NRestarts") {
        let _ = write!(line, " · restarted {n} time(s) by systemd");
    }
    line
}
