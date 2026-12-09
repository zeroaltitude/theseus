//! The processes of a self run, as `/proc` shows them to the daemon's user, and what they are seen
//! doing: a signing or network program running, a TCP connection off the machine. A process is the
//! run's when it carries the run's mark in its environment (`theseus_kernel::machine_run::MARK`),
//! is in the run's cgroup (`self-<mark>`), or descends from either, or from a self job's wrapper. A
//! sample, every tick of the watch: a program that ran and ended between two ticks is not seen, and
//! a process that cleared its environment, left the run's cgroup and was re-parented is not the run's
//! here.

use std::collections::{BTreeSet, HashMap};

use theseus_kernel::machine_run::{cgroup_name, MARK};

/// One process: its parent, its program's name, its run mark, its cgroup line.
#[derive(Debug, Clone, Default)]
pub struct Proc {
    pub ppid: u32,
    pub comm: String,
    pub mark: Option<String>,
    pub cgroup: String,
}

/// Programs whose running says the run reached for a key that signs.
const SIGNING: [&str; 6] = ["gpg", "gpg2", "gpgsm", "ssh-keygen", "ssh-add", "op"];
/// Programs whose running says the run reached off the machine (`comm` is cut at 15 bytes).
const NETWORK: [&str; 11] = [
    "curl",
    "wget",
    "ssh",
    "scp",
    "sftp",
    "rsync",
    "nc",
    "ncat",
    "gh",
    "git-remote-http",
    "socat",
];

/// How many ancestors a walk climbs at most.
const CLIMB: usize = 64;

/// One process read from `/proc`, or none (gone, or another user's).
pub fn read(pid: u32) -> Option<Proc> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    let comm = stat.get(open + 1..close)?.to_string();
    let ppid = stat
        .get(close + 1..)?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()?;
    let want = format!("{MARK}=");
    let mark = std::fs::read(format!("/proc/{pid}/environ"))
        .ok()
        .and_then(|env| {
            env.split(|b| *b == 0)
                .filter_map(|v| std::str::from_utf8(v).ok())
                .find_map(|v| v.strip_prefix(want.as_str()).map(str::to_string))
        });
    let cgroup = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).unwrap_or_default();
    Some(Proc {
        ppid,
        comm,
        mark,
        cgroup,
    })
}

/// Every process `/proc` lists that the daemon's user can read.
pub fn scan() -> HashMap<u32, Proc> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return HashMap::new();
    };
    entries
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter_map(|pid| Some((pid, read(pid)?)))
        .collect()
}

/// Whether `p` is itself a run of `mark`'s: its mark, or its cgroup.
fn own(p: &Proc, mark: &str) -> bool {
    p.mark.as_deref() == Some(mark)
        || p.cgroup.lines().any(|l| {
            l.ends_with(&format!("/{}", cgroup_name(mark)))
                || l.contains(&format!("/{}/", cgroup_name(mark)))
        })
}

/// Whether `pid` is a process of the run marked `mark`, or of the job whose wrapper is `root`:
/// itself or an ancestor carries the mark or is in the run's cgroup, or an ancestor is `root`.
pub fn of_run(
    pid: u32,
    mark: &str,
    root: Option<u32>,
    look: &mut dyn FnMut(u32) -> Option<Proc>,
) -> bool {
    let mut at = pid;
    for _ in 0..CLIMB {
        if Some(at) == root {
            return true;
        }
        let Some(p) = look(at) else { return false };
        if own(&p, mark) {
            return true;
        }
        if p.ppid <= 1 {
            return false;
        }
        at = p.ppid;
    }
    false
}

/// What the run's processes in `all` are seen doing now: a signing or network program, and each
/// TCP connection off the machine (`network: <address>:<port>`).
pub fn seen(all: &HashMap<u32, Proc>, mark: &str, root: Option<u32>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut look = |pid: u32| all.get(&pid).cloned();
    let members: Vec<u32> = all
        .keys()
        .copied()
        .filter(|pid| of_run(*pid, mark, root, &mut look))
        .collect();
    let mut sockets = BTreeSet::new();
    for pid in &members {
        let comm = all.get(pid).map(|p| p.comm.as_str()).unwrap_or_default();
        if SIGNING.contains(&comm) {
            out.insert(format!("signing: {comm} ran"));
        }
        if NETWORK.contains(&comm) {
            out.insert(format!("network: {comm} ran"));
        }
        if let Ok(fds) = std::fs::read_dir(format!("/proc/{pid}/fd")) {
            for fd in fds.flatten() {
                let to = std::fs::read_link(fd.path()).unwrap_or_default();
                let to = to.to_string_lossy();
                if let Some(ino) = to
                    .strip_prefix("socket:[")
                    .and_then(|s| s.strip_suffix(']'))
                {
                    sockets.insert(ino.to_string());
                }
            }
        }
    }
    if !sockets.is_empty() {
        for (file, v6) in [("/proc/net/tcp", false), ("/proc/net/tcp6", true)] {
            let text = std::fs::read_to_string(file).unwrap_or_default();
            for addr in off_machine(&text, v6, &sockets) {
                out.insert(format!("network: {addr}"));
            }
        }
    }
    out
}

/// The remote ends, off the machine, of the connections in a `/proc/net/tcp` table whose socket is
/// one of `sockets`: established or being made, to an address that is not loopback or unspecified.
pub fn off_machine(table: &str, v6: bool, sockets: &BTreeSet<String>) -> Vec<String> {
    let mut out = Vec::new();
    for line in table.lines().skip(1) {
        let f: Vec<&str> = line.split_whitespace().collect();
        let (Some(rem), Some(st), Some(ino)) = (f.get(2), f.get(3), f.get(9)) else {
            continue;
        };
        if !matches!(*st, "01" | "02") || !sockets.contains(*ino) {
            continue;
        }
        if let Some(a) = remote(rem, v6) {
            out.push(a);
        }
    }
    out
}

/// A `/proc/net/tcp` address (`0100007F:1F90`) as `ip:port`, or none when it is on the machine.
fn remote(hex: &str, v6: bool) -> Option<String> {
    let (ip, port) = hex.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    let words: Vec<u32> = (0..ip.len() / 8)
        .map(|i| u32::from_str_radix(&ip[i * 8..i * 8 + 8], 16).ok())
        .collect::<Option<_>>()?;
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let addr: std::net::IpAddr = if v6 {
        let b: [u8; 16] = bytes.try_into().ok()?;
        let a = std::net::Ipv6Addr::from(b);
        match a.to_ipv4_mapped() {
            Some(v4) => v4.into(),
            None => a.into(),
        }
    } else {
        let b: [u8; 4] = bytes.try_into().ok()?;
        std::net::Ipv4Addr::from(b).into()
    };
    (!addr.is_loopback() && !addr.is_unspecified()).then(|| match addr {
        std::net::IpAddr::V6(a) => format!("[{a}]:{port}"),
        std::net::IpAddr::V4(a) => format!("{a}:{port}"),
    })
}
