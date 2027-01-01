//! What the code asks of a pursuit that closes `done` (branch 333): the owner asked that success means "landed on main or on a card
//! for me, not just \"review passed\"", and that the code holds it. [`owed`] is asked by `task_close`, and its refusal says what is
//! missing; `abandoned` with the reason is the other end, and a question to him is no end: the pursuit waits for his answer.
//!
//! - **No task of it still works**, and the newest review of it passed. One that did not is answered by a review that passes,
//!   or by evidence `answers:<the review's id>` whose note says what was mended and what became a ticket (a work has one review and
//!   one look at its mends). Whether a review is worth it at all is the model's to judge: none is asked for.
//! - **Code is on main.** A pursuit with a lane that is a checkout, or is gone, names `commit:<sha>`, and main holds it: a landing of
//!   `work.land`'s, else the repository of the lane, or of its conversation's directory, as it was last fetched. Or
//!   `card:<words of the question>`: a question of its own about the work that he has answered.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use theseus_kernel::children::{self, Kind};
use theseus_kernel::{Execution, Kernel};
use theseus_protocol::tasks::TaskEvidence;
use theseus_store::{kinds, Store as _};

use crate::ask::{AskAnswer, ANSWER_PREFIX};
use crate::pursuit::Pursuit;
use crate::store::Store;
use crate::task::short;

/// Where main is, as a clone knows it: the remote's first.
const MAINS: [&str; 4] = ["origin/main", "origin/master", "main", "master"];

/// Why the pursuit `p` may not close `done` with `evidence`, `dir` being where its conversation works; none when it may.
pub fn owed(
    (store, kernel): (&Store, &Kernel),
    p: &Pursuit,
    dir: Option<&str>,
    evidence: &[TaskEvidence],
) -> Result<(), String> {
    let of = |kind: &str| {
        let kind = kind.to_string();
        let named = move |e: &&TaskEvidence| e.identity.trim().starts_with(&kind);
        evidence.iter().filter(named)
    };
    let after = |e: &TaskEvidence| {
        let said = e.identity.split_once(':').map_or("", |(_, rest)| rest);
        said.trim().to_lowercase()
    };
    let tasks = (kernel.tasks(Some(&p.execution)))
        .map_err(|e| format!("Not closed: its tasks could not be read: {e:#}"))?;
    if let Some(t) = tasks.iter().find(|t| !t.state.is_terminal()) {
        return Err(format!(
            "Not closed: task {} still works for it. End your turn: its report wakes you. Or close that task first.",
            short(&t.session_id)
        ));
    }
    if let Some((t, why)) = not_passed(store, &tasks) {
        let id = short(&t.session_id);
        let answered = |e: &TaskEvidence| {
            after(e).ends_with(&id) && e.note.as_deref().is_some_and(|n| !n.trim().is_empty())
        };
        if !of("answers:").any(answered) {
            return Err(format!(
                "Not closed: the review {id} {why}. Mend it and have the mends looked at, or give evidence `answers:{id}` whose \
                 `note` says what was mended and what became a ticket."
            ));
        }
    }
    let Some(lane) = code_lane(p) else {
        return Ok(());
    };
    let commits: Vec<String> = of("commit:").map(after).collect();
    let landed = |c: &String| on_main(store, c, [Some(lane.as_path()), dir.map(Path::new)]);
    if commits.iter().any(landed) {
        return Ok(());
    }
    let cards: Vec<String> = of("card:").map(after).filter(|w| w.len() > 3).collect();
    let asked = match cards.is_empty() {
        true => vec![],
        false => answered(store, kernel, p).map_err(|e| format!("Not closed: {e:#}"))?,
    };
    if asked
        .iter()
        .any(|q| cards.iter().any(|c| q.contains(c.as_str())))
    {
        return Ok(());
    }
    Err(format!(
        "Not closed: {} A passed review is not the end. Land it and name the commit that main holds, `commit:<sha>` (fetch first, \
         where others push). If it is his to land, ask him with `owner_ask`, and close with `card:<words of the question>` \
         once he has answered. If it cannot be done, close it `abandoned` and say why.",
        match commits.first() {
            Some(c) => format!("main does not hold {c}, as far as can be read here."),
            None => "its work is code, and nothing says that main holds it.".into(),
        }
    ))
}

/// The newest review among `tasks` and what is open of it, when it did not pass.
fn not_passed<'a>(store: &Store, tasks: &'a [Execution]) -> Option<(&'a Execution, String)> {
    let mut reviews: Vec<_> = (tasks.iter())
        .filter_map(|t| crate::task_review::verdict(store, &t.session_id).map(|v| (t, v)))
        .collect();
    reviews.sort_by_key(|(t, _)| t.created_at_ms);
    match reviews.pop()? {
        (_, Some(form)) if form.verdict == "pass" => None,
        (t, Some(_)) => Some((t, "sent the work back".into())),
        (t, None) => Some((t, "ended without a verdict".into())),
    }
}

/// Where the code of `p` is, when its work is code: the path its lane names, but for one that is there and no checkout.
fn code_lane(p: &Pursuit) -> Option<PathBuf> {
    let lane = p.lane.as_deref()?;
    let path = (lane.split_whitespace())
        .map(|w| w.trim_matches([',', ';', '`', '"']))
        .find(|w| w.starts_with(['/', '~']))
        .map(crate::config::expand_home)
        .unwrap_or_default();
    (!path.exists() || git(&path, &["rev-parse", "--git-dir"])).then_some(path)
}

/// Whether main holds `commit`: by a landing of `work.land`'s, else by what the first of `dirs` that is a checkout knows.
fn on_main(store: &Store, commit: &str, dirs: [Option<&Path>; 2]) -> bool {
    if commit.len() < 7 || !commit.chars().all(|c| c.is_ascii_hexdigit()) {
        return false;
    }
    let by_landing = crate::landing::book::read(store).is_ok_and(|all| {
        let is = |c: &str| c.starts_with(commit);
        all.iter()
            .any(|l| l.merged_ms > 0 && (is(&l.commit) || l.merge.as_deref().is_some_and(is)))
    });
    let holds = |dir: &Path| {
        let known = |main: &&&str| git(dir, &["rev-parse", "--verify", "-q", main]);
        let main = MAINS.iter().find(known);
        main.is_some_and(|m| git(dir, &["merge-base", "--is-ancestor", commit, m]))
    };
    by_landing || dirs.into_iter().flatten().any(holds)
}

/// Whether git says yes to `args` in `dir`. It reads, and runs nothing that the checkout names.
fn git(dir: &Path, args: &[&str]) -> bool {
    let mut c = Command::new("git");
    c.args(crate::landing::tree_git::HARDENED)
        .arg("-C")
        .arg(dir);
    c.args(args).stdin(Stdio::null()).stdout(Stdio::null());
    c.stderr(Stdio::null());
    let run = || children::spawn(Kind::Owned, || c.spawn(), |c| Some(c.id()))?.wait();
    theseus_store::blocking(run).is_ok_and(|s| s.success())
}

/// The questions of `p`'s own that the owner answered, in small letters.
fn answered(store: &Store, kernel: &Kernel, p: &Pursuit) -> anyhow::Result<Vec<String>> {
    let found =
        theseus_store::blocking(|| store.inner().latest_with_prefix(kinds::META, ANSWER_PREFIX))?;
    let mut out = Vec::new();
    for r in found {
        let given = r.decode::<AskAnswer>().is_ok_and(|a| !a.expired);
        let id = r.key.as_deref().and_then(|k| k.strip_prefix(ANSWER_PREFIX));
        let Some(id) = id.filter(|_| given) else {
            continue;
        };
        let asked = kernel.action(id)?.filter(|a| a.execution_id == p.execution);
        if let Some(q) = asked.as_ref().and_then(crate::ask::input_of) {
            out.push(q.question.to_lowercase());
        }
    }
    Ok(out)
}
