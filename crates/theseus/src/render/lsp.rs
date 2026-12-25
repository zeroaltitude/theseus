//! Health's `lsp:` line (L2; issue 143): each configured language server,
//! whether it is reached, and its memory. Apart from `render.rs`, whose
//! length the shape budget caps (`scripts/long-files.txt`).

use theseus_protocol::lsp::LspServerStatus;

use super::fmt_bytes;
use super::time::{fmt_date, fmt_day, fmt_hm};

/// `ms` as a time of day, with its date when that is not today.
fn clock(ms: u64) -> String {
    let today = fmt_day(theseus_protocol::now_unix_ms());
    match fmt_day(ms) == today {
        true => fmt_hm(ms),
        false => fmt_date(ms),
    }
}

/// `lsp: rust-ledger on /p/ledger (ready, up since 08:02, pid 4242, 4.1 GB) · ts-ledger on /p/ledger/web (absent
/// since 11:20: start its service, and a later call asks again; …)`.
pub fn lsp_line(servers: &[LspServerStatus]) -> String {
    if servers.is_empty() {
        return "lsp: no language server is configured ([lsp.servers.<name>] names one)".into();
    }
    let each: Vec<String> = servers
        .iter()
        .map(|s| {
            let mut parts = vec![match s.state.as_str() {
                "absent" => format!(
                    "absent since {}: start its service, and a later call asks again",
                    clock(s.since_ms)
                ),
                "not asked" => "not asked yet".into(),
                // No later call asks it, so nothing of starting its service.
                "not used" => format!(
                    "not used until Theseus restarts: {}",
                    s.why.as_deref().unwrap_or("its socket cannot be hidden")
                ),
                // A hub's workspace (issue 145): the hub's own reason, never "start its service".
                "refused" => format!("refused: {}", s.why.as_deref().unwrap_or("by the hub")),
                "failed" => format!(
                    "failed at {}: {}",
                    clock(s.since_ms),
                    s.why.as_deref().unwrap_or("its server did not start")
                ),
                "loading" => format!("still loading, up since {}", clock(s.since_ms)),
                "resting" => format!(
                    "resting since {}: its next answer is slow",
                    clock(s.since_ms)
                ),
                "dropped" => "its connection ended; the next call connects once more".into(),
                state => format!("{state}, up since {}", clock(s.since_ms)),
            }];
            if let Some(pid) = s.pid {
                parts.push(format!("pid {pid}"));
            }
            if let Some(k) = s.memory_kib {
                parts.push(fmt_bytes(k * 1024));
            }
            if s.requests > 0 {
                parts.push(format!("{} requests", s.requests));
            }
            if s.edit_blocks > 0 {
                parts.push(format!("{} edit results with its errors", s.edit_blocks));
            }
            // Whose installed packages it reads, when they are not the project's own (issue 154).
            if let Some(why) = s.why.as_ref().filter(|_| s.pid.is_some()) {
                parts.push(why.clone());
            }
            if s.state == "absent" || s.state == "dropped" {
                parts.push(s.address.clone());
            }
            format!("{} on {} ({})", s.server, s.root, parts.join(", "))
        })
        .collect();
    format!("lsp: {}", each.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lsp_line_says_of_each_server_whether_it_is_reached() {
        assert!(lsp_line(&[]).starts_with("lsp: no language server is configured"));
        let server = |name: &str, state: &str| LspServerStatus {
            server: name.into(),
            root: format!("/p/{name}"),
            address: format!("/run/{name}.sock"),
            state: state.into(),
            since_ms: 1_796_000_000_000,
            ..Default::default()
        };
        let up = LspServerStatus {
            pid: Some(4242),
            memory_kib: Some(4 << 20),
            requests: 3,
            edit_blocks: 2,
            why: Some("this worktree has no .venv of its own".into()),
            ..server("rust", "ready")
        };
        let line = lsp_line(&[
            up,
            server("py", "loading"),
            server("sh", "resting"),
            server("ts", "absent"),
            server("go", "not asked"),
            server("c", "dropped"),
        ]);
        assert!(
            line.starts_with("lsp: rust on /p/rust (ready, up since "),
            "{line}"
        );
        assert!(line.contains("pid 4242, 4"), "{line}");
        assert!(
            line.contains("3 requests, 2 edit results with its errors, this worktree has no .venv of its own)"),
            "{line}"
        );
        assert!(
            line.contains("sh on /p/sh (resting since ")
                && line.contains(": its next answer is slow)"),
            "{line}"
        );
        assert!(
            line.contains("py on /p/py (still loading, up since "),
            "{line}"
        );
        assert!(
            line.contains(": start its service, and a later call asks again, /run/ts.sock)"),
            "{line}"
        );
        assert!(line.contains("go on /p/go (not asked yet)"), "{line}");
        assert!(
            line.contains("the next call connects once more, /run/c.sock)"),
            "{line}"
        );
    }

    /// A server this daemon never asks: its reason, and no promise that a later call asks.
    #[test]
    fn a_server_that_is_not_used_says_why_and_promises_no_later_try() {
        let line = lsp_line(&[LspServerStatus {
            server: "rust".into(),
            root: "/p/x".into(),
            state: "not used".into(),
            since_ms: 1_796_000_000_000,
            why: Some("its directory could not be made".into()),
            ..Default::default()
        }]);
        assert_eq!(
            line,
            "lsp: rust on /p/x (not used until Theseus restarts: its directory could not be made)"
        );
    }

    /// A hub's workspace that the hub refused, or whose server did not start (issue 145): its own reason, and nothing
    /// of starting a service or restarting Theseus.
    #[test]
    fn a_hubs_refused_and_failed_workspaces_say_why() {
        let hubbed = |state: &str, why: &str| LspServerStatus {
            server: "hub:rust:/p/x".into(),
            root: "/p/x".into(),
            address: "/run/hub.sock".into(),
            state: state.into(),
            since_ms: 1_796_000_000_000,
            why: Some(why.into()),
            ..Default::default()
        };
        let line = lsp_line(&[
            hubbed(
                "refused",
                "not a folder this hub serves (it serves what is under /p)",
            ),
            hubbed(
                "failed",
                "the server for rust on /p/x did not start: it exited with status 3",
            ),
        ]);
        assert!(
            line.contains("(refused: not a folder this hub serves (it serves what is under /p))"),
            "{line}"
        );
        assert!(
            line.contains("(failed at ")
                && line.contains(": the server for rust on /p/x did not start: it exited"),
            "{line}"
        );
        for not in ["start its service", "restart Theseus", "not asked yet"] {
            assert!(!line.contains(not), "{not}: {line}");
        }
    }
}
