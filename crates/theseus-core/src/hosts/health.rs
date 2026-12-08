//! Health's `hosts:` line (issue 87, slice 2; `docs/design/work-hosts.md` §2.4): each host's
//! reach and its plannable headroom inside the owner's ceilings, the caps its user manager allows,
//! `money lines inert at cost 0`, and the warnings: a resource note more than a tenth off what the
//! probe reads, credential-class files in a host's login (names only), a runner that is not this
//! build's, a host that cannot cap or measure a job.

use std::collections::BTreeMap;

use theseus_protocol::hosts::{HostProbe, HostsHealth};

use crate::config::work_hosts::{WorkHost, WorkHostsConfig};

/// How far a resource note may be from what the probe reads before health warns: a tenth.
pub const DRIFT: f64 = 0.10;

/// The hosts in the order health names them: `order` first, then the rest by name.
pub fn in_order(cfg: &WorkHostsConfig) -> Vec<(&str, &WorkHost)> {
    let mut out: Vec<(&str, &WorkHost)> = cfg
        .order
        .iter()
        .filter_map(|n| cfg.hosts.get_key_value(n).map(|(k, h)| (k.as_str(), h)))
        .collect();
    for (n, h) in &cfg.hosts {
        if !cfg.order.contains(n) {
            out.push((n.as_str(), h));
        }
    }
    out
}

/// The line, the warnings and the probes, or `None` when no host is listed.
pub fn health(
    cfg: &WorkHostsConfig,
    probes: &BTreeMap<String, HostProbe>,
    now_ms: u64,
) -> Option<HostsHealth> {
    if cfg.hosts.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    let mut warnings = Vec::new();
    let mut kept = Vec::new();
    for (name, h) in in_order(cfg) {
        let p = probes.get(name);
        parts.push(part(name, h, p, now_ms));
        if let Some(p) = p {
            warnings.extend(warn(name, h, p));
            kept.push(p.clone());
        }
    }
    Some(HostsHealth {
        line: format!("hosts: {}", parts.join(" | ")),
        warnings,
        probes: kept,
    })
}

/// The money lines in words.
fn money(h: &WorkHost) -> String {
    match h.money_inert() {
        true => "money lines inert at cost 0".into(),
        false => format!("money lines bind at ${:.2}/h", h.cost_usd_per_hour),
    }
}

/// How long ago, in rough words, for a probe older than a quarter hour.
fn age(at_ms: u64, now_ms: u64) -> String {
    let mins = now_ms.saturating_sub(at_ms) / 60_000;
    match mins {
        0..=14 => String::new(),
        15..=119 => format!(" (as of {mins} min ago)"),
        m => format!(" (as of {} h ago)", m / 60),
    }
}

/// One host's part of the line.
pub fn part(name: &str, h: &WorkHost, p: Option<&HostProbe>, now_ms: u64) -> String {
    let local = match h.reach {
        crate::config::work_hosts::Reach::Local => " (this machine)",
        crate::config::work_hosts::Reach::Ssh => "",
    };
    let Some(p) = p else {
        return format!("{name}{local} not probed yet · {}", money(h));
    };
    let ago = age(p.at_unix_ms, now_ms);
    let why = p.why.as_deref().unwrap_or("no reason given");
    match p.state.as_str() {
        "up" => format!(
            "{name}{local} up{ago} · {} · {} · {}",
            headroom(h, p),
            caps(h, p),
            money(h)
        ),
        "down" => format!("{name} DOWN{ago}: {why}"),
        "quarantined" => format!("{name} QUARANTINED{ago}: {why}"),
        "not_installed" => format!("{name} not installed{ago}: {why}"),
        "no_key" => format!("{name} no key{ago}: {why}"),
        _ => format!("{name} unreadable{ago}: {why}"),
    }
}

/// The plannable RAM and CPUs, free of what is planned now, and the free disk.
fn headroom(h: &WorkHost, p: &HostProbe) -> String {
    let share = h.plan_share();
    let ram = h
        .ram_gb
        .or(p.mem_total_mb.map(|m| m as f64 / 1024.0))
        .unwrap_or(0.0);
    let cpus = h.cpus.or(p.cpus).map_or(0.0, f64::from);
    let plan_ram = ram * share;
    let plan_cpu = cpus * share;
    let avail = p.mem_available_mb.map_or(0.0, |m| m as f64 / 1024.0);
    let free_ram = (avail - ram * (1.0 - share)).clamp(0.0, plan_ram);
    let free_cpu = (plan_cpu - p.load5.unwrap_or(0.0)).clamp(0.0, plan_cpu);
    let disk = p.disk_free_gb.map_or("free disk unknown".to_string(), |d| {
        format!("{d:.0} GB free")
    });
    format!(
        "{free_ram:.1}/{plan_ram:.1} GB and {free_cpu:.1}/{plan_cpu:.1} cpus plannable · {disk}"
    )
}

/// What a job's unit could be capped with there, or the fallback.
fn caps(h: &WorkHost, p: &HostProbe) -> String {
    let memory = p.caps.iter().any(|c| c == "memory");
    if !memory {
        return format!("cannot cap: slots {}", h.slots());
    }
    if p.psi_some_avg10.is_none() {
        return format!("cannot measure: slots {}", h.slots());
    }
    match p.caps.iter().any(|c| c == "cpu") {
        true => "caps memory, cpu".into(),
        false => "caps memory (cpu advisory)".into(),
    }
}

/// Whether a declared figure is more than [`DRIFT`] off a measured one.
fn drifted(declared: f64, measured: f64) -> bool {
    declared > 0.0 && ((declared - measured).abs() / declared) > DRIFT
}

/// What health warns of for one host's probe.
pub fn warn(name: &str, h: &WorkHost, p: &HostProbe) -> Vec<String> {
    let mut out = Vec::new();
    if p.state != "up" {
        return out;
    }
    let mut off = Vec::new();
    if let (Some(d), Some(m)) = (h.cpus, p.cpus) {
        if drifted(f64::from(d), f64::from(m)) {
            off.push(format!("cpus = {d}, the probe reads {m}"));
        }
    }
    if let (Some(d), Some(m)) = (h.ram_gb, p.mem_total_mb) {
        let m = m as f64 / 1024.0;
        if drifted(d, m) {
            off.push(format!("ram_gb = {d}, the probe reads {m:.1}"));
        }
    }
    if let (Some(d), Some(m)) = (h.disk_gb, p.disk_total_gb) {
        if drifted(d, m) {
            off.push(format!("disk_gb = {d}, the probe reads {m:.0}"));
        }
    }
    if !off.is_empty() {
        out.push(format!(
            "hosts: {name}'s resource note is more than a tenth off: {}; correct [work_hosts.{name}]",
            off.join("; ")
        ));
    }
    if !p.credential_files.is_empty() {
        out.push(format!(
            "hosts: {name}'s login holds credential-class files a build there could read (names \
             only): {}",
            p.credential_files.join(", ")
        ));
    }
    if p.reach == "ssh" && p.runner_digest.as_deref() != Some(super::runner_digest().as_str()) {
        out.push(format!(
            "hosts: {name}'s runner is not this build's: run `theseus hosts install {name}` again"
        ));
    }
    if p.caps.iter().any(|c| c == "memory") && !p.caps.iter().any(|c| c == "cpu") {
        out.push(format!(
            "hosts: {name}'s user manager does not delegate the cpu controller: a CPU cap there is \
             advisory until it does"
        ));
    }
    out
}
