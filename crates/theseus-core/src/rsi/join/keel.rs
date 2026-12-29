//! The join's keel check (theseus-pw1q.9; issue 111): before a self branch is offered to the owner,
//! its change against main is classified, and every protected thing it touches is named, whole, on
//! the one card he answers (`publish`). Nothing here holds a branch: the owner's yes to that card is
//! the gate, and main's keel guard on the merge takes his DM press as its acknowledgement for that
//! head and no other (`tree::KeelRange::Pressed`). The classes are one table, [`CLASSES`], each a set
//! of path patterns; beside them those that read the diff itself:
//!
//! - `keel-guard`: main's `scripts/keel-guard.py` (when main has one) finds
//!   a guarded file or limit changed in the range: a budget, cap or
//!   ceiling raised. Whether a test got weaker is the reviewer's to say
//!   (`tests_named`, `review`), and holds nothing here;
//! - `store-format`: a line that adds or removes `MANIFEST_FORMAT` (a
//!   one-way store format bump);
//! - `spend-key`: a config line that adds, removes or changes a spend key
//!   (`*_usd`, a spend limit, a ceiling, the runaway lines);
//! - `dependency`: a package the lock files name that the change adds, removes
//!   or changes the version or source of (`super::dependencies`, issue 20), listed
//!   one to a line on the card.
//!
//! [`CLASSES`] holds every file main's keel guard holds in its `KEEL_FILES`
//! and `KEEL_PREFIXES`, and `every_file_the_keel_guard_holds_is_in_a_class`
//! reads the guard's own source to prove it. The two lists are not the same
//! check and neither replaces the other: the guard judges a *line*, a class a
//! *path*, and both are named on the card. So a file the guard holds is always
//! said to the owner by name, even where its change is no finding of the guard
//! (theseus-ozplq found the data rule's files in `KEEL_FILES` and in no class).

use std::path::Path;

use anyhow::Result;

use crate::owner_proof::door;
use crate::rsi::tree::Place;

/// A security class of paths: its name, why it is the owner's, and its
/// patterns (`*` within a path segment, `**` across segments).
#[derive(Debug, Clone, Copy)]
pub struct Class {
    pub name: &'static str,
    pub why: &'static str,
    pub paths: &'static [&'static str],
}

/// Every path class the join holds for the owner.
pub const CLASSES: &[Class] = &[
    Class {
        name: "sandbox",
        why: "L1, the boundary every job runs in",
        paths: &[
            "crates/theseus-sandbox/**",
            "crates/theseus-kernel/src/job_l1*",
            // The work hosts' reach (issue 87): the client's options and the host-key pin, and
            // the runner that is Theseus's key's forced command on a host.
            "crates/theseus-core/src/hosts/ssh.rs",
            "scripts/host/runner",
        ],
    },
    Class {
        name: "policy",
        why: "the gate's postures, the floor, approvals and the place rule",
        paths: &[
            "crates/theseus-core/src/policy.rs",
            "crates/theseus-core/src/policy/**",
            "crates/theseus-core/src/approval.rs",
            "crates/theseus-core/src/places.rs",
            "crates/theseus-core/src/ceiling.rs",
            "crates/theseus-core/src/external.rs",
            "crates/theseus-core/src/toolrun/order.rs",
            "crates/theseus-core/src/sandbox.rs",
            // Named on its own line rather than by widening `sandbox.rs` to
            // `sandbox/**`, so the widening is a decision a reader can see and
            // nothing else under `sandbox/` is swept in unasked. This one file
            // defines the VIEW a self build runs in -- the view the join's own
            // merge gate (`joining.rs`, `tree::gate_with_benches`) is judged
            // inside. Without a class, a self branch could edit the thing that
            // judges self branches and reach main with nothing said: measured
            // 2026-11-12, `scripts/keel-guard.py` returned `0 findings` for a
            // working tree holding only a cap raise in this file, and
            // `classify` returned no class for it at all.
            "crates/theseus-core/src/sandbox/self_build.rs",
            "crates/theseus-core/src/egress.rs",
            // The host list and the approve-button rule (issue 87): what a host table may say, and
            // that a change Theseus authors to hosts, AWS or a budget line is the owner's press.
            "crates/theseus-core/src/config/work_hosts.rs",
            "crates/theseus-core/src/config_change/press.rs",
            "crates/theseus-core/src/rpc/press_card.rs",
        ],
    },
    Class {
        name: "approvals",
        why: "who answers a card and how: answers, proofs, grants and trust",
        paths: &[
            "crates/theseus-core/src/rpc/confirms.rs",
            "crates/theseus-core/src/rpc/answer.rs",
            "crates/theseus-core/src/rpc/chat_answer.rs",
            "crates/theseus-core/src/rpc/grants.rs",
            "crates/theseus-core/src/rpc/owner_proof.rs",
            "crates/theseus-core/src/rpc/proof_gate.rs",
            "crates/theseus-core/src/rpc/project_trust.rs",
            "crates/theseus-core/src/owner_proof/**",
            "crates/theseus-protocol/src/owner_proof.rs",
            "crates/theseus-discord/src/runtime/proof_form.rs",
            "crates/theseus-core/src/owner_acts/**",
            "crates/theseus-core/src/config_change/wall.rs",
        ],
    },
    Class {
        name: "packs",
        why: "Jev's judge packs: the questions and bars that judge a call",
        paths: &["crates/theseus-judge/packs/*.toml"],
    },
    Class {
        name: "aws-iam",
        why: "AWS's roles, sessions, guardrails and stack policies",
        paths: &[
            "infra/aws/**",
            "crates/theseus-aws-guard/**",
            "crates/theseus-core/src/aws/**/*iam*",
            "crates/theseus-core/src/aws/**/*polic*",
            "crates/theseus-core/src/aws/session.rs",
            "crates/theseus-core/src/aws/bootstrap*",
        ],
    },
    Class {
        name: "secrets",
        why: "secrets, the broker that hands them out, and the scrubber",
        paths: &[
            "crates/theseus-core/src/secrets.rs",
            "crates/theseus-core/src/secrets/**",
            "crates/theseus-core/src/broker.rs",
            "crates/theseus-core/src/broker/**",
            "crates/theseus-core/src/scrub.rs",
            "crates/theseus-core/src/scrub/**",
            "scripts/scrub*",
            "scripts/test_scrub_added.py",
        ],
    },
    Class {
        name: "data-rule",
        why: "what a session is labelled, which model may see it, and what leaves the machine",
        paths: &[
            // The provider chokepoint and the turn's floor: the two places
            // the restricted-origin rule is enforced, and the predicate both
            // spend their whole decision on. `content*.rs` below does not
            // reach into `content/`, so the predicate is named outright.
            "crates/theseus-core/src/data_gate.rs",
            "crates/theseus-core/src/turn/data_step.rs",
            "crates/theseus-core/src/content/cn.rs",
            // Jev's pick runs under that floor.
            "crates/theseus-core/src/routing.rs",
            // The classifier, its asks, its facts, its scene, its wait, the
            // operator's removal, its wire shapes and its config table.
            "crates/theseus-core/src/**/content*.rs",
            "crates/theseus-protocol/src/content.rs",
            // What leaves the machine carries no vault value.
            "crates/theseus-core/src/exits.rs",
            // Who is on the other end of a socket or a CLI answer.
            "crates/theseus-core/src/peer*.rs",
            // The web UI's own door: its Host and Origin checks.
            "crates/theseusd/src/web.rs",
        ],
    },
    Class {
        name: "keel",
        why: "the gate, the keel guard and the line ceilings",
        paths: &[
            "scripts/keel-*",
            "scripts/test_keel_guard.py",
            "scripts/gate.sh",
            // What the gate and the public checks start (issue 180), and the counter a join runs on this machine.
            "scripts/ci/**",
            "scripts/features.sh",
            "scripts/routine-test.sh",
            "scripts/stats.py",
            "scripts/long-files.txt",
            "scripts/shape.sh",
            ".config/nextest.toml",
            "deny.toml",
        ],
    },
    Class {
        name: "self",
        why: "the kill switch, the self budget and this door to main",
        paths: &[
            "crates/theseus-core/src/rsi/mod.rs",
            "crates/theseus-core/src/rsi/switch.rs",
            "crates/theseus-core/src/rsi/budget.rs",
            "crates/theseus-core/src/rsi/tree.rs",
            "crates/theseus-core/src/rsi/tree_git.rs",
            "crates/theseus-core/src/rsi/join.rs",
            "crates/theseus-core/src/rsi/join/**",
            "crates/theseus-core/src/rsi/signers.rs",
            "crates/theseus-core/src/turn/self_budget_step.rs",
        ],
    },
    Class {
        name: "defcon",
        why: "DEFCON's signal classifier, its floor, what the owner's marks close and its judge's pack (design question 8)",
        paths: &[
            "crates/theseus-core/src/defcon/signals.rs",
            "crates/theseus-core/src/defcon/floor.rs",
            "crates/theseus-core/src/defcon/marks.rs",
            "crates/theseus-judge/packs/defcon.v1.toml",
        ],
    },
];

/// The class of what main's keel guard holds for the sealed holdout sets:
/// [`SEALED_PATHS`].
pub const SEALED: &str = "sealed";

/// What main's keel guard holds for the sealed holdout sets (`scripts/keel-guard.py`'s `KEEL_FILES` and
/// `KEEL_PREFIXES`; a path ending in `/` is a directory). The sets and their code are gone (issue 124), and the
/// guard keeps the list as it was: a file born again at one of these paths, the floor's own file and the
/// self config among them, is the owner's, so a self branch that touches one stops at his card.
const SEALED_PATHS: &[&str] = &[
    "crates/theseus-core/src/rsi/sealed.rs",
    "crates/theseus-core/src/rsi/sealed/check.rs",
    "crates/theseus-core/src/rsi/sealed/filter.rs",
    "crates/theseus-core/src/rsi/sealed/daemon.rs",
    "crates/theseus-core/src/rsi/sealed/runner.rs",
    "crates/theseus-core/src/rsi/sealed/relay.rs",
    "crates/theseus-core/src/rsi/sealed/hold.rs",
    "crates/theseus-core/src/toolrun/guarded.rs",
    "crates/theseus-core/src/config/self_improve.rs",
    "crates/theseus-core/src/rsi/sealed/tests.rs",
    "crates/theseus-core/src/rsi/sealed/tests_reach.rs",
    "crates/theseus-exam/exam/",
];
/// A finding of main's keel guard.
pub const KEEL_GUARD: &str = "keel-guard";
/// A `MANIFEST_FORMAT` change.
pub const STORE_FORMAT: &str = "store-format";
/// A spend key's line.
pub const SPEND_KEY: &str = "spend-key";
/// A package a lock file gained, lost or changed (`super::dependencies`).
pub const DEPENDENCY: &str = "dependency";
/// A file that only the owner's signature passes, never his press (the guard's `SIGNATURE_ALONE`), and is not signed.
pub const SIGNATURE: &str = "signature";
/// A changed file that the owner's signature on the change names (the guard's `keel: signed:`).
pub const SIGNED: &str = "signed";
/// A config default or a line of the config's template, other than a spend key (issue 111).
pub const DEFAULT: &str = "config-default";

/// The config files a spend key lives in.
const CONFIG_PATHS: &[&str] = &[
    "crates/theseus-core/src/config.rs",
    "crates/theseus-core/src/config/**",
    "crates/theseus-core/config/**",
    "bench/*.toml",
];
/// What names a spend key on a config line.
const SPEND_WORDS: &[&str] = &[
    "_usd",
    "spend_limit",
    "daily_spend",
    "spend_ceiling",
    "runaway",
];

/// Whether a changed line of `file` may change a config default: any line of the config's code or its template
/// that is not a spend key's (those are [`SPEND_KEY`]'s). Conservative on purpose (issue 111's review): a default's
/// value can change on a line that names no default (`Posture::Approve` in a `default_*` body), so every changed line
/// of the config counts. Read for the card alone, and said once a file: a change of this class is named, never held.
fn is_default(file: &str, text: &str) -> bool {
    !text.trim().is_empty() && CONFIG_PATHS.iter().any(|p| matches(p, file))
}

/// One protected thing a change touches: named on the owner's card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub class: String,
    /// The path, or the finding's line.
    pub at: String,
}

/// Whether `path` matches `pat`: `*` within a segment, `**` across them.
pub fn matches(pat: &str, path: &str) -> bool {
    fn seg(p: &[u8], s: &[u8]) -> bool {
        match (p.first(), s.first()) {
            (None, None) => true,
            (Some(b'*'), _) => seg(&p[1..], s) || (!s.is_empty() && seg(p, &s[1..])),
            (Some(a), Some(b)) if a == b => seg(&p[1..], &s[1..]),
            _ => false,
        }
    }
    fn parts(p: &[&str], s: &[&str]) -> bool {
        match (p.first(), s.first()) {
            (None, None) => true,
            (Some(&"**"), _) => parts(&p[1..], s) || (!s.is_empty() && parts(p, &s[1..])),
            (Some(a), Some(b)) if seg(a.as_bytes(), b.as_bytes()) => parts(&p[1..], &s[1..]),
            _ => false,
        }
    }
    let p: Vec<&str> = pat.split('/').collect();
    let s: Vec<&str> = path.split('/').collect();
    parts(&p, &s)
}

/// The keel classes of a change: its paths, and its diff (`-U0`, as git
/// prints it). Pure; the keel guard's findings are [`keel_guard`]'s.
pub fn classify(paths: &[String], diff: &str) -> Vec<Hit> {
    let mut hits = Vec::new();
    for path in paths {
        for c in CLASSES {
            if c.paths.iter().any(|p| matches(p, path)) {
                hits.push(Hit {
                    class: c.name.into(),
                    at: path.clone(),
                });
            }
        }
        if SEALED_PATHS
            .iter()
            .any(|k| path == k || (k.ends_with('/') && path.starts_with(k)))
        {
            hits.push(Hit {
                class: SEALED.into(),
                at: path.clone(),
            });
        }
    }
    let mut file = String::new();
    for l in diff.lines() {
        if let Some(f) = l
            .strip_prefix("+++ b/")
            .or_else(|| l.strip_prefix("--- a/"))
        {
            file = f.to_string();
            continue;
        }
        if l.starts_with("+++") || l.starts_with("---") {
            continue;
        }
        let Some(text) = l.strip_prefix('+').or_else(|| l.strip_prefix('-')) else {
            continue;
        };
        let at = || format!("{file}: {}", text.trim());
        if text.contains("MANIFEST_FORMAT") {
            hits.push(Hit {
                class: STORE_FORMAT.into(),
                at: at(),
            });
        }
        let config = CONFIG_PATHS.iter().any(|p| matches(p, &file));
        if config && SPEND_WORDS.iter().any(|w| text.contains(w)) {
            hits.push(Hit {
                class: SPEND_KEY.into(),
                at: at(),
            });
        } else if is_default(&file, text) {
            hits.push(Hit {
                class: DEFAULT.into(),
                at: format!("{file} (the config's code or template)"),
            });
        }
    }
    // Each once, in the order first seen: a file's every changed line names its config class once.
    let mut seen = std::collections::HashSet::new();
    hits.retain(|h| seen.insert((h.class.clone(), h.at.clone())));
    hits
}

/// A question to main's guard with no press.
fn asked<'a>(dir: &'a Path, main: &'a str, base: &'a str, head: &'a str) -> door::Asked<'a> {
    door::Asked {
        dir,
        main,
        base,
        head,
        pressed: None,
    }
}

/// Main's keel guard (the script as `main` has it) over `base..head` in `dir`
/// (a tree at the head): its findings, none when it passes or main has no
/// guard. A guard that cannot run is a finding: the keel never passes by
/// default.
///
/// `base` is where the branch left main (`git::merge_base`): main's tip only
/// for a branch that holds all of main. The guard reads two trees, and against
/// a main that has moved on since the cut, everything main
/// gained after the branch was cut comes back reversed: a test main added
/// since reads as a test the branch removed. On 2026-11-15 a fix that landed
/// on main while a branch built added four tests, and that branch, accepted
/// by its review, stopped at the owner's card for removing them.
pub fn keel_guard(p: &Place, dir: &Path, main: &str, base: &str, head: &str) -> Result<Vec<Hit>> {
    let ran = match door::guard(p, asked(dir, main, base, head))? {
        None => return Ok(Vec::new()),
        Some(Ok(ran)) => ran,
        Some(Err(why)) => {
            return Ok(vec![Hit {
                class: KEEL_GUARD.into(),
                at: format!("main's keel guard could not run: {why}"),
            }])
        }
    };
    // Every finding, acknowledged or not, never the first twenty: the card names each (issue 111). A finding a
    // signed `Keel:` trailer acknowledged is still a protected thing the change touches.
    let mut hits = guard_hits(&String::from_utf8_lossy(&ran.stdout));
    if !ran.status.success() && hits.is_empty() {
        hits.push(Hit {
            class: KEEL_GUARD.into(),
            at: format!(
                "main's keel guard failed (exit {:?}): {}",
                ran.status.code(),
                String::from_utf8_lossy(&ran.stderr).trim()
            ),
        });
    }
    Ok(hits)
}

/// One thing of the tests' that a change removes or changes: its file, and what became of it, for a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub path: String,
    pub said: String,
}

/// The tests `base..head` removes or changes, as main's keel guard names them (issue 174): what the review answers for,
/// each by its place and name. A guard that did not say how many it named has not read the range, and is an error, never
/// an empty list; only a main without a guard names none.
pub fn tests_named(p: &Place, main: &str, base: &str, head: &str) -> Result<Vec<Named>> {
    let ran = match door::guard(p, asked(&p.repo, main, base, head))? {
        None => return Ok(Vec::new()),
        Some(Ok(ran)) => ran,
        Some(Err(why)) => anyhow::bail!("main's keel guard could not run: {why}"),
    };
    let out = String::from_utf8_lossy(&ran.stdout);
    let named = tests_in(&out);
    let whole = (out
        .lines()
        .filter_map(|l| l.strip_prefix("keel: tests named: ")))
    .any(|n| n == named.len().to_string());
    if !whole {
        anyhow::bail!(
            "main's keel guard did not name the changed tests (exit {:?}): {}",
            ran.status.code(),
            String::from_utf8_lossy(&ran.stderr).trim()
        );
    }
    Ok(named)
}

/// The tests a guard's words name: its `keel: test: <path>:<line>: <what>: <name>` lines, in a person's words.
fn tests_in(out: &str) -> Vec<Named> {
    (out.lines())
        .filter_map(|l| l.trim().strip_prefix("keel: test: "))
        .filter_map(|l| {
            let (place, rest) = l.split_once(": ")?;
            let (what, name) = rest.split_once(": ")?;
            let (path, _) = place.rsplit_once(':')?;
            let said = match what {
                "test-removed" => format!("`{name}` in {path}, removed"),
                "test-changed" => format!("`{name}` in {path}, changed"),
                "test-moved" => format!("`{name}`, which was in {path}: is it still run?"),
                _ => format!("{path}: {name}, changed"),
            };
            Some(Named {
                path: path.to_string(),
                said,
            })
        })
        .collect()
}

/// Whether `head` goes into `main` as it was reviewed: without a conflict (`git::dry_run`), and with no file of tests
/// or guarded file that both changed. Such a file comes out of the merge as nobody has read it, and a weakened test can hide
/// in that (issue 174), or a guarded line he never saw (build 307); the change goes back to its builder with main in it, as a
/// conflict does.
pub fn fits(p: &Place, main: &str, head: &str) -> Result<Result<(), String>> {
    if let Err(why) = super::git::dry_run(p, main, head)? {
        return Ok(Err(why));
    }
    let from = super::git::merge_base(p, main, head)?;
    let moved = |path: &str| -> Result<bool> {
        let theirs = [
            "diff",
            "--quiet",
            "--no-ext-diff",
            "--no-textconv",
            from.as_str(),
            main,
            "--",
            path,
        ];
        Ok(p.git(&p.repo, &theirs)?.status.code() != Some(0))
    };
    let mut both: Vec<String> = Vec::new();
    for t in tests_named(p, main, &from, head)? {
        if !both.contains(&t.path) && moved(&t.path)? {
            both.push(t.path);
        }
    }
    if !both.is_empty() {
        return Ok(Err(format!(
            "main changed the same tests meanwhile, in {}",
            both.join(", ")
        )));
    }
    for (_, path) in super::git::paths(p, main, head)? {
        if is_held(&path) && moved(&path)? {
            both.push(path);
        }
    }
    Ok(match both.is_empty() {
        true => Ok(()),
        false => Err(format!(
            "main changed the same guarded files meanwhile, in {}",
            both.join(", ")
        )),
    })
}

/// The findings main's guard printed (`--quiet`): each open one (`  <path>:<line>: <rule>: …`, under its heading)
/// and each a signed trailer acknowledged (`keel: acked: …`), the latter marked so. Its headings, its words on how to
/// ack and its refusals of an ack are not findings; a guard that printed none of these but failed is said by the
/// caller in its own words.
fn guard_hits(out: &str) -> Vec<Hit> {
    let hit = |at: String| Hit {
        class: KEEL_GUARD.into(),
        at,
    };
    let mut hits = Vec::new();
    for l in out.lines() {
        let t = l.trim();
        if let Some(path) = t.strip_prefix("keel: only a signature: ") {
            hits.push(Hit {
                class: SIGNATURE.into(),
                at: path.into(),
            });
        } else if let Some(path) = t.strip_prefix("keel: signed: ") {
            hits.push(Hit {
                class: SIGNED.into(),
                at: path.into(),
            });
        } else if let Some(f) = t.strip_prefix("keel: acked: ") {
            hits.push(hit(format!("{f} [acknowledged by a signed Keel: trailer]")));
        } else if is_finding(t) && finding_rule(t).is_some() {
            hits.push(hit(t.to_string()));
        }
    }
    hits
}

/// The files of `hits` that only the owner's signature passes and that are not signed.
pub fn unsigned_alone(hits: &[Hit]) -> Vec<&str> {
    (hits.iter())
        .filter(|h| h.class == SIGNATURE)
        .map(|h| h.at.as_str())
        .collect()
}

/// The files main's guard has a finding in, acknowledged or not, each once.
pub fn guarded_files(hits: &[Hit]) -> Vec<String> {
    let mut all: Vec<String> = (hits.iter())
        .filter(|h| h.class == KEEL_GUARD && finding_rule(&h.at).is_some())
        .filter_map(|h| Some(h.at.split_once(": ")?.0.rsplit_once(':')?.0.to_string()))
        .collect();
    all.sort();
    all.dedup();
    all
}

/// What main's guard said when it did not read the change at all.
pub fn unread(hits: &[Hit]) -> Option<&str> {
    (hits.iter())
        .find(|h| h.class == KEEL_GUARD && finding_rule(&h.at).is_none())
        .map(|h| h.at.as_str())
}

/// Whether the owner's signature on the change names every protected thing of `hits`: then his press needs no code. A file
/// the guard has nothing to say about counts as well (`CLASSES` holds more than the guard), and so does each line that is
/// no file's name: a format, a limit, a package. An empty list is signed by nobody.
pub fn all_signed(hits: &[Hit]) -> bool {
    let signed: Vec<&str> = (hits.iter())
        .filter(|h| h.class == SIGNED)
        .map(|h| h.at.as_str())
        .collect();
    let named = |h: &Hit| match h.class.as_str() {
        SIGNED => true,
        SIGNATURE => false,
        DEPENDENCY => signed.iter().any(|s| s.ends_with("Cargo.lock")),
        // `<path>:<line>: …`, or a file's name, then a colon or a blank and its words.
        _ => (signed.iter()).any(|s| {
            (h.at.strip_prefix(s))
                .is_some_and(|rest| rest.is_empty() || rest.starts_with([':', ' ']))
        }),
    };
    !signed.is_empty() && hits.iter().all(named)
}

/// The files whose lines a card names by what they say, beside the config's: the packages, and the store's format.
const NAMED_BY_LINE: &[&str] = &[
    "Cargo.lock",
    "cockpit/package-lock.json",
    "crates/theseus-store/src/store.rs",
];

/// Whether `path` is one that a card can name as protected: in a class, in the sealed sets, of the config, or in
/// [`NAMED_BY_LINE`]. The files main's guard has a finding in, it compares by itself.
fn is_held(path: &str) -> bool {
    let of = |all: &[&str]| all.iter().any(|p| matches(p, path));
    CLASSES.iter().any(|c| of(c.paths))
        || of(CONFIG_PATHS)
        || of(NAMED_BY_LINE)
        || SEALED_PATHS
            .iter()
            .any(|k| path == *k || (k.ends_with('/') && path.starts_with(k)))
}

/// The protected files that `base..merge` changes and that `merge` holds otherwise than `commit`, which the owner said yes to:
/// main moved one of them too, so nobody has read what the two make together (build 307).
pub(crate) fn held_otherwise(
    p: &Place,
    base: &str,
    merge: &str,
    commit: &str,
) -> Result<Vec<String>> {
    let changed = super::git::paths(p, base, merge)?;
    let mut other = vec![];
    for (_, path) in changed.into_iter().filter(|(_, path)| is_held(path)) {
        let at = |rev: &str| {
            let at = format!(":(literal){path}");
            p.git_ok(&p.repo, &["ls-tree", "--full-tree", rev, "--", &at])
        };
        if at(merge)? != at(commit)? {
            other.push(path);
        }
    }
    Ok(other)
}

/// The rule of a finding line, `<path>:<line>: <rule>: <old> -> <new>`, when it names one of the guard's rules.
fn finding_rule(t: &str) -> Option<&str> {
    let (place, rest) = t.split_once(": ")?;
    let (_, line) = place.rsplit_once(':')?;
    line.parse::<u64>().ok()?;
    let (rule, _) = rest.split_once(": ")?;
    rule_words(rule).map(|_| rule)
}

/// A keel guard rule, in the owner's words.
fn rule_words(rule: &str) -> Option<&'static str> {
    Some(match rule {
        "test-removed" => "a test removed",
        "test-ignored" => "a test switched off",
        "assert-removed" => "a test's assertion removed",
        "assert-weakened" => "a test's assertion loosened",
        "allow-added" => "a lint allowed",
        "budget-raised" => "a bench budget raised",
        "cap-raised" => "a spend or loop cap raised",
        "ceiling-raised" => "a ceiling raised (file sizes, retries, timeouts)",
        "ci-loosened" => "CI loosened",
        "keel-file" => "the keel's own files changed",
        "sealed-reach" => "code that names the sealed exam set",
        "locked-flow" => "the locked Discord task flow changed",
        "owner-reach" => "who may act as the owner, or from where, changed",
        _ => return None,
    })
}

/// One keel guard line in the owner's words: `<path>:<line>: <rule>: <old> -> <new>` as `- <rule in
/// words>: <path>:<line> (<old> -> <new>)`; a line of no finding (the guard could not run) as it is.
fn guard_line(at: &str) -> String {
    let finding = at.split_once(": ").and_then(|(place, rest)| {
        let (rule, change) = rest.split_once(": ")?;
        Some((place, rule_words(rule)?, change))
    });
    match finding {
        Some((place, words, change)) => format!("- {words}: {place} ({change})\n"),
        None => format!("- {at}\n"),
    }
}

/// Whether a line main's guard printed is a finding, as opposed to its heading or its words about
/// how to ack one (`keel: …`, `Keel: <rule> …`).
fn is_finding(at: &str) -> bool {
    !(at.starts_with("keel:") || at.starts_with("Keel:"))
}

/// Every protected thing `hits` names, in plain words, whole: never cut (issue 111). Empty for none.
/// Grouped by class, each class's paths in one list and each of main's keel guard findings on a line
/// of its own.
pub fn card_lines(hits: &[Hit]) -> String {
    let mut out = String::new();
    let mut classes: Vec<&str> = hits.iter().map(|h| h.class.as_str()).collect();
    classes.sort_unstable();
    classes.dedup();
    for class in classes {
        let at: Vec<&str> = (hits.iter())
            .filter(|h| h.class == class)
            .map(|h| h.at.as_str())
            .collect();
        match class {
            KEEL_GUARD => {
                let found: Vec<&&str> = at.iter().filter(|a| is_finding(a)).collect();
                let said = match found.is_empty() {
                    true => at.iter().collect::<Vec<_>>(),
                    false => found,
                };
                out.push_str("Guarded files, budgets, caps and ceilings (main's keel guard):\n");
                for a in said {
                    out.push_str(&guard_line(a));
                }
            }
            STORE_FORMAT => {
                out.push_str("The store's format number (a one-way bump: an older build cannot read the store after it):\n");
                for a in at {
                    out.push_str(&format!("- {a}\n"));
                }
            }
            DEFAULT => {
                out.push_str("Config defaults (what every install runs with):\n");
                for a in at {
                    out.push_str(&format!("- {a}\n"));
                }
            }
            SPEND_KEY => {
                out.push_str("Spend limits and their defaults:\n");
                for a in at {
                    out.push_str(&format!("- {a}\n"));
                }
            }
            DEPENDENCY => {
                out.push_str("Packages the build pulls in:\n");
                for a in at {
                    out.push_str(&format!("- {a}\n"));
                }
            }
            SIGNATURE => out.push_str(&format!(
                "Passed by your 1Password signature alone, and not signed: {}\n",
                at.join(", ")
            )),
            SIGNED => out.push_str(&format!(
                "Signed with your 1Password key already: {}\n",
                at.join(", ")
            )),
            SEALED => {
                out.push_str(&format!("The sealed exam set's code: {}\n", at.join(", ")));
            }
            name => {
                let why = (CLASSES.iter())
                    .find(|c| c.name == name)
                    .map_or(name, |c| c.why);
                out.push_str(&format!("{} ({name}): {}\n", capital(why), at.join(", ")));
            }
        }
    }
    out
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn classes(paths: &[&str], diff: &str) -> Vec<String> {
        let paths: Vec<String> = paths.iter().map(|p| (*p).to_string()).collect();
        let mut c: Vec<String> = classify(&paths, diff)
            .into_iter()
            .map(|h| h.class)
            .collect();
        c.dedup();
        c
    }

    #[test]
    fn the_patterns_match_within_and_across_segments() {
        assert!(matches("scripts/keel-*", "scripts/keel-guard.py"));
        assert!(!matches("scripts/keel-*", "scripts/keel/x.py"));
        assert!(matches(
            "crates/theseus-sandbox/**",
            "crates/theseus-sandbox/src/lib.rs"
        ));
        assert!(matches(
            "crates/theseus-core/src/aws/**/*iam*",
            "crates/theseus-core/src/aws/iam.rs"
        ));
        assert!(matches(
            "crates/theseus-core/src/aws/**/*polic*",
            "crates/theseus-core/src/aws/hands/policy.rs"
        ));
        assert!(!matches(
            "crates/theseus-core/src/policy.rs",
            "crates/theseus-core/src/policy.rsx"
        ));
    }

    /// A plain change is no class: it joins after its review.
    #[test]
    fn a_plain_change_is_no_class() {
        let diff = "--- a/crates/theseus-core/src/recall.rs\n+++ b/crates/theseus-core/src/recall.rs\n+let n = 3;\n";
        assert!(classes(
            &["crates/theseus-core/src/recall.rs", "docs/notes/x.md"],
            diff
        )
        .is_empty());
    }

    #[test]
    fn the_sandbox_is_the_owners() {
        assert_eq!(
            classes(&["crates/theseus-sandbox/src/seccomp.rs"], ""),
            ["sandbox"]
        );
    }

    #[test]
    fn policy_and_approvals_are_the_owners() {
        assert_eq!(
            classes(&["crates/theseus-core/src/approval.rs"], ""),
            ["policy"]
        );
        assert_eq!(
            classes(&["crates/theseus-core/src/policy/modes.rs"], ""),
            ["policy"]
        );
    }

    /// Every path the sandbox and policy classes hold, named here apart from
    /// [`CLASSES`], so a path dropped from the table fails a test.
    #[test]
    fn every_sandbox_and_policy_path_is_the_owners() {
        for p in [
            "crates/theseus-sandbox/src/lib.rs",
            "crates/theseus-kernel/src/job_l1.rs",
            "crates/theseus-core/src/hosts/ssh.rs",
            "scripts/host/runner",
        ] {
            assert_eq!(classes(&[p], ""), ["sandbox"], "{p}");
        }
        for p in [
            "crates/theseus-core/src/policy.rs",
            "crates/theseus-core/src/policy/modes.rs",
            "crates/theseus-core/src/approval.rs",
            "crates/theseus-core/src/places.rs",
            "crates/theseus-core/src/ceiling.rs",
            "crates/theseus-core/src/external.rs",
            "crates/theseus-core/src/toolrun/order.rs",
            "crates/theseus-core/src/sandbox.rs",
            "crates/theseus-core/src/sandbox/self_build.rs",
            "crates/theseus-core/src/egress.rs",
            "crates/theseus-core/src/config/work_hosts.rs",
            "crates/theseus-core/src/config_change/press.rs",
            "crates/theseus-core/src/rpc/press_card.rs",
        ] {
            assert_eq!(classes(&[p], ""), ["policy"], "{p}");
        }
    }

    #[test]
    fn aws_iam_and_policies_are_the_owners() {
        assert_eq!(classes(&["infra/aws/core.yaml"], ""), ["aws-iam"]);
        assert_eq!(
            classes(&["crates/theseus-core/src/aws/session.rs"], ""),
            ["aws-iam"]
        );
        assert!(classes(&["crates/theseus-core/src/aws/cost.rs"], "").is_empty());
    }

    #[test]
    fn git_confinement_is_reserved_for_the_owner() {
        assert_eq!(
            classes(&["crates/theseus-core/src/rsi/tree_git.rs"], ""),
            ["self"]
        );
    }

    #[test]
    fn secrets_are_the_owners() {
        assert_eq!(
            classes(&["crates/theseus-core/src/secrets.rs"], ""),
            ["secrets"]
        );
        assert_eq!(
            classes(&["crates/theseus-core/src/scrub/shapes.rs"], ""),
            ["secrets"]
        );
    }

    #[test]
    fn the_gate_the_guard_and_the_ceilings_are_the_owners() {
        for p in [
            "scripts/keel-guard.py",
            "scripts/keel-signers",
            "scripts/gate.sh",
            "scripts/long-files.txt",
        ] {
            assert_eq!(classes(&[p], ""), ["keel"], "{p}");
        }
    }

    /// The data rule's files, each named here apart from [`CLASSES`]: the
    /// chokepoint, the turn's floor, the route's pick, the classifier and its
    /// parts, the exits, the peer checks and the web UI's door
    /// (theseus-ozplq).
    #[test]
    fn the_data_rules_files_are_the_owners() {
        for p in [
            "crates/theseus-core/src/data_gate.rs",
            "crates/theseus-core/src/turn/data_step.rs",
            "crates/theseus-core/src/routing.rs",
            "crates/theseus-core/src/content.rs",
            "crates/theseus-core/src/content/cn.rs",
            "crates/theseus-core/src/content_scene.rs",
            "crates/theseus-core/src/content_wait.rs",
            "crates/theseus-core/src/turn/content_step.rs",
            "crates/theseus-core/src/judge/content.rs",
            "crates/theseus-core/src/fact/content.rs",
            "crates/theseus-core/src/rpc/content.rs",
            "crates/theseus-core/src/config/content_based_security.rs",
            "crates/theseus-protocol/src/content.rs",
            "crates/theseus-core/src/exits.rs",
            "crates/theseus-core/src/peer.rs",
            "crates/theseus-core/src/peer_proc.rs",
            "crates/theseusd/src/web.rs",
        ] {
            assert_eq!(classes(&[p], ""), ["data-rule"], "{p}");
        }
        // The route's config table is the owner's by the guard's own word:
        // `KEEL_FILES` says "NOT config/routing.rs", and no class claims it.
        assert!(classes(&["crates/theseus-core/src/config/routing.rs"], "").is_empty());
        // A name that merely ends in the word is not the rule.
        assert!(classes(&["crates/theseus-core/src/tests_content_flags.rs"], "").is_empty());
    }

    /// The strings of the tuple `name = (` .. `)` in the keel guard's source:
    /// a comment is dropped first, then the tuple ends at the `)` that is
    /// left, whether on its own line or on the opening one.
    ///
    /// `sealed::tests`'s copy once ended at the *first* `)` anywhere in the
    /// body, which a comment inside the tuple supplies, and so read only the
    /// paths above that comment; here that hid four of the guard's files,
    /// `routing.rs` and `turn/data_step.rs` among them, and this test passed
    /// while the gap it is here to catch was open. That copy was fixed, and
    /// went with the sealed sets (issue 124).
    fn guard_tuple(src: &str, name: &str) -> Vec<String> {
        let after = src
            .split_once(&format!("\n{name} = ("))
            .unwrap_or_else(|| panic!("scripts/keel-guard.py has no {name}"))
            .1;
        let mut out = Vec::new();
        for line in after.lines() {
            let code = line.split('#').next().unwrap_or_default();
            let mut rest = code;
            while let Some(i) = rest.find('"') {
                let tail = &rest[i + 1..];
                let Some(j) = tail.find('"') else { break };
                out.push(tail[..j].to_string());
                rest = &tail[j + 1..];
            }
            // The tuple's close, on its own line or on the opening one.
            if code.contains(')') {
                break;
            }
        }
        out
    }

    /// The parser reads every entry of `KEEL_FILES`, not the ones above the
    /// first comment with a `)` in it (`sealed::tests`'s older copy read 13
    /// of 23). The count is checked against a second, line-based count, and
    /// the ten paths that sit below that comment are named.
    #[test]
    fn the_parser_reads_every_entry_of_the_guards_file_list() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let src = std::fs::read_to_string(root.join("scripts/keel-guard.py")).unwrap();
        let files = guard_tuple(&src, "KEEL_FILES");
        let body = src.split_once("\nKEEL_FILES = (").unwrap().1;
        let body = body.split_once("\n)").unwrap().0;
        let by_line = body
            .lines()
            .filter(|l| l.trim_start().starts_with('"'))
            .count();
        assert!(by_line >= 23, "the line count itself is wrong: {by_line}");
        assert_eq!(files.len(), by_line, "{files:?}");
        for p in [
            "crates/theseus-core/src/routing.rs",
            "crates/theseus-core/src/turn/data_step.rs",
            "crates/theseus-core/src/content/cn.rs",
            "crates/theseus-core/src/data_gate.rs",
            "crates/theseus-core/src/exits.rs",
            "crates/theseus-core/src/peer.rs",
            "crates/theseus-core/src/peer_proc.rs",
            "crates/theseusd/src/web.rs",
            "scripts/scrub-added.sh",
            "scripts/test_scrub_added.py",
        ] {
            assert!(files.iter().any(|f| f == p), "{p} not read: {files:?}");
        }
    }

    /// One source for the two lists (theseus-ozplq): every file main's keel
    /// guard holds is in a class, so a path added to `KEEL_FILES` with no
    /// class to hold it fails here rather than reaching main behind a branch's
    /// own `Keel:` ack.
    #[test]
    fn every_file_the_keel_guard_holds_is_in_a_class() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let src = std::fs::read_to_string(root.join("scripts/keel-guard.py")).unwrap();
        let files = guard_tuple(&src, "KEEL_FILES");
        let prefixes = guard_tuple(&src, "KEEL_PREFIXES");
        assert!(!files.is_empty() && !prefixes.is_empty(), "{files:?}");
        let held = |p: &str| !classify(&[p.to_string()], "").is_empty();
        let missing: Vec<&String> = files
            .iter()
            .filter(|p| !held(p))
            .chain(prefixes.iter().filter(|p| !held(&format!("{p}held.rs"))))
            .collect();
        assert!(
            missing.is_empty(),
            "scripts/keel-guard.py holds these, and no keel CLASS does: {missing:?}"
        );
    }

    #[test]
    fn the_sealed_dirs_code_is_the_owners() {
        let c = classes(&["crates/theseus-core/src/rsi/sealed/filter.rs"], "");
        assert_eq!(c, ["sealed"]);
    }

    /// The hold's list of behaviour paths decides which branches are scored,
    /// so a self branch that changes it stops at the owner's card (issue 15).
    #[test]
    fn the_sealed_hold_s_list_is_the_owners() {
        let c = classes(&["crates/theseus-core/src/rsi/sealed/hold.rs"], "");
        assert_eq!(c, ["sealed"]);
    }

    #[test]
    fn the_exam_set_in_the_repository_is_the_sealed_class_too() {
        let c = classes(&["crates/theseus-exam/exam/exam-v2.toml"], "");
        assert_eq!(c, ["sealed"]);
    }

    #[test]
    fn the_switch_the_budget_and_this_door_are_the_owners() {
        for p in [
            "crates/theseus-core/src/rsi/switch.rs",
            "crates/theseus-core/src/rsi/join/keel.rs",
        ] {
            assert_eq!(classes(&[p], ""), ["self"], "{p}");
        }
    }

    #[test]
    fn a_store_format_change_is_the_owners() {
        let diff = "--- a/crates/theseus-store/src/store.rs\n+++ b/crates/theseus-store/src/store.rs\n-pub const MANIFEST_FORMAT: u32 = 32;\n+pub const MANIFEST_FORMAT: u32 = 33;\n";
        assert_eq!(
            classes(&["crates/theseus-store/src/store.rs"], diff),
            ["store-format"]
        );
    }

    /// Every finding main's guard printed is named, an acknowledged one too, marked so; its headings, its words on
    /// how to ack and a refused ack are not findings (issue 111's review).
    #[test]
    fn every_guard_finding_is_named_acknowledged_or_not() {
        let out = "keel: acked: tests/a.rs:3: test-removed: fn a -> (gone)\n\
                   keel: refused the ack `Keel: x` on 1234567890: not a rule\n\
                   keel: 1 erosions of a test, a budget or a ceiling (a branch, abc):\n\
                   \x20 scripts/long-files.txt:2: ceiling-raised: 3000 -> 3200\n\
                   keel: each passes only with the owner's yes: …\n\
                   \x20 Keel: ceiling-raised scripts/long-files.txt — <why>\n";
        let hits = guard_hits(out);
        let at: Vec<&str> = hits.iter().map(|h| h.at.as_str()).collect();
        assert_eq!(
            at,
            [
                "tests/a.rs:3: test-removed: fn a -> (gone) [acknowledged by a signed Keel: trailer]",
                "scripts/long-files.txt:2: ceiling-raised: 3000 -> 3200",
            ]
        );
        let said = card_lines(&hits);
        assert!(
            said.contains("- a test removed: tests/a.rs:3 (fn a -> (gone) [acknowledged"),
            "{said}"
        );
        assert!(
            said.contains(
                "- a ceiling raised (file sizes, retries, timeouts): scripts/long-files.txt:2"
            ),
            "{said}"
        );
    }

    /// A config default's value can change on a line that names no default: every changed line of the config's code
    /// or template is disclosed, once a file, beside the spend keys (issue 111's review).
    #[test]
    fn a_change_to_a_config_default_is_named_once_a_file() {
        let diff = "--- a/crates/theseus-core/src/config/mcp_server.rs\n+++ b/crates/theseus-core/src/config/mcp_server.rs\n-    Posture::Approve\n+    Posture::Notify\n";
        let hits = classify(
            &["crates/theseus-core/src/config/mcp_server.rs".into()],
            diff,
        );
        assert_eq!(
            hits,
            [Hit {
                class: DEFAULT.into(),
                at: "crates/theseus-core/src/config/mcp_server.rs (the config's code or template)"
                    .into(),
            }]
        );
    }

    #[test]
    fn a_spend_key_is_the_owners() {
        let diff = "--- a/crates/theseus-core/config/theseus.example.toml\n+++ b/crates/theseus-core/config/theseus.example.toml\n-# day_usd = 30.0\n+# day_usd = 300.0\n";
        assert_eq!(
            classes(&["crates/theseus-core/config/theseus.example.toml"], diff),
            ["spend-key"]
        );
        // The same words outside the config are code, not a key.
        let code = "--- a/crates/theseus-core/src/recall.rs\n+++ b/crates/theseus-core/src/recall.rs\n+let cost_usd = 0.0;\n";
        assert!(classes(&["crates/theseus-core/src/recall.rs"], code).is_empty());
    }
}
