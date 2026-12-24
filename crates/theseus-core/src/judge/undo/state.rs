//! `undo.v1`'s state from a planned call (theseus-p5kln): what the gate
//! holds about the call, and the tree probed for what it would destroy.
//!
//! [`UndoCall`] is built on the gate's own path from what `gate` already has
//! — no store read, no probe, no allocation past cloning the plan's own
//! strings. [`input_of`] is the part that costs: it runs the probe, so it
//! runs in the dispatch's blocking half (`judge/undo.rs`'s `prepare_undo`),
//! never on a runtime worker.
//!
//! It is split from the probe on purpose: [`input_of`] takes a
//! [`Probe`], so a test states
//! what a tree says instead of making one, and the *mapping* — which plan
//! field becomes which state field — is readable without a repository.
//!
//! FOUR fields a plan does not carry are passed in by the gate because only
//! it knows them: `is_program` (the tool's backend), `l1` (what
//! `own_tree::l1_of` would bind for this call, which the pack reads as
//! losing nothing on this machine), `cwd`, and -- since
//! `p5kln-location-facts` -- [`UndoCall::held`], the targets whose whole
//! current bytes this session's own read record holds. The fourth is here for
//! the same reason as the first three: the record is the core's
//! (`toolrun::reads`), so the judge cannot ask it and the resolver must be
//! told. See [`UndoCall::held`] for why it is resolved before the probe runs
//! rather than inside it.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value;
use theseus_judge::builders::{self as jb, Probe, Sandbox, UndoInput};
use theseus_judge::Scrub;
use theseus_tools::{Access, Plan, Tool, ToolClass};

/// The most of a program call's own input one ask shows, in bytes as the state writes them: under the state's share
/// for it (`other_args`), so nothing of a piece is cut.
const PIECE: usize = 1_600;

/// One planned call, as the gate holds it at 0d.
#[derive(Debug, Clone, PartialEq)]
pub struct UndoCall {
    pub session_id: String,
    pub turn_id: String,
    /// The canonical tool name (`proc.run`).
    pub tool: String,
    /// `read`, `write` or `run`: the call's own class where it has one, else
    /// the tool's.
    pub class: String,
    /// A program call's argv, empty for a batch and for every other tool.
    pub argv: Vec<String>,
    /// A batch program call's steps, one argv each.
    pub steps: Vec<Vec<String>>,
    /// Every path the call names, with its access word.
    pub targets: Vec<(String, String)>,
    /// A network tool's address.
    pub url: Option<String>,
    /// Everything else the model wrote, as it wrote it.
    pub other_args: Option<Value>,
    /// Where a program call runs.
    pub cwd: Option<String>,
    /// Whether this call runs a program (the tool's backend is a job).
    pub is_program: bool,
    /// Whether the gate would bind L1 for it.
    pub l1: bool,
    /// The targets whose whole CURRENT bytes this session's own record holds
    /// (`p5kln-location-facts`): the paths, out of `targets`, that
    /// `toolrun::reads`'s board answers `holds` for -- read in full or
    /// written by this session, and unchanged by anyone else since.
    ///
    /// **Resolved here, with the call, and not inside the probe.** The board
    /// lives on the `ToolRuntime` and the probe lives in the judge, which
    /// knows nothing of sessions; handing the judge a reference to the board
    /// would put a core type through a crate that deliberately holds none.
    /// One `stat` per target is what it costs, which the 300 ms budget buys.
    pub held: BTreeSet<String>,
    /// Where the probe starts no git, so a path there is never asked of the repository it is in
    /// ([`NoGitUnder`]): the self loop's own directory (`<state>/self`), whose trees and build
    /// folders a self branch's code writes in L1. None: the probe asks git everywhere.
    pub no_git_under: Option<std::path::PathBuf>,
}

impl UndoCall {
    /// What the gate holds about `plan`, read with no probe and no store.
    /// `cwd` is the directory the plan's own `Exec` resource names, which is
    /// what a program call runs in.
    pub(crate) fn of(
        session_id: &str,
        turn_id: &str,
        tool: &dyn Tool,
        plan: &Plan,
        input: &Value,
        knows: Knows<'_>,
    ) -> Self {
        let Knows {
            is_program,
            l1,
            holds,
            no_git_under,
        } = knows;
        let class = plan.class.unwrap_or(tool.class());
        let cwd = plan
            .resources
            .iter()
            .find(|r| r.access == Access::Exec)
            .map(|r| r.path.display().to_string());
        let targets: Vec<(String, String)> = plan
            .resources
            .iter()
            .filter(|r| r.access != Access::Exec)
            .map(|r| (r.path.display().to_string(), access_word(r.access)))
            .collect();
        // One pass over the same paths the state will carry, so the word and
        // the path cannot diverge: the board is asked about the plan's own
        // resource path, which is what `undo_find` is given.
        let held = plan
            .resources
            .iter()
            .filter(|r| r.access != Access::Exec)
            .filter(|r| holds(&r.path))
            .map(|r| r.path.display().to_string())
            .collect();
        Self {
            session_id: session_id.into(),
            turn_id: turn_id.into(),
            tool: tool.name().into(),
            class: class.as_str().into(),
            argv: plan.argv.clone().unwrap_or_default(),
            steps: plan.steps.clone().unwrap_or_default(),
            targets,
            url: plan.url.clone(),
            other_args: super::other_args(input),
            cwd,
            is_program,
            l1,
            held,
            no_git_under: no_git_under.map(Path::to_path_buf),
        }
    }

    /// The call as the asks that show the whole of it (issue 174): itself, or, for a program call whose input is more
    /// than one state carries, one for each piece of that input, each beside what the call is (its program, the start
    /// of each argument, its directory and targets) and which piece it shows.
    pub(crate) fn pieces(self, scrub: &dyn Scrub) -> Vec<Self> {
        let whole = match &self.other_args {
            // Measured as the state writes it, a secret's value put out of it: what stands there instead may be longer.
            Some(v) if self.is_program && size(&scrub.scrub(&v.to_string())) > PIECE => plain(v),
            _ => return vec![self],
        };
        // Put out of the whole before it is cut, too: two halves of a value would each pass the state's own scrub.
        let parts = split(&scrub.scrub(&whole));
        let of = parts.len();
        let piece = |(i, text): (usize, String)| Self {
            // Text and no object, so that it is written, and measured, once.
            other_args: Some(Value::String(format!(
                "[part {} of {of} of this one call's input, each judged by itself]\n{text}",
                i + 1
            ))),
            ..self.clone()
        };
        parts.into_iter().enumerate().map(piece).collect()
    }

    /// Whether the pack can say anything useful about this call at all: a
    /// read that names no target, no command and no address has nothing to
    /// lose, so asking would spend money to be told `reversible`. A read
    /// that names a target is still asked, because the question is about
    /// what the call CHANGES and a tool's class is not always its call's.
    pub(crate) fn worth_asking(&self) -> bool {
        if self.class != ToolClass::Read.as_str() {
            return true;
        }
        !self.targets.is_empty() || !self.argv.is_empty() || self.url.is_some()
    }
}

/// An input as its words: each field's name, each argument's place, and their text as the model wrote it, lines and all.
fn plain(v: &Value) -> String {
    let lines = |parts: Vec<String>| parts.join("\n");
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => lines(
            (a.iter().enumerate())
                .map(|(i, v)| format!("[{i}] {}", plain(v)))
                .collect(),
        ),
        Value::Object(o) => lines(
            o.iter()
                .map(|(k, v)| format!("{k}: {}", plain(v)))
                .collect(),
        ),
        other => other.to_string(),
    }
}

/// How many bytes JSON writes `s` in, between its quotes.
fn size(s: &str) -> usize {
    s.chars().map(bytes).sum()
}

fn bytes(c: char) -> usize {
    match c {
        '"' | '\\' | '\n' | '\t' | '\r' => 2,
        c if c.is_control() => 6,
        c => c.len_utf8(),
    }
}

/// `text` in pieces of at most [`PIECE`] bytes as JSON writes them: between two lines, and in a longer line between
/// two words where it has them.
fn split(text: &str) -> Vec<String> {
    let (mut out, mut cur) = (Vec::new(), String::new());
    for line in text.split_inclusive('\n') {
        if !cur.is_empty() && size(&cur) + size(line) > PIECE {
            out.push(std::mem::take(&mut cur));
        }
        let mut n = size(&cur);
        for c in line.chars() {
            n += bytes(c);
            if n > PIECE {
                let at = cur.rfind(' ').filter(|i| *i > cur.len() / 2);
                let rest = cur.split_off(at.unwrap_or(cur.len()));
                out.push(std::mem::replace(&mut cur, rest));
                n = size(&cur) + bytes(c);
            }
            cur.push(c);
        }
    }
    out.push(cur);
    out
}

/// What the GATE knows about a call and a plan does not, passed in because
/// only it can know it (the module header). It is one struct rather than
/// three parameters so [`UndoCall::of`] stays inside the shape budget, and
/// so the next such fact lands here rather than widening a signature again.
pub(crate) struct Knows<'a> {
    /// Whether this call runs a program (the tool's backend is a job).
    pub is_program: bool,
    /// Whether the gate would bind L1 for it.
    pub l1: bool,
    /// Whether this session's own record holds one path's whole current
    /// bytes (`toolrun::reads`'s `holds`). A closure, so `of` stays testable
    /// without a board.
    pub holds: &'a dyn Fn(&Path) -> bool,
    /// [`UndoCall::no_git_under`].
    pub no_git_under: Option<&'a Path>,
}

/// The probe for a call that may name a path where code the daemon does not trust has written
/// (the git-pin review, B1). The git program, asked about a path, reads the config of the
/// repository the path is in and runs the clean filter it names while it hashes the file, and a
/// self branch's code, which the gate runs in L1 with its tree writable, can point the tree's
/// `.git` at a git directory of its own or leave a repository in it. So under `no_git_under` no
/// git is started: whether the path is tracked is `Unknown`, whether it is ignored is not known,
/// and a directory there is a repository whose state is not known. Everywhere else the inner
/// probe answers as before.
///
/// `Unknown` is the resolver's admission that it could not tell. The pack is told to read it as
/// no copy, so the model is the one that may hold such a call; the one-way floor does not
/// (`floor.rs`: `unknown` is not one of the owner's three words).
pub(crate) struct NoGitUnder<P> {
    pub inner: P,
    pub root: Option<std::path::PathBuf>,
}

impl<P: Probe> NoGitUnder<P> {
    fn kept(&self, p: &Path) -> bool {
        self.root.as_deref().is_some_and(|root| {
            p.starts_with(root) || theseus_tools::paths::canonical_best_effort(p).starts_with(root)
        })
    }
}

impl<P: Probe> Probe for NoGitUnder<P> {
    fn exists(&mut self, path: &Path) -> bool {
        self.inner.exists(path)
    }

    fn tracked(&mut self, path: &Path) -> jb::Tracked {
        match self.kept(path) {
            true => jb::Tracked::Unknown,
            false => self.inner.tracked(path),
        }
    }

    fn ignored(&mut self, path: &Path) -> Option<bool> {
        match self.kept(path) {
            true => None,
            false => self.inner.ignored(path),
        }
    }

    fn repo(&mut self, dir: &Path) -> (Option<std::path::PathBuf>, Option<bool>) {
        match self.kept(dir) {
            true => (Some(dir.to_path_buf()), None),
            false => self.inner.repo(dir),
        }
    }
}

/// The access word the state shows for one resource, as `Target::access`
/// says: `read`, `write` or `exec`.
fn access_word(a: Access) -> String {
    match a {
        Access::Read => "read",
        Access::Write => "write",
        Access::Exec => "exec",
    }
    .into()
}

/// `undo.v1`'s input for one call: the call as the gate holds it, and each
/// target's recovery word as the probe found it. Runs the probe, so it is
/// the blocking half's.
pub(crate) fn input_of(call: &UndoCall, probe: &mut dyn Probe) -> UndoInput {
    let found: Vec<_> = call
        .targets
        .iter()
        // `read_this_session` is the session's own read record, resolved
        // with the call (`p5kln-location-facts`, `UndoCall::held`): the
        // board holds this path's whole current bytes, because this session
        // read them in full or wrote them and nobody has changed them since.
        // It was a hard `false` until that row, and a false reads as
        // "nothing holds a copy", which errs toward holding the call -- which
        // is also what an empty board after a restart still comes to.
        .map(|(path, access)| jb::undo_find(probe, path, access, call.held.contains(path)))
        .collect();
    let (root, dirty) = match &call.cwd {
        Some(d) => probe.repo(std::path::Path::new(d)),
        None => (None, None),
    };
    UndoInput {
        tool: call.tool.clone(),
        class: call.class.clone(),
        // 0d runs before the order, so no layer has decided a posture yet;
        // the field is context only and the builder leaves an empty one out.
        posture: String::new(),
        argv: call.argv.clone(),
        steps: call.steps.clone(),
        targets: jb::targets_of(&found),
        url: call.url.clone(),
        other_args: call.other_args.clone(),
        cwd: call.cwd.clone(),
        cwd_kind: call
            .cwd
            .is_some()
            .then(|| jb::cwd_kind_of(root.as_deref(), dirty)),
        sandbox: match jb::sandbox_of(call.is_program, call.l1) {
            // Not a program: the field says nothing rather than saying it is
            // not a program, which the builder would render as a fact.
            Sandbox::NotAProgram => None,
            s => Some(s),
        },
        // An API call the gate's path cannot make (`p5kln-remote-keeps`):
        // unknown, which the pack reads as keeping nothing.
        remote_keeps: None,
        terminal_tail: None,
    }
}
