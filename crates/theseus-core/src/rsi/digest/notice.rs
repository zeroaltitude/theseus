//! The morning notice (theseus-pw1q.21.8; RSI loop 1 §6.2): one DM post at the
//! owner's morning, after the night's work has *landed*, in the digest's
//! channel and through its path (the outbox's `self_digest` post: no new
//! Discord code). Sections Fixed, Made, Retired and Waits for you, a header
//! with the night's window, the spend of the day line and the halts, and a
//! footer with what the backlog filed, updated and dropped.
//!
//! **The rules**, each held by a test: every line carries its numbers and its
//! undo; nothing says "in progress" (only what landed is listed: a join, a
//! deploy, a retire); the totals are the ledger's (counted from rows, never
//! kept); no names (the post goes through the scrubber); a bench-born tool is labelled so; with nothing to
//! say there is no post. It is posted only with `[self] mode = "act"`, never
//! while the switch is halted, and once a local day from `[initiative]
//! morning_hour` on.

use std::collections::BTreeSet;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use theseus_protocol::rsi::{SelfBacklogParams, SelfMode};
use theseus_store::{kinds, NewRecord};

use crate::ledger::LedgerRow;
use crate::rpc::Core;
use crate::rsi::mint::rows;
use crate::rsi::{gate, Gate};

/// The META record of the notice's last post.
pub const NOTICE_KEY: &str = "self.notice.posted";
const DAY_MS: u64 = 86_400_000;
/// The kinds the notice reads.
const KINDS: &[&str] = &[
    "self.joined",
    "self.review.verdict",
    "self.installed",
    "self.mint.deployed",
    "self.mint.retired",
    "self.halted",
    "self.backlog.filed",
    "self.backlog.dropped",
    // A directory the loop did not open that it set aside (issue 89): the cleared rows with that reason.
    "self.pipeline.cleared",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Posted {
    day: String,
    until_ms: u64,
}

/// What the notice needs besides the rows.
#[derive(Debug, Clone, Default)]
pub struct Night {
    /// When the window ended: the date of a night that landed nothing to time.
    pub until_ms: u64,
    /// What the day line has spent and its size.
    pub spent_usd: f64,
    pub day_usd: f64,
    /// Lines for the owner, already worded, each with the command to see it.
    pub waits: Vec<String>,
    /// Directories the loop did not open that are still standing and why (issue 89), each with the command that
    /// moves it aside: what the loop is leaving alone, told so nothing is a surprise.
    pub left: Vec<String>,
    /// Items of the Rust mints: their joins are told as made, not fixed.
    pub mint_items: BTreeSet<String>,
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}

fn clock(ms: u64) -> String {
    let l = crate::wake::local(ms);
    format!("{:02}:{:02}", l.hour, l.minute)
}

fn short(sha: &str) -> &str {
    &sha[..sha.len().min(4)]
}

/// The text of a sentence with its closing full stop, once.
fn sentence(t: &str) -> String {
    let t = t.trim().trim_end_matches('.');
    format!("{t}.")
}

/// One join, told as a fix: what it did, what proved it, how to undo it.
fn fixed(r: &LedgerRow, rows: &[LedgerRow]) -> String {
    let d = &r.data;
    let (branch, head, merge) = (s(d, "branch"), s(d, "head"), s(d, "merge"));
    let of = |kind: &str| {
        rows.iter().rev().find(|x| {
            x.kind == kind && s(&x.data, "branch") == branch && s(&x.data, "head") == head
        })
    };
    let mut proofs: Vec<String> = Vec::new();
    if s(d, "gate") == "green" {
        proofs.push("Gate green in L1".into());
    }
    if let Some(v) = of("self.review.verdict") {
        let who = s(&v.data, "reviewer").split(' ').next().unwrap_or_default();
        let mark = if s(&v.data, "verdict") == "accept" {
            "✔"
        } else {
            "✘"
        };
        let mut line = match s(&v.data, "verdict") {
            crate::rsi::join::unreviewed::WORD => {
                format!("no review ({})", s(&v.data["choice"], "why"))
            }
            _ => format!("review ({who}) {mark}"),
        };
        let read = !line.starts_with("no review (");
        match s(&v.data, "planted_revert") {
            "failed" => line.push_str(", planted revert failed the new tests"),
            "build-broke" => {
                line.push_str(", planted revert broke the build (the new tests no longer compile)");
                match s(&v.data, "proof_check") {
                    "running" => line.push_str(", reviewer checked it by running"),
                    "reading" => line.push_str(", reviewer could only read"),
                    _ => {}
                }
            }
            "test-only" if !read => line.push_str(", only tests changed"),
            "test-only" => {
                line.push_str(", only tests changed, so the reviewer checked it by reading")
            }
            "" => {}
            other => line.push_str(&format!(", planted revert {other}")),
        }
        proofs.push(line);
    }
    let mut landed = format!("joined {}", short(merge));
    if let Some(i) = rows
        .iter()
        .find(|x| x.kind == "self.installed" && s(&x.data, "merge") == merge)
    {
        landed.push_str(&format!(", installed {}", clock(i.at_unix_ms)));
    }
    proofs.push(landed);
    let what = d["why"]
        .as_str()
        .filter(|w| !w.is_empty())
        .unwrap_or(branch);
    format!(
        "• {branch}: {}\n  {}\n  undo: {}",
        sentence(what),
        proofs.join(" · "),
        s(d, "undo")
    )
}

/// One deploy, told as made: what it is, where it came from, what checked it.
fn made(r: &LedgerRow) -> String {
    let d = &r.data;
    let n = &d["numbers"];
    let label = if d["bench_born"] == true {
        "bench-born "
    } else {
        ""
    };
    let mut from = format!(
        "From {} by-hand runs ({} sessions, {} days).",
        n["runs"], n["sessions"], n["days"]
    );
    let mut checks: Vec<String> = Vec::new();
    if n["check_total"].is_u64() {
        checks.push(format!(
            "{}/{} same result",
            n["check_same"], n["check_total"]
        ));
    }
    if let Some(t) = n["tokens_pct"].as_f64() {
        checks.push(format!("{t:+}% tokens"));
    }
    if let Some(t) = n["time_pct"].as_f64() {
        checks.push(format!("{t:+}% time"));
    }
    if let Some(x) = n["decisions_removed"].as_f64() {
        checks.push(format!("{x} decisions removed"));
    }
    if n["tests"].is_u64() {
        checks.push(format!(
            "{} of {} declared tests passed",
            n["tests_passed"], n["tests"]
        ));
    }
    if !checks.is_empty() {
        from.push_str(&format!(" Check half: {}", checks.join(" · ")));
    }
    format!(
        "• {label}{}\n  {from}\n  undo: {}",
        s(d, "what"),
        s(d, "undo")
    )
}

fn retired(r: &LedgerRow) -> String {
    let d = &r.data;
    let label = if d["bench_born"] == true {
        "bench-born "
    } else {
        ""
    };
    format!(
        "• {label}{}: {}\n  undo: {}",
        s(d, "tool"),
        sentence(s(d, "why")),
        s(d, "undo")
    )
}

/// One directory the loop set aside, told as done: what it was, its numbers, where it went, how to put it back.
fn set_aside(r: &LedgerRow) -> String {
    let d = &r.data;
    let n = |k: &str| d[k].as_u64().unwrap_or(0);
    format!(
        "• trees/{}: not the loop's (no mark, not a worktree of its repo, no item's tree), so it held no build \
         slot; moved aside, never deleted.\n  {} old · {} files · {} · now at {}\n  undo: {}",
        s(d, "tree"),
        crate::rsi::stray::age_words(n("age_ms")),
        n("files"),
        crate::rsi::stray::size_words(n("bytes")),
        s(d, "to"),
        s(d, "undo")
    )
}

/// How often the loop was stopped in the night; nothing for never.
fn stopped_words(halts: usize) -> String {
    match halts {
        0 => String::new(),
        n => format!(
            ", and was stopped {}",
            crate::narrative::count(n as u64, "time", "times")
        ),
    }
}

/// A tool of Theseus's own that joined as Rust.
fn made_in_rust(d: &Value) -> String {
    let why = d["why"].as_str().filter(|w| !w.is_empty());
    format!(
        "• rust {}: {}\n  joined {}\n  undo: {}",
        s(d, "branch"),
        sentence(why.unwrap_or(s(d, "branch"))),
        short(s(d, "merge")),
        s(d, "undo")
    )
}

/// The notice, from the night's rows (oldest first) and what is waiting; none
/// when there is nothing to say.
pub fn notice_text(rows: &[LedgerRow], n: &Night) -> Option<String> {
    let of = |kind: &'static str| rows.iter().filter(move |r| r.kind == kind);
    let joins: Vec<&LedgerRow> = of("self.joined").collect();
    let (rust, fixes): (Vec<&LedgerRow>, Vec<&LedgerRow>) = joins
        .into_iter()
        .partition(|r| n.mint_items.contains(s(&r.data, "item")));
    let fixed_lines: Vec<String> = fixes.iter().map(|r| fixed(r, rows)).collect();
    let mut made_lines: Vec<String> = of("self.mint.deployed").map(made).collect();
    made_lines.extend(rust.iter().map(|r| made_in_rust(&r.data)));
    let retired_lines: Vec<String> = of("self.mint.retired").map(retired).collect();
    let aside_lines: Vec<String> = of("self.pipeline.cleared")
        .filter(|r| s(&r.data, "reason") == crate::rsi::pipeline::REASON_SET_ASIDE)
        .map(set_aside)
        .collect();
    if fixed_lines.is_empty()
        && made_lines.is_empty()
        && retired_lines.is_empty()
        && aside_lines.is_empty()
        && n.left.is_empty()
        && n.waits.is_empty()
    {
        return None;
    }
    let landed = fixes
        .iter()
        .chain(&rust)
        .copied()
        .chain(of("self.mint.deployed"))
        .chain(of("self.mint.retired"));
    let (first, last) = landed.fold((u64::MAX, 0), |(a, b), r| {
        (a.min(r.at_unix_ms), b.max(r.at_unix_ms))
    });
    let (first, last) = if last == 0 { (0, 0) } else { (first, last) };
    let l = crate::wake::local(if last == 0 { n.until_ms } else { last });
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let halts = of("self.halted").count();
    let window = match last {
        0 => String::new(),
        _ => format!(", {} to {}", clock(first), clock(last)),
    };
    let trigger = format!(
        "The night of {} {}{window}. It spent ${:.2} of the ${:.0} a day it may{}.",
        months[(l.month.clamp(1, 12) - 1) as usize],
        l.day,
        n.spent_usd,
        n.day_usd,
        stopped_words(halts)
    );
    let sections = [
        ("Fixed", fixed_lines),
        ("Made", made_lines),
        ("Retired", retired_lines),
        ("Set aside", aside_lines),
        ("Left alone", n.left.clone()),
        ("Waits for you", n.waits.clone()),
    ];
    let counts: Vec<String> = sections
        .iter()
        .filter(|(_, l)| !l.is_empty())
        .map(|(t, l)| format!("{} {}", l.len(), t.to_lowercase()))
        .collect();
    let kind = if n.waits.is_empty() {
        crate::owner_note::Kind::Fyi
    } else {
        crate::owner_note::Kind::Action
    };
    let title = format!(
        "What Theseus did to itself last night: {}",
        counts.join(", ")
    );
    let mut out = crate::owner_note::head(kind, &title, &trigger) + "\n";
    for (title, lines) in sections {
        if !lines.is_empty() {
            out.push_str(&format!("\n{title}\n{}\n", lines.join("\n")));
        }
    }
    let filed = of("self.backlog.filed");
    let (new, updated) = filed.fold((0, 0), |(a, b), r| {
        match r.data["numbers"]["count"].as_u64() {
            Some(c) if c > 1 => (a, b + 1),
            _ => (a + 1, b),
        }
    });
    out.push_str(&format!(
        "\nFiled {new} · updated {updated} · dropped {} — \"halt self\" stops everything",
        of("self.backlog.dropped").count()
    ));
    Some(out)
}

impl Core {
    /// What waits for the owner, worded: a hold on the loop's slots that has
    /// lasted for hours (`pipeline::held_long`), then each backlog item held for
    /// the owner (a keel class) that was filed in the window, with the command
    /// that shows it (an older one was told when it was filed: the notice is
    /// quiet).
    fn notice_waits(&self, since_ms: u64, strays: Vec<String>) -> Vec<String> {
        // The loop held on its slots for hours (issue 41): told each morning while it lasts.
        let held = self.self_held().map(|l| format!("• {l}"));
        let Ok(b) = self.self_backlog(&SelfBacklogParams::default()) else {
            return held.into_iter().chain(strays).collect();
        };
        let mut waits: Vec<String> = held.into_iter().collect();
        // A directory the loop did not open that it could not move, or that a process uses (issue 89).
        waits.extend(strays);
        waits.extend(
            b.items
                .iter()
                .filter(|i| i.state == "waiting_human" && i.filed_ms >= since_ms)
                .map(|i| {
                    let why = i
                        .keel
                        .as_deref()
                        .map_or(String::new(), |k| format!(" ({k})"));
                    format!("• {}{why}: theseus self backlog show {}", i.title, i.rank)
                }),
        );
        waits
    }

    /// The items of the Rust mints: the backlog's tasks that carry a `mint:`
    /// tag in their evidence.
    fn notice_mint_items(&self) -> BTreeSet<String> {
        self.self_backlog(&SelfBacklogParams::default())
            .map(|b| {
                b.items
                    .iter()
                    .filter(|i| i.evidence.iter().any(|e| e.starts_with("mint:")))
                    .map(|i| i.id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The notice for `(since_ms, until_ms]`, from the ledger's rows. None when
    /// there is nothing to say.
    pub fn self_notice(&self, since_ms: u64, until_ms: u64) -> Result<Option<String>> {
        let rows = rows::between(&self.store, KINDS, since_ms, until_ms)?;
        let spent = self.runner.self_budget.view();
        let (left, stray_waits) = theseus_store::blocking(|| self.strays_told(until_ms));
        let night = Night {
            until_ms,
            spent_usd: spent.as_ref().map_or(0.0, |b| b.day_spent_usd),
            day_usd: spent.as_ref().map_or(0.0, |b| b.day_line_usd),
            waits: self.notice_waits(since_ms, stray_waits),
            left,
            mint_items: self.notice_mint_items(),
        };
        Ok(notice_text(&rows, &night).map(|t| self.tools.scrubber.scrub(&t).0))
    }

    /// The driver's tick: post the night's notice to the owner's DM once a
    /// local day, from `[initiative] morning_hour`, while `[self] mode = "act"`
    /// and the switch is not halted, and a DM with the owner is bound. A day
    /// with nothing to say writes only its mark. Nothing at all with the mode
    /// off or halted: no read, no write. Whether it posted.
    pub fn post_self_notice_if_due(&self) -> bool {
        if self.cfg.self_improve.mode != SelfMode::Act {
            return false;
        }
        let now = theseus_protocol::now_unix_ms();
        let l = crate::wake::local(now);
        if l.hour < self.cfg.initiative.morning_hour {
            return false;
        }
        let day = format!("{:04}-{:02}-{:02}", l.year, l.month, l.day);
        let mut seen = self
            .rsi
            .notice_day
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if seen.as_deref() == Some(day.as_str()) {
            return false;
        }
        if gate(&self.self_ctx()) != Gate::Allowed || !self.runner.place_rule.owner_dm_bound() {
            return false;
        }
        let last = match self.store.get_meta::<Posted>(NOTICE_KEY) {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "self notice: its mark could not be read");
                return false;
            }
        };
        if last.as_ref().is_some_and(|p| p.day == day) {
            *seen = Some(day);
            return false;
        }
        // The window runs from the last notice, else a day back.
        let since = last.map_or(now.saturating_sub(DAY_MS), |p| p.until_ms);
        let written = (|| -> Result<bool> {
            let text = self.self_notice(since, now)?;
            let mark = NewRecord::json(
                kinds::META,
                Some(NOTICE_KEY),
                &Posted {
                    day: day.clone(),
                    until_ms: now,
                },
            )?;
            let Some(text) = text else {
                self.store.append(&[mark])?;
                return Ok(false);
            };
            let body = json!({"kind": "self_digest", "text": super::capped(&text)});
            let (a, mut frame) = self.outbox.stage_to_operator(None, body)?;
            frame.push(mark);
            self.store.append(&frame)?;
            self.outbox.posted(&a);
            Ok(true)
        })();
        // A day is settled once, posted or failed: the log has it all meanwhile.
        *seen = Some(day);
        match written {
            Ok(posted) => posted,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "self notice: the post was not written");
                false
            }
        }
    }
}
