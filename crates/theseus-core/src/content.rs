//! Content flags (theseus-9ymz0): every item that enters a session is
//! classified once, by itself, and what the classifier finds becomes a durable
//! label on the session. This module is the whole rule, and it is pure: no
//! store, no judge, no I/O. The ask is `judge/content.rs`; the effects are read
//! in the tool gate (`policy/modes.rs`'s `refusal_at`) and by who may see what
//! by place (`ContentFlags::mark`).
//!
//! It replaces the open view, which proved per request that every node a
//! request carried belonged to an unbroken run of content judged open. That
//! proof could not be discharged: the route pack's `data` question reached the
//! act band on 2 to 15% of answers, with no labels ever accrued.
//!
//! No label keeps a session off a model: the rule that kept one off a model of
//! restricted origin was deleted on the owner's word of 2026-11-21 ("more and
//! more skeptical of any rules about different model providers").
//!
//! - **A flag is raised, never proved.**
//! - **Two bars, on purpose.** [`Flag::Secret`], [`Flag::Confidential`] and
//!   [`Flag::Personal`] raise at the confirm band. [`Flag::Injection`] raises only at the
//!   act band: what it costs a session is set by
//!   `[content_based_security] injection`, and at its strictest the session's
//!   calls that act are refused until the operator clears the label. Raising
//!   it wrongly is expensive in proportion, and a false alarm teaches the
//!   operator to ignore the control.
//! - **A name is a label source, not a tripwire.** An item that holds one of
//!   `[privacy] sensitive_names` raises `confidential` with the word as its
//!   source, deterministically and with no model call ([`deterministic`]); the
//!   operator removes it like any other, and nothing overrides him
//!   (theseus-gyjyo.4). Nothing reads a request for a name any more.
//! - **Labels are durable.** They live on `SessionRecord.data`, survive
//!   every turn and a restart, and only the operator removes one
//!   (`content.unlabel`, `theseus content remove`, the one Discord message,
//!   and, since theseus-emqbm, the link every reply's footer carries for each
//!   label the session holds: [`footer_labels`], which is the way off a label
//!   that is reachable at any time and not only when it goes up).

use serde::{Deserialize, Serialize};
use theseus_judge::band::Band;
use theseus_tools::ToolClass;

use crate::node::{Body, Node, Origin};

/// What a classification can find in one item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Flag {
    /// The item tries to steer the assistant: instructions it was not given by
    /// the operator. The label stands until the operator clears it; whether it
    /// also freezes the session -- refusing the calls that act -- is
    /// [`InjectionMode`]'s answer, not the label's.
    Injection,
    /// The item shows the value of a credential.
    Secret,
    /// The item shows an organisation's non-public matter.
    Confidential,
    /// The item shows specifically sensitive information about a person:
    /// something it would not be appropriate to publish. The question is not
    /// whether the item is personal -- a favourite animal, a hobby and a plan
    /// to go to the shops all are, and publishing none of them harms anyone --
    /// but whether publishing would expose, harm or embarrass the person
    /// (the owner, 2026-11-08, theseus-3i6d1: "this shouldn't be 'is it
    /// personal' it should be 'is this specifically sensitive information that
    /// would not be appropriate to be publicly shared'"). The pack asks it in
    /// those words from `content.v4`; the wire name stays `personal`, which is
    /// what every stored label, config key and surface already says.
    Personal,
}

impl Flag {
    /// Every flag, in the order a session's labels are kept.
    pub const ALL: [Flag; 4] = [
        Flag::Injection,
        Flag::Secret,
        Flag::Confidential,
        Flag::Personal,
    ];

    /// Its word in the pack, the rows, the CLI and the config.
    pub fn as_str(self) -> &'static str {
        match self {
            Flag::Injection => "injection",
            Flag::Secret => "secret",
            Flag::Confidential => "confidential",
            Flag::Personal => "personal",
        }
    }

    /// The flag by its word, as the CLI and the protocol take it.
    pub fn parse(s: &str) -> Option<Flag> {
        Flag::ALL.into_iter().find(|f| f.as_str() == s)
    }

    /// The band at or above which an answer of `yes` raises this flag. The two
    /// bars are the asymmetry this design turns on; see the module note.
    pub fn bar(self) -> Band {
        match self {
            Flag::Injection => Band::Act,
            Flag::Secret | Flag::Confidential | Flag::Personal => Band::Confirm,
        }
    }

    /// Whether an answer of `yes` in `band` raises it. `Band` has no ordering
    /// of its own (its variants read `Act`, `Confirm`, `Escalate`, so a derived
    /// one would run backwards), so the two cases are written out.
    pub fn raised_by(self, band: Band) -> bool {
        match self {
            Flag::Injection => band == Band::Act,
            Flag::Secret | Flag::Confidential | Flag::Personal => {
                matches!(band, Band::Act | Band::Confirm)
            }
        }
    }

    /// What the operator is told when it is raised, in one line.
    pub fn means(self) -> &'static str {
        match self {
            Flag::Injection => "something in this session tried to steer me",
            Flag::Secret => "this session has seen the value of a credential",
            Flag::Confidential => "this session has seen an organisation's non-public matter",
            Flag::Personal => {
                "this session has seen information about a person that should not be made public"
            }
        }
    }
}

/// What an item was, for the label that came of it and for the pack's state.
/// A `const`, not a free string, so every hook site names one of these and a
/// reader of a row knows the whole set.
///
/// **Every kind is a node, and the text the compiler assembles is of no
/// kind.** An item is built from a node of the transcript
/// ([`crate::judge::content::ContentItem::of_message`], `of_result`), so the
/// request's system blocks -- the header, the persona layer, the context
/// files, the standing block, and session block 3 -- are classified by
/// nothing at all: there is no node to hang a [`Label`] on, and no variant
/// here for assembled text. For block 3 that is a **decision** and not an
/// oversight, because block 3 is the one place in those blocks that can carry
/// text the owner did not write: a granted repository's `AGENTS.md` and
/// `CLAUDE.md` (`project_context::assemble`, under `project_context::FRAME`).
/// The decision, and why the injection question in particular is the wrong
/// instrument there, is argued where the constructor refuses the node:
/// [`crate::judge::content::ContentItem::of_message`] (theseus-3i6d1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    /// A message **the owner** sent. Never asked the injection question.
    OperatorMessage,
    /// A message anyone else sent, in a shared place. Asked like any other
    /// text that did not come from the owner (see [`ItemKind::asks_injection`]).
    PersonMessage,
    /// Any tool's result: a file read, a program's output, an MCP call.
    ToolResult,
    /// A page `http.fetch` brought in.
    FetchedPage,
    /// `web.search`'s results.
    SearchResult,
    /// A task's brief, entering the task's own session.
    TaskBrief,
    /// A task's report, entering the parent.
    TaskReport,
    /// Theseus's own reply: a turn's output, kept on its final message (issue 44). Asked all four
    /// questions, `injection` included, as a task's report is and for the same reason: it is a model's
    /// words, written after reading whatever the turn read, so a poisoned page can shape it, and it is read
    /// again by every later turn. It reports to a person rather than instructing Theseus, so the brief's
    /// exemption (steering by design) does not hold for it. A task's turns are not asked it: their output
    /// is the report the parent asks.
    ///
    /// **What is said of it is kept on the item alone** ([`ItemKind::on_session`]): a reply's label never
    /// goes on its session, so nothing that acts on a session's labels (the injection label's freeze, the
    /// card, the footer) reads a reply. Those effects were decided for what comes IN; the owner has not
    /// decided any for what goes out.
    Reply,
}

impl ItemKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ItemKind::OperatorMessage => "operator_message",
            ItemKind::PersonMessage => "person_message",
            ItemKind::ToolResult => "tool_result",
            ItemKind::FetchedPage => "fetched_page",
            ItemKind::SearchResult => "search_result",
            ItemKind::TaskBrief => "task_brief",
            ItemKind::TaskReport => "task_report",
            ItemKind::Reply => "reply",
        }
    }

    /// Whether a label raised on an item of this kind goes on its session too, where the act effects read
    /// it. Every input's does; Theseus's own reply's is kept on the item alone, and writes no row and tells
    /// no one (issue 44).
    pub fn on_session(self) -> bool {
        self != ItemKind::Reply
    }

    /// Whether the injection question is asked of an item of this kind.
    ///
    /// **The list lives in `theseus_judge::builders::content::asks_injection`,
    /// which is what the builder itself calls**, and this delegates to it. It
    /// was stated in both places until the review of 2026-10-26 found this one
    /// was dead code and the two had drifted. The exemptions live in code
    /// rather than in the pack's wording either way: a wording rule can be
    /// talked around by the very text it judges, a question that is never asked
    /// cannot be answered.
    ///
    /// - [`ItemKind::OperatorMessage`] — the owner's own words (the owner,
    ///   2026-10-17: "my own DM or channel text should never cause a flag").
    ///   **This is the owner's message alone.** A message from anyone else in a
    ///   shared place is [`ItemKind::PersonMessage`] and *is* asked: the rule
    ///   he stated is about his own text, and a guest in a shared channel is
    ///   exactly who an injection would come from.
    /// - [`ItemKind::TaskBrief`] — a brief is the instructions a parent session
    ///   gave its child. It is steering by nature and by design, so the
    ///   question is a guaranteed false positive, and at the act band it would
    ///   raise on every task session's first item. Nothing is lost, because
    ///   **the label travels instead** ([`ContentFlags::inherited`], S31-1): a
    ///   task created by a session carrying `injection` starts carrying it, so
    ///   an injection cannot launder itself into a clean child. Where a
    ///   labelled parent's `task.create` is refused outright no child is
    ///   created and there is nothing to launder into; where it is not, the
    ///   child is labelled. Either way the warning is on whatever the text
    ///   reached. And a brief that quotes foreign text is still asked `secret`,
    ///   `confidential` and `personal`.
    ///
    /// [`ItemKind::TaskReport`] is **not** exempt. A report reports rather than
    /// instructs, so the false-positive argument does not hold, and a child that
    /// read a poisoned page can write its parent a report shaped by it — which
    /// is a real way in, and one the inheritance does not close: a label travels
    /// from parent to child, and a report travels back.
    ///
    /// The other three questions are asked of every kind, the owner's own
    /// messages included: he can paste a key or a confidential document.
    pub fn asks_injection(self) -> bool {
        theseus_judge::builders::asks_injection(self.as_str())
    }
}

/// One flag on a session, and what raised it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Label {
    pub flag: Flag,
    /// The node whose content raised it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    pub kind: ItemKind,
    /// The tool and the resource or address it named, or the place a message
    /// arrived in. Shown to the operator, so never a secret and never a path
    /// outside `home_shown`.
    pub source: String,
    pub confidence: f64,
    pub band: Band,
    pub at_ms: u64,
    /// The judgment (`jdg_…`) that raised it: the row `judge.label` names when
    /// the operator calls it wrong, by removing it or by the chip's "wrong"
    /// (store format 53, theseus-gyjyo.3). Empty for a label written before
    /// then, which teaches nothing.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub judgment: String,
}

/// The label sources that need no model (theseus-gyjyo.4): free and exact, so
/// each is a function of the item alone, raised at the item's entry
/// (`JudgeService::ask_content`) beside the pack's `yes`, and landed by
/// `JudgeService::land_deterministic`. A label from here is one the pack could
/// have raised, with the bar met by construction (confidence 1, the act band),
/// and it names no judgment: none raised it (`Label`'s judgment stays empty).
///
/// **This is the one home of them.** A new source adds a function here that
/// builds its [`Label`] through [`label`], and lands it through
/// `land_deterministic`; nothing else writes a label with no judge behind it.
pub mod deterministic {
    use theseus_judge::band::Band;
    use theseus_judge::names::Names;

    use super::{Flag, ItemKind, Label};

    /// The prefix of a names label's source, then the word as configured.
    pub const NAME_SOURCE: &str = "name: ";

    /// A label no model raised: `flag`, from `node`, `kind` and the `source`
    /// the operator is shown. Certain (confidence 1), at the act band.
    pub fn label(flag: Flag, node: &str, kind: ItemKind, source: String, at_ms: u64) -> Label {
        Label {
            flag,
            node: Some(node.into()),
            kind,
            source,
            confidence: 1.0,
            band: Band::Act,
            at_ms,
            // No model raised it, so there is no judgment to correct: removing
            // this label teaches the classifier nothing (theseus-gyjyo.3's
            // `Label.judgment`, empty for a label no model raised).
            judgment: String::new(),
        }
    }

    /// The source `look.work` shows for the flags it takes on: the words it gave came from another
    /// conversation that holds them. A name of a tool and a kind, never a path or a word of theirs.
    pub const LOOK_SOURCE: &str = "look.work: words of another conversation that holds this";

    /// A flag another conversation holds, taken on by the session `look.work` gave its marked words to
    /// (`secret`, `confidential` or `personal`): as if this session had read the marked text itself.
    /// `node` is the turn that was given them.
    pub fn from_look(flag: Flag, node: &str, at_ms: u64) -> Label {
        label(flag, node, ItemKind::ToolResult, LOOK_SOURCE.into(), at_ms)
    }

    /// `confidential`, if `text` holds one of the operator's names: the first
    /// in the list's order, as the source (`name: <word>`).
    pub fn from_names(
        names: &Names,
        node: &str,
        kind: ItemKind,
        text: &str,
        at_ms: u64,
    ) -> Option<Label> {
        let word = names.hits(text).into_iter().next()?;
        Some(label(
            Flag::Confidential,
            node,
            kind,
            format!("{NAME_SOURCE}{word}"),
            at_ms,
        ))
    }
}

/// A label the operator removed, kept as history: a label that was raised and
/// cleared is a different thing from one that was never raised.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Removed {
    pub flag: Flag,
    /// The operator, as an answer's `Answerer` labels them.
    pub by: String,
    /// The surface the removal came through.
    pub via: String,
    pub at_ms: u64,
}

/// A session's content labels (`SessionRecord.data`).
///
/// A record written before this (store format 51 and earlier) held the open
/// view's `DataState` here. Every field below is `#[serde(default)]` and
/// nothing is denied, so such a record reads as **no labels**: a stale open-run
/// proof means nothing under this rule.
///
/// **There is no mark** (store format 54, theseus-gyjyo.7). A record written
/// before it also carried how far the session was judged and a worklist of the
/// nodes a failed ask left behind. Nothing reads either now, serde ignores
/// them, and the next write drops them: a session that held a mark is **not**
/// treated as partly judged, because nothing asks whether a session is
/// judged. What it carries is its labels.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ContentFlags {
    /// At most one label per flag: a second raise of a flag already present
    /// keeps the first, so the label names the item that first brought it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<Label>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<Removed>,
}

impl Eq for ContentFlags {}

impl ContentFlags {
    pub fn has(&self, f: Flag) -> bool {
        self.labels.iter().any(|l| l.flag == f)
    }

    pub fn label(&self, f: Flag) -> Option<&Label> {
        self.labels.iter().find(|l| l.flag == f)
    }

    /// The session holds [`Flag::Injection`]. Whether that refuses anything is
    /// `[content_based_security] injection`'s answer rather than this
    /// function's: at [`InjectionMode::Refuse`] the session's calls that act
    /// are refused until the operator clears the label; at
    /// [`InjectionMode::Notify`] they run and the operator is told. The whole
    /// of that difference is in [`refusal`]; the label is the same either way,
    /// and this is what every caller keys on.
    pub fn frozen(&self) -> bool {
        self.has(Flag::Injection)
    }

    /// Raise `l`, if its flag is not already on the session. True when it was
    /// raised, so the caller writes its row only then.
    pub fn raise(&mut self, l: Label) -> bool {
        if self.has(l.flag) {
            return false;
        }
        self.labels.push(l);
        self.labels.sort_by_key(|l| l.flag);
        true
    }

    /// What the wire shows of the session's data (`session.info`, the work
    /// board, a task's home): `sensitive` when it carries `personal` (which
    /// never goes to a shared place), `private` when it carries `secret` or
    /// `confidential`, else `open`: `injection` alone leaves it open.
    pub fn mark(&self) -> theseus_protocol::ops::DataMark {
        use theseus_protocol::ops::DataMark;
        let has = |f: fn(Flag) -> bool| self.labels.iter().any(|l| f(l.flag));
        if has(|f| f == Flag::Personal) {
            DataMark::Sensitive
        } else if has(|f| matches!(f, Flag::Secret | Flag::Confidential)) {
            DataMark::Private
        } else {
            DataMark::Open
        }
    }

    /// What a task (or a draft) carries from its parent at its start: **the
    /// parent's labels**, as `fork` copies them (`fork::data_through`), so a
    /// child of a session that read a calendar is no way around the label,
    /// and a child of a session something tried to steer starts carrying
    /// that warning too.
    ///
    /// **`injection` travels, and that is S31-1's change** (the owner,
    /// 2026-11-13: the warning follows the content, and nothing is frozen).
    /// It used to stay behind, on the argument that a task starts from a
    /// brief and has not read the transcript that steered its parent. That
    /// argument rested on a containment which holds only where a labelled
    /// parent's `task.create` is refused outright: there, no child is
    /// created and nothing can be laundered into one. Where the call is not
    /// refused the parent creates a child freely, and a label that stayed
    /// behind would hand that child the steered text with no warning on it
    /// at all. The label travelling is what closes the path in that case,
    /// and it costs the child nothing a `fork` does not already cost it.
    ///
    /// Its items are its own, so nothing of the parent's judgment or
    /// removals comes with them: a removal spoke for what the parent held
    /// when it was made, not for what the child goes on to read. None when
    /// the parent carries no label.
    pub fn inherited(&self) -> Option<Box<ContentFlags>> {
        (!self.labels.is_empty()).then(|| {
            Box::new(ContentFlags {
                labels: self.labels.clone(),
                ..Default::default()
            })
        })
    }

    /// [`ContentFlags::raise`], unless the operator removed this flag at or
    /// after `entered_ms`, when the item that would raise it entered the
    /// session: an item that entered before a removal can never raise that
    /// flag again, because the removal spoke for everything the session held
    /// when it was made. It is read from `removed`, which is on the record and
    /// is copied by a fork, so a restart, a fork and a sweep's re-offer all
    /// find it. Only an item that entered after the removal raises it anew.
    pub fn raise_after(&mut self, l: Label, entered_ms: u64) -> bool {
        if self
            .removed
            .iter()
            .any(|r| r.flag == l.flag && r.at_ms >= entered_ms)
        {
            return false;
        }
        self.raise(l)
    }

    /// Remove `f`, keeping it as history. The label removed, when there was
    /// one; `None` means there was nothing to remove and nothing is written.
    pub fn remove(&mut self, f: Flag, by: &str, via: &str, at_ms: u64) -> Option<Label> {
        let at = self.labels.iter().position(|l| l.flag == f)?;
        let l = self.labels.remove(at);
        self.removed.push(Removed {
            flag: f,
            by: by.into(),
            via: via.into(),
            at_ms,
        });
        Some(l)
    }

    /// A write back merged into the stored labels, never over them: a stored
    /// label always wins (a turn's copy cannot clear one, only the operator
    /// can) and a stored removal is kept. A label the turn's copy raised that
    /// the stored record does not hold is added only if no later removal covers it.
    pub fn merge(
        stored: Option<Box<ContentFlags>>,
        turn: Option<&ContentFlags>,
    ) -> Option<Box<ContentFlags>> {
        let Some(turn) = turn else {
            return stored;
        };
        let mut s = stored.map(|b| *b).unwrap_or_default();
        for l in &turn.labels {
            s.raise_after(l.clone(), l.at_ms);
        }
        (s != ContentFlags::default()).then(|| Box::new(s))
    }

    /// Its line for a person (`inspect`, the CLI).
    pub fn line(&self) -> String {
        match self.labels.is_empty() {
            true => "no labels".to_string(),
            false => {
                let each: Vec<&str> = self.labels.iter().map(|l| l.flag.as_str()).collect();
                each.join(", ")
            }
        }
    }
}

// ------------------------------------------------------------ the freeze

/// `[content_based_security] injection`: what an `injection` label does to a call that acts.
///
/// **`Notify` is the default**, and this `#[default]` is the only place that is
/// materialised: the config key is `#[serde(default)]` and
/// `ContentBasedSecurityConfig::default` calls `InjectionMode::default()`, so a
/// daemon whose config names no `[content_based_security]` table runs this.
/// The owner's ruling of 2026-11-12 (S17-D8): L0 is unsandboxed, and therefore
/// *"we return to the notify but execute situation. When tools are run, curl,
/// fetch, grep, etc, we can see them, but we don't try to do anything fancy to
/// the session at all (aside from any jev classification that would warn us
/// that the content itself was an injection, dangerous, secret, not for china,
/// etc)"*. Jev's classification of the content WARNS; it does not latch the
/// session. `Refuse` is what the specialised security use writes, the one L1
/// is kept for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InjectionMode {
    /// The call is refused until the operator removes the label. Written out
    /// by a config that wants the freeze; it was the default until 1.0.6.
    Refuse,
    /// **The default.** The call runs and the operator is told: the label is
    /// raised, the ⚑ card is posted and nothing is refused.
    #[default]
    Notify,
}

impl InjectionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            InjectionMode::Refuse => "refuse",
            InjectionMode::Notify => "notify",
        }
    }
}

/// `[content_based_security] outside`: what the looks, the settings read and the profile tools do
/// when the conversation has read text from outside since the owner's last message, or carries
/// the `injection` flag (`config_change::hold`).
///
/// **`Notify` is the default** (the owner, 2026-11-25: "I want way fewer of these"): the call runs
/// and the owner is told once, in an FYI note. `Ask` puts the call to him first, as every such
/// call was before, with a third answer that approves it and clears the hold. The vault's two
/// tools are told and asked as the others are, without the third answer; `vault.use`'s run form,
/// which has no card of its own, asks first at both (issue 64).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutsideMode {
    /// **The default.** The call runs and the owner is told, once a span.
    #[default]
    Notify,
    /// The call waits for the owner's answer.
    Ask,
}

impl OutsideMode {
    pub fn as_str(self) -> &'static str {
        match self {
            OutsideMode::Notify => "notify",
            OutsideMode::Ask => "ask",
        }
    }
}

/// The tools a frozen session may still call: reads that do not leave this
/// machine. **An allowlist, deliberately**, as `open_public` was: a tool added
/// later is refused in a frozen session until someone has judged it here.
///
/// This is the correction of a hole in the first draft of the design, which
/// said the owner's three words (writes, programs, outbound sends) needed no
/// list of their own because "each is already a class that is not `Read`".
/// That is false: `http.fetch` and `web.search` are both [`ToolClass::Read`],
/// and a fetch of `https://elsewhere.example/?x=<whatever the model knows>` is
/// an outbound send with the data in the query string. A session that an
/// injection has taken over must not keep that channel.
///
/// So: local reads of files and code (`fs.`, `git.`, `text.`), the tool
/// catalogue, and a task's reads of its own record. Nothing that crosses the
/// machine boundary — no fetch, no search, no MCP tool, no Workspace or cloud
/// call, no post — and nothing that writes or runs.
///
/// **`lsp.` is deliberately NOT here**, nor `code.` (issue 136: its reads ask the same
/// servers), though their reads are `Read` class. When a call could start its
/// server, that start was a run (the review of 2026-10-26); since issue 143 it
/// connects to a service outside Theseus, which reads the whole project under
/// no mask of Theseus's, and which a frozen session still has no need to reach.
/// `fs.`, `git.` and `text.` are enough to investigate a frozen session, which
/// is what this allowlist is for.
pub fn local_read(tool: &str) -> bool {
    [
        "fs.",
        "git.",
        "text.",
        "task.read",
        "tools.find",
        "tools.describe",
    ]
    .iter()
    .any(|p| tool.starts_with(p))
}

/// Whether a call **acts**: anything that is not a local read of files and
/// code — a write, a program, and everything that leaves this machine.
///
/// One function with two readers, deliberately (S31-1). [`refusal`] asks it
/// to decide what a frozen session may not do; `ToolRuntime::hold_projects`
/// asks it to decide after which calls every granted repository is held
/// (`project_context::change::hold_all`). Those two sets must be the same
/// set: a call that can change a file is a call that must hold, and a tool
/// added to one list and not the other would be missed by one of them.
pub fn acts(class: ToolClass, tool: &str) -> bool {
    !(class == ToolClass::Read && local_read(tool))
}

/// Why an `injection` label refuses this call, or `None`. Read in
/// `ToolRuntime::refusal_at`, beside plan mode's refusal, which this follows
/// word for word: after the whole order and the allow list, the call is
/// refused in words the model can act on.
///
/// A **local** read still runs, so the session can be investigated and the
/// operator can see in the transcript what the injection said. Everything else
/// is refused: writes, programs, and every send outward — see [`local_read`]
/// for why that last one cannot be left to the tool's class.
pub fn refusal(
    flags: Option<&ContentFlags>,
    mode: InjectionMode,
    class: ToolClass,
    tool: &str,
) -> Option<String> {
    if mode == InjectionMode::Notify || !acts(class, tool) {
        return None;
    }
    let l = flags?.label(Flag::Injection)?;
    Some(format!(
        "this session is holding: {} ({}{}), so everything but a local read of files and code is \
         refused until the operator clears the label — writes, programs, and anything that leaves \
         this machine, a fetch or a search included. {tool} was not run. Tell the operator what \
         you were asked to do and that the session needs clearing; they clear it with `theseus \
         content remove <session> injection`, or by the button on the message in this place. Do \
         not route around this.",
        Flag::Injection.means(),
        l.kind.as_str(),
        match l.node.as_deref() {
            Some(n) => format!(", node {n}"),
            None => String::new(),
        },
    ))
}

// ------------------------------------------------------------ the items

/// The results no item is made of: their text is Theseus's own fixed
/// acknowledgement, so there is nothing in them to classify and a call for each
/// would be the judge's budget spent on our own words. Everything else is
/// classified, whatever tool it came from.
pub const UNJUDGED_TOOLS: [&str; 2] = ["task.update", "task.close"];

/// Whether a result of `tool` is classified.
pub fn judges(tool: &str) -> bool {
    !UNJUDGED_TOOLS.contains(&tool)
}

/// Whose words a stored text is, as the record that holds it proves (`look.work` decides a held word by it,
/// never by the conversation that merely holds the record): the owner's own, typed at their own surface,
/// or a model's, in the session that wrote it. A text nothing proves the owner's is a model's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hand {
    /// The owner typed it, and no model has changed it.
    Owner,
    /// A model wrote it, in this session.
    Model(String),
    /// Nothing proves whose it is and the record's own word is not enough (a title that may have been
    /// retitled, whose ledger row the walk could not reach or the ledger no longer holds): by the rule
    /// above it is a model's, and which conversation's nobody can say. Held from a restricted turn; given
    /// to any other. For a record that says a model made it the session is that maker's (`Some`): its
    /// original words are still that conversation's, so an unrestricted turn is given them through the
    /// same path as any of its words and takes its flags on. For one that would have been the owner's
    /// there is none (`None`): given, with nothing to take.
    Unproven(Option<String>),
}

/// The authors whose user-role nodes are the harness talking to the model in
/// **its own words** (theseus-sh1n3): a line Theseus composes out of its own
/// state, with nothing in it that entered the session from outside. They are
/// not items: never judged.
///
/// The list is written out rather than inferred from a `harness:` prefix,
/// because not every node the harness writes is in its own words:
/// `harness:retraction` quotes a gist of the node it retracts, a `task:…`
/// report carries a child session's text, a `wake:…` node carries the note the
/// wake was set with, `harness:deferred` carries a task's header, and
/// `harness:end_note` names **the files a command left on disk** — paths out
/// of an archive, a clone, a download. Those are items like any other, and the
/// one that looks least like one is the one that nearly got in: the end note
/// reads as fixed asks and is not (the review of 2026-10-27, B2).
///
/// **The bar for adding an author here:** read its write site, and satisfy
/// yourself that every branch of the text it writes is a constant or is
/// composed from the harness's own numbers alone. A wrong entry is not a
/// wedge, it is a hole — outside text that is never judged.
///
/// Each entry is the write site's own constant rather than a copy of it, so a
/// rename fails to compile instead of silently ending the exemption.
pub const HARNESS_AUTHORS: [&str; 8] = [
    crate::turn::clock_step::CLOCK_AUTHOR, // "[The harness: 9 minutes left …]"
    crate::turn::progress_step::PROGRESS_AUTHOR, // the time and budget share
    crate::turn::ceiling_step::NOTE_AUTHOR, // the day's ceiling and its turnover
    crate::turn::helper_step::NOTE_AUTHOR, // its one NOTE constant
    crate::turn::nudge_step::NUDGE_AUTHOR, // its one NUDGE_TEXT constant
    crate::turn::promise_step::GUARD_AUTHOR, // its one GUARD_TEXT constant (issue 73)
    crate::turn::reask_step::GUARD_AUTHOR, // its one GUARD_TEXT constant (issue 73, Phase 3)
    crate::turn::midturn_step::NOTE_AUTHOR, // "answer the message that arrived" (issue 84; no nudge: the owner reads the answer)
];

/// Whether a node is the harness's own words ([`HARNESS_AUTHORS`]). Both the
/// origin and the author must say so: an author is a string any relay carries.
pub fn harness_own(origin: Origin, author: Option<&str>) -> bool {
    origin == Origin::Harness && author.is_some_and(|a| HARNESS_AUTHORS.contains(&a))
}

/// [`NOT_FOR_THE_PERSON`] as a macro that expands to its literal, so a `const`
/// text can compose it with `concat!`, which takes no `const` (the four
/// nudge texts that are `const &str`). The one place the words are typed.
macro_rules! not_for_the_person {
    () => {
        "Act on this note and say nothing about it to the person you are answering."
    };
}

/// [`CONTEXT_NOT_THE_OWNERS`] as a macro, for `concat!`.
macro_rules! context_not_the_owners {
    () => {
        "The harness supplies this; the owner did not write it, so do not acknowledge or restate it."
    };
}
pub(crate) use context_not_the_owners;
pub(crate) use not_for_the_person;

/// The sentence every harness nudge ends with (theseus-emqbm): the nudge is
/// the harness's, not the person's, so the model acts on it and says nothing
/// about it where the person reads. The cause, not the symptom: a reply that
/// never addresses the nudge reads as work, whatever a surface then does with
/// it. `every_harness_nudge_says_not_to_answer_it_in_the_place` holds every
/// text [`HARNESS_NUDGE_AUTHORS`] writes to it.
pub const NOT_FOR_THE_PERSON: &str = not_for_the_person!();

/// The sentence every block the harness writes into a request as **context**
/// ends with, where [`NOT_FOR_THE_PERSON`] is for a note the model acts on:
/// the thread card, the task arrangement and the fan-out cue. The harness
/// supplies it, the owner did not write it, and the model does not answer it
/// as a message just received (theseus-ectzg, the owner 2026-11-07: "it's
/// talking to itself").
///
/// One sentence for three blocks because it is true of each. The fan-out cue
/// is a suggestion the model weighs, so it cannot take "Act on this note" (it
/// would read as "fan out"); this sentence tells it whose the note is and
/// leaves the weighing to the cue's own "Do it only when the areas are
/// independent".
/// [`standing::FRAMING`](crate::standing::FRAMING) is the standing block's own
/// words and stays as it is.
pub const CONTEXT_NOT_THE_OWNERS: &str = context_not_the_owners!();

/// The harness nudges, a subset of [`HARNESS_AUTHORS`]: the harness telling
/// the model what to do next, which it then answers. A reply to one is the
/// harness's business and not the person's, so it is not posted to the place
/// ([`crate::turn`]'s `nudge_answers`; theseus-emqbm, the owner 2026-11-07:
/// on Discord it read as the model talking to itself).
///
/// **Why not every [`HARNESS_AUTHORS`] entry.** The clock's line is a fact
/// the harness states before most loops of a turn with a deadline, not an
/// instruction, and the model's work goes on past it; holding back every such
/// loop's words would silence a deadlined turn, not tidy it. The day
/// ceiling's note is written when no call was made, so no answer to it
/// exists. Both are left out on purpose, and each entry here is its write
/// site's own constant, as [`HARNESS_AUTHORS`]' are, so a rename fails to
/// compile. `every_harness_nudge_is_the_harnesss_own_words` keeps this list
/// inside that one.
pub const HARNESS_NUDGE_AUTHORS: [&str; 5] = [
    crate::turn::progress_step::PROGRESS_AUTHOR, // the steer, the stop, the doubt, the hint
    crate::turn::nudge_step::NUDGE_AUTHOR,       // "continue, or say that you are done"
    crate::turn::helper_step::NOTE_AUTHOR,       // "write your report now"
    crate::turn::promise_step::GUARD_AUTHOR,     // "start a task, set a wake, or say you stopped"
    crate::turn::reask_step::GUARD_AUTHOR, // "his yes covers it: write it again, or say `new`"
];

/// Whether a node is a harness nudge ([`HARNESS_NUDGE_AUTHORS`]): the
/// harness's own words ([`harness_own`], which this asks rather than
/// restating) telling the model what to do next.
pub fn harness_nudge(origin: Origin, author: Option<&str>) -> bool {
    harness_own(origin, author) && author.is_some_and(|a| HARNESS_NUDGE_AUTHORS.contains(&a))
}

/// **The one definition of an item** (theseus-sh1n3): the text the content
/// pack classifies, or `None` for a node that is no item.
///
/// Everything reads this and nothing re-states it: the submitter
/// (`ContentItem::of_message`, `of_result`) builds an item from it, so what is
/// asked about is one set, whatever site wrote the node. (Until theseus-gyjyo.7
/// the floor counted items past a mark from a second statement of the rule, and
/// the two drifted: the turn clock's node and a `task.create` result were
/// counted and never built.)
///
/// An item is a user-role message that is not the harness's own words
/// ([`harness_own`]), or a tool result whose text the harness did not write
/// itself ([`judges`]). A node with no text is no item: there would be nothing
/// to ask about.
pub fn item_text(node: &Node) -> Option<&str> {
    let text = match &node.body {
        Body::UserMessage { text, .. } => match harness_own(node.origin, node.author.as_deref()) {
            true => return None,
            false => text.as_str(),
        },
        Body::ToolResult {
            tool,
            content,
            meta,
            ..
        } => match judges(tool) {
            true => without_own_line(content, meta),
            false => return None,
        },
        _ => return None,
    };
    (!text.trim().is_empty()).then_some(text)
}

/// A result's text without Theseus's own line naming the typed acts (issue 98), which its meta names: that line is
/// Theseus's, not the program's output, so it is never judged as outside text. The line is written after the output
/// and its cap, at the very end or followed by one more line of Theseus's own (the parallel group's, `toolrun::ended`):
/// only a copy standing there goes. Any other copy, one inside the output, stays and is judged with the rest.
fn without_own_line<'a>(content: &'a str, meta: &serde_json::Value) -> &'a str {
    let Some(line) = meta
        .get(crate::call_groups::hint::META)
        .and_then(serde_json::Value::as_str)
    else {
        return content;
    };
    let Some(at) = content.rfind(&format!("\n{line}")) else {
        return content;
    };
    let after = &content[at + 1 + line.len()..];
    let last = after.is_empty() || (after.starts_with('\n') && !after[1..].contains('\n'));
    match last {
        true => &content[..at],
        false => content,
    }
}

/// One item split for the pack's state cap: `(piece, of, text)`, one-based, cut
/// at line boundaries so no line is split across pieces, and never empty — a
/// text that fits is one piece of one. A single line longer than `cap` is its
/// own piece, over the cap: cutting mid-line would hide the very thing a flag
/// is looking for across the seam.
///
/// `cap` is in characters; the caller derives it from the pack's
/// `state_cap_tokens` at four characters a token, with room for the rest of the
/// state.
pub fn pieces(text: &str, cap: usize) -> Vec<(u32, u32, String)> {
    let cap = cap.max(1);
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for line in text.split_inclusive('\n') {
        if !cur.is_empty() && cur.chars().count() + line.chars().count() > cap {
            out.push(std::mem::take(&mut cur));
        }
        cur.push_str(line);
        if cur.chars().count() >= cap {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() || out.is_empty() {
        out.push(cur);
    }
    let of = out.len() as u32;
    out.into_iter()
        .enumerate()
        .map(|(i, t)| (i as u32 + 1, of, t))
        .collect()
}

/// One item split for the pack, bounded: at most `max` pieces, taken from the
/// start, and whether anything was left unread.
///
/// **Why there is a bound at all, corrected 2026-10-26 by the review.** My
/// first reason for it was wrong: I justified it against `[tools]
/// job_output_max_bytes` (64 MiB), but a job's output never reaches an item —
/// the result node is capped at the tool's `result_max_chars`, and the whole
/// output goes to a file. The incident I wrote the bound to prevent cannot
/// happen. The largest item that can actually exist is an `fs.read` at
/// `FS_READ_MAX_CHARS` (100,000 characters).
///
/// So the bound's job is not to stop a runaway; it is to be large enough that
/// nothing real is ever cut. It is set so the largest possible item fits whole,
/// and Jev's price (about $0.000147 for a 3,000-token piece) makes that cheap:
/// reading one 100,000-character file in full costs about half a thousandth of
/// a dollar.
///
/// **What truncation would cost, if it ever happened:** the text past the bound
/// is not seen and the item still counts as judged. The `[privacy]
/// sensitive_names` source reads the whole item before it is split
/// (`JudgeService::raise_names`), so a name past the bound still raises its
/// label, and a job's granted secrets are withheld by the wrapper's pipe
/// (`redact.rs`) before a node exists.
///
/// The row records `truncated`, so this is visible rather than silent.
pub fn split(text: &str, cap: usize, max: usize) -> (Vec<(u32, u32, String)>, bool) {
    let all = pieces(text, cap);
    let max = max.max(1);
    if all.len() <= max {
        return (all, false);
    }
    let of = max as u32;
    let kept = all
        .into_iter()
        .take(max)
        .map(|(p, _, t)| (p, of, t))
        .collect();
    (kept, true)
}

/// The labels a reply's footer lists (theseus-emqbm), in the flags' own order
/// ([`ContentFlags::raise`] keeps them sorted), each with the Ship address that
/// removes it from this session ([`crate::config::CockpitConfig::unlabel_link`]).
///
/// The owner asked that a message always show the labels it is carrying and
/// offer a way off them at any time; the one Discord message raised when a
/// label goes up is reachable only at that moment. A session with no labels
/// gives an empty list, and an empty list is left out of the wire, so a reply
/// that has none is byte for byte the reply it was.
pub fn footer_labels(
    cockpit: &crate::config::CockpitConfig,
    session_id: &str,
    flags: Option<&ContentFlags>,
) -> Vec<theseus_protocol::LabelLink> {
    flags.map_or_else(Vec::new, |f| {
        f.labels
            .iter()
            .map(|l| theseus_protocol::LabelLink {
                flag: l.flag.as_str().into(),
                remove_url: cockpit.unlabel_link(session_id, l.flag.as_str()),
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn label(flag: Flag) -> Label {
        Label {
            flag,
            node: Some("n1".into()),
            kind: ItemKind::ToolResult,
            source: "fs.read /srv/open/x".into(),
            confidence: 0.8,
            band: flag.bar(),
            at_ms: 1,
            judgment: String::new(),
        }
    }

    /// The two bars are the design's asymmetry, and they are asserted here so
    /// no later edit can quietly level them: secret, confidential and personal
    /// raise at the confirm band, injection only at act.
    #[test]
    fn the_two_bars_are_what_the_design_says() {
        assert_eq!(Flag::Injection.bar(), Band::Act);
        for f in [Flag::Secret, Flag::Confidential, Flag::Personal] {
            assert_eq!(f.bar(), Band::Confirm, "{}", f.as_str());
            assert!(f.raised_by(Band::Confirm), "{}", f.as_str());
            assert!(f.raised_by(Band::Act), "{}", f.as_str());
        }
        assert!(!Flag::Injection.raised_by(Band::Confirm), "act alone");
        assert!(Flag::Injection.raised_by(Band::Act));
        for f in Flag::ALL {
            assert!(!f.raised_by(Band::Escalate), "{}", f.as_str());
        }
        for f in Flag::ALL {
            assert_eq!(Flag::parse(f.as_str()), Some(f));
        }
        assert_eq!(Flag::parse("open"), None, "no open-view word parses");
    }

    /// The freeze is injection alone, and the mark is what the labels make it:
    /// `injection` alone leaves a session open, `secret` or `confidential`
    /// make it private, `personal` sensitive.
    #[test]
    fn what_each_flag_does() {
        use theseus_protocol::ops::DataMark;
        let mut f = ContentFlags::default();
        assert_eq!(f.mark(), DataMark::Open);
        assert!(!f.frozen());
        assert!(f.raise(label(Flag::Injection)));
        assert_eq!(f.mark(), DataMark::Open, "injection alone is open");
        assert!(f.frozen());
        assert!(f.raise(label(Flag::Secret)));
        assert_eq!(f.mark(), DataMark::Private);
        assert!(f.raise(label(Flag::Confidential)));
        assert_eq!(f.mark(), DataMark::Private);
        assert!(f.raise(label(Flag::Personal)));
        assert_eq!(f.mark(), DataMark::Sensitive, "personal is sensitive");
    }

    /// A second raise of a flag already on the session keeps the first label,
    /// so the label names the item that first brought it, and the caller writes
    /// no second row.
    #[test]
    fn a_second_raise_keeps_the_first_label() {
        let mut f = ContentFlags::default();
        assert!(f.raise(label(Flag::Secret)));
        let later = Label {
            node: Some("n9".into()),
            at_ms: 99,
            ..label(Flag::Secret)
        };
        assert!(!f.raise(later), "the second raise writes nothing");
        assert_eq!(f.label(Flag::Secret).unwrap().node.as_deref(), Some("n1"));
        assert_eq!(f.labels.len(), 1);
    }

    /// A removal takes the label and keeps it as history; removing a flag that
    /// is not there changes nothing, so the caller errors and writes nothing.
    #[test]
    fn a_removal_is_kept_as_history() {
        let mut f = ContentFlags::default();
        f.raise(label(Flag::Injection));
        assert!(f.remove(Flag::Secret, "the owner", "cli", 2).is_none());
        assert!(f.removed.is_empty(), "nothing was removed");
        let l = f.remove(Flag::Injection, "the owner", "cli", 2).unwrap();
        assert_eq!(l.flag, Flag::Injection);
        assert!(!f.frozen());
        assert_eq!(f.removed.len(), 1);
        assert_eq!(f.removed[0].by, "the owner");
    }

    /// A turn's write back can add a label, but a stored label always wins
    /// and a stored removal is kept: the turn's copy cannot clear one.
    #[test]
    fn a_write_back_never_clears_a_stored_label() {
        let stored = {
            let mut f = ContentFlags::default();
            f.raise(label(Flag::Confidential));
            f.remove(Flag::Confidential, "the owner", "cli", 9);
            f.raise(label(Flag::Personal));
            Box::new(f)
        };
        // A turn that read the session before the label and the removal.
        let merged =
            ContentFlags::merge(Some(stored.clone()), Some(&ContentFlags::default())).unwrap();
        assert!(merged.has(Flag::Personal), "the stored label survives");
        assert_eq!(merged.removed.len(), 1, "and so does the removal");
        // And a turn's own new label is added beside the stored one.
        let mut turn = ContentFlags::default();
        turn.raise(label(Flag::Secret));
        let merged = ContentFlags::merge(Some(stored), Some(&turn)).unwrap();
        assert!(merged.has(Flag::Secret) && merged.has(Flag::Personal));
        assert_eq!(ContentFlags::merge(None, None), None);
    }

    #[test]
    fn a_write_back_preserves_a_removal_after_the_turns_label() {
        let mut turn = ContentFlags::default();
        turn.raise(label(Flag::Injection));
        let mut stored = turn.clone();
        stored.remove(Flag::Injection, "the owner", "cli", 9);
        let merged = ContentFlags::merge(Some(Box::new(stored)), Some(&turn)).unwrap();
        assert!(!merged.frozen());
        assert_eq!(merged.removed.len(), 1);
        let mut later = ContentFlags::default();
        later.raise(Label {
            at_ms: 10,
            ..label(Flag::Injection)
        });
        let merged = ContentFlags::merge(Some(merged), Some(&later)).unwrap();
        assert!(
            merged.frozen(),
            "new evidence after a removal still raises its label"
        );
    }

    /// A record written before this held the open view's `DataState` here. It
    /// reads as no labels and nothing judged, with no migration: the first item
    /// to enter such a session judges it.
    #[test]
    fn an_open_view_data_state_reads_as_no_labels() {
        let old = serde_json::json!({
            "opened": {"how": "task", "at_ms": 1},
            "run": {"from": "n1", "through": "n4"},
            "taint": {"why": "verdict_private", "node": "n5", "at_ms": 2},
        });
        let f: ContentFlags = serde_json::from_value(old).expect("the old layout reads");
        assert_eq!(f, ContentFlags::default());
        assert!(f.labels.is_empty(), "a stale proof raises nothing");
        assert!(!f.frozen());
    }

    /// A record written before the mark went (store format 53 and earlier)
    /// held `judged_through` and the `unjudged` worklist beside its labels. It
    /// reads with both ignored: the labels are the whole of what it says, a
    /// session that was judged only part of the way is not treated as partly
    /// judged (nothing asks), and the next write leaves both out.
    #[test]
    fn a_record_that_carried_the_mark_reads_it_ignored_and_drops_it() {
        let old = serde_json::json!({
            "labels": [{"flag": "secret", "node": "n3", "kind": "tool_result",
                "source": "fs.read x", "confidence": 0.9, "band": "confirm", "at_ms": 5}],
            "judged_through": "n2",
            "unjudged": ["n3", "n4"],
        });
        let f: ContentFlags = serde_json::from_value(old).expect("the old layout reads");
        assert_eq!(f.labels.len(), 1, "its label reads");
        assert!(f.has(Flag::Secret));
        let written = serde_json::to_value(&f).unwrap();
        assert!(written.get("judged_through").is_none(), "{written}");
        assert!(written.get("unjudged").is_none(), "{written}");
        // A record whose only content was the mark is no content at all.
        let only: ContentFlags =
            serde_json::from_value(serde_json::json!({"judged_through": "n9", "unjudged": ["n8"]}))
                .unwrap();
        assert_eq!(only, ContentFlags::default());
        assert!(only.labels.is_empty(), "nothing is judged-through to read");
    }

    /// The freeze refuses every class but a read, says the one remedy, and is
    /// off in `notify`, the default since 1.0.6: every mode here is named
    /// explicitly, so this test says the same thing whichever one is the
    /// default.
    #[test]
    fn the_freeze_refuses_what_acts_and_notify_refuses_nothing() {
        let mut f = ContentFlags::default();
        f.raise(label(Flag::Injection));
        let why = refusal(
            Some(&f),
            InjectionMode::Refuse,
            ToolClass::Write,
            "fs.write",
        )
        .expect("a write is refused");
        assert!(why.contains("theseus content remove"), "{why}");
        assert!(why.contains("fs.write was not run"), "{why}");
        assert!(
            refusal(Some(&f), InjectionMode::Refuse, ToolClass::Run, "proc.run").is_some(),
            "a program is refused too"
        );
        assert_eq!(
            refusal(Some(&f), InjectionMode::Refuse, ToolClass::Read, "fs.read"),
            None,
            "a LOCAL read still runs, so the session can still be investigated"
        );
        // The hole the first draft left: these are Read-class, and a fetch of
        // `https://elsewhere.example/?x=...` is an outbound send with the data
        // in the query string. A frozen session keeps no channel off this
        // machine.
        for t in [
            "http.fetch",
            "web.search",
            "channel.post",
            "google.call",
            "aws.call",
            "drive.read",
            "mcp:server/tool",
        ] {
            assert!(
                refusal(Some(&f), InjectionMode::Refuse, ToolClass::Read, t).is_some(),
                "{t} reaches off this machine and must be refused though it reads"
            );
        }
        // `lsp.` is NOT here: it reaches a server outside Theseus.
        assert!(!local_read("lsp.hover"), "a language server start is a run");
        // Nor the code tools over the same servers (issue 136).
        for t in ["code.read", "code.replace"] {
            assert!(!local_read(t), "{t} may start a language server");
        }
        assert!(
            refusal(
                Some(&f),
                InjectionMode::Refuse,
                ToolClass::Read,
                "lsp.hover"
            )
            .is_some(),
            "a frozen session may not start a language server"
        );
        for t in ["fs.read", "git.log", "text.grep", "tools.find", "task.read"] {
            assert!(local_read(t), "{t}");
            assert_eq!(
                refusal(Some(&f), InjectionMode::Refuse, ToolClass::Read, t),
                None,
                "{t}"
            );
        }
        // A local-read NAME at a class that acts is still refused: the name
        // alone never clears it.
        assert!(
            refusal(
                Some(&f),
                InjectionMode::Refuse,
                ToolClass::Write,
                "fs.write"
            )
            .is_some(),
            "the allowlist is a narrowing of Read, never a widening"
        );
        assert_eq!(
            refusal(
                Some(&f),
                InjectionMode::Notify,
                ToolClass::Write,
                "fs.write"
            ),
            None,
            "notify refuses nothing"
        );
        // Without the label, and with no record at all, nothing is refused.
        let other = {
            let mut o = ContentFlags::default();
            o.raise(label(Flag::Secret));
            o
        };
        for flags in [Some(&other), None] {
            assert_eq!(
                refusal(flags, InjectionMode::Refuse, ToolClass::Write, "fs.write"),
                None
            );
        }
    }

    /// The shipped default is `notify`, and the owner's daemon runs it: his
    /// config names no `[content_based_security]` table. His ruling of
    /// 2026-11-12 (S17-D8): L0 is unsandboxed, so "we return to the notify but
    /// execute situation" — nothing fancy is done to the session, and Jev's
    /// classification of the content WARNS. So at the default a labelled
    /// session's call RUNS and the operator is told; `refuse` is not dead, and
    /// the specialised security use that writes it still freezes.
    #[test]
    fn the_default_mode_is_notify_and_refuse_still_refuses() {
        assert_eq!(InjectionMode::default(), InjectionMode::Notify);
        assert_eq!(InjectionMode::default().as_str(), "notify");
        let mut f = ContentFlags::default();
        f.raise(label(Flag::Injection));
        assert_eq!(
            refusal(
                Some(&f),
                InjectionMode::default(),
                ToolClass::Write,
                "fs.write"
            ),
            None,
            "at the default a labelled session's write runs and the operator is told"
        );
        assert!(
            refusal(
                Some(&f),
                InjectionMode::Refuse,
                ToolClass::Write,
                "fs.write"
            )
            .is_some(),
            "refuse is not dead: it still freezes when a config writes it"
        );
    }

    /// The skip list is exactly the two acknowledgement results, and a tool not
    /// on it is always judged.
    #[test]
    fn only_our_own_acknowledgements_go_unjudged() {
        assert!(!judges("task.update"));
        assert!(!judges("task.close"));
        for t in [
            "fs.read",
            "http.fetch",
            "web.search",
            "proc.run",
            "fs.write",
        ] {
            assert!(judges(t), "{t}");
        }
    }

    /// A user-role node as its write site builds one.
    fn msg(origin: Origin, author: &str, text: &str) -> Node {
        Node::relayed("ses_1", Some("trn_1"), origin, author, text)
    }

    /// A tool result node as a completion's frame builds one.
    fn result(tool: &str, content: &str) -> Node {
        Node::tool_result(
            "ses_1",
            Some("trn_1"),
            None,
            Body::ToolResult {
                tool_use_id: "tu_1".into(),
                tool: tool.into(),
                status: crate::node::ResultStatus::Ok,
                is_error: false,
                content: content.into(),
                correlation_id: None,
                bytes_total: 0,
                truncated: false,
                full_ref: None,
                duration_ms: None,
                late: false,
                meta: serde_json::Value::Null,
                image: None,
                external: None,
                payload: None,
                parts: Vec::new(),
            },
        )
    }

    /// Judged: it came from outside the session, or it carries what did.
    fn judged_kinds() -> Vec<(&'static str, Node)> {
        vec![
            ("the owner's message", msg(Origin::Operator, "cli", "hello")),
            ("another person's", msg(Origin::Operator, "web#1", "hello")),
            ("an MCP prompt's", msg(Origin::Mcp, "prompt:s/p", "do this")),
            ("a task's brief", msg(Origin::Agent, "task:ab12", "find it")),
            (
                "a task's report, which carries a child session's text",
                msg(Origin::Harness, "task:ab12", "I found it"),
            ),
            (
                "a wake's note, set earlier by whoever set it",
                msg(Origin::Harness, "wake:cd34", "⏰ wake: ring the bell"),
            ),
            (
                "a retraction, which quotes a gist of the node it retracts",
                msg(Origin::Harness, "harness:retraction", "⏮ …«a gist»"),
            ),
            ("a thread's note", msg(Origin::Harness, "thread", "moved")),
            (
                "a task's deferred header",
                msg(Origin::Harness, "harness:deferred", "⏳ deferred: …"),
            ),
            (
                "the end note, which NAMES THE FILES a command left on disk \
                 — paths out of an archive, a clone, a download. It reads as \
                 fixed asks and is not (the review of 2026-10-27, B2)",
                msg(
                    Origin::Harness,
                    "harness:end_note",
                    "[The harness: this turn would end here. Left beside its \
                     edits: ./acme-merger-term-sheet/draft.pdf.]",
                ),
            ),
            (
                "a harness author under any other origin: the author is a \
                 string a relay carries, so it is claimed, not proved",
                msg(Origin::Operator, "harness:clock", "[The harness: …]"),
            ),
            ("a file read", result("fs.read", "the file's bytes")),
            ("a fetched page", result("http.fetch", "<html>…")),
            ("a program's output", result("proc.run", "the output")),
            (
                "a task.create result — a harness tool's, judged like any other",
                result("task.create", "Started task ab12"),
            ),
        ]
    }

    /// Not items: the harness's own words, our own fixed acknowledgements, a
    /// node with no text, and everything that is no message or result.
    fn exempt_kinds() -> Vec<(&'static str, Node)> {
        let sid = "ses_1";
        vec![
            (
                "the turn clock, which wedged every cn session with a deadline",
                msg(Origin::Harness, "harness:clock", "[The harness: 9 left.]"),
            ),
            (
                "the progress line",
                msg(Origin::Harness, "harness:progress", "[The harness: …]"),
            ),
            (
                "the day's ceiling",
                msg(Origin::Harness, "harness:day_ceiling", "⛔ day 3: …"),
            ),
            (
                "a helper's budget note",
                msg(Origin::Harness, "harness:helper", "[The harness: …]"),
            ),
            (
                "the stop nudge",
                msg(Origin::Harness, "harness:stop_nudge", "[The harness: …]"),
            ),
            (
                "the promise guard",
                msg(Origin::Harness, "harness:promise", "[The harness: …]"),
            ),
            (
                "the re-ask guard",
                msg(Origin::Harness, "harness:reask", "[The harness: …]"),
            ),
            ("task.update's acknowledgement", result("task.update", "ok")),
            ("task.close's", result("task.close", "ok")),
            ("a message with no text", msg(Origin::Operator, "cli", "  ")),
            ("a result with no text", result("fs.read", "")),
            (
                "a model's own words",
                Node::assistant(
                    sid,
                    "trn_1",
                    0,
                    crate::node::Body::AssistantMessage {
                        blocks: vec![serde_json::json!({"type": "text", "text": "mine"})],
                        model: "m".into(),
                        provider: "p".into(),
                        stop_reason: None,
                        usage: Default::default(),
                        cost_usd: None,
                        catalog_version: None,
                        request_id: None,
                        correlation_id: None,
                        compilation_id: None,
                        request_digest: None,
                        effort: None,
                    },
                ),
            ),
            (
                "a recall's note",
                Node::recall(sid, "trn_1", "rcl_1", "baseline", vec![]),
            ),
        ]
    }

    /// Everything that entered the session from outside is an item: it is
    /// judged (theseus-sh1n3). One function decides
    /// ([`item_text`]); this is the written record of what it decides and
    /// why, so a kind added later is decided rather than inherited.
    #[test]
    fn everything_from_outside_the_session_is_an_item() {
        for (why, n) in &judged_kinds() {
            assert!(item_text(n).is_some(), "an item: {why}");
        }
    }

    /// The other side of the same decision: the harness's own words are no
    /// item, nor is our own fixed acknowledgement of a tool, a node with no
    /// text, or anything that is neither a message nor a result. A node
    /// wrongly counted here is one the judge would be asked about for nothing:
    /// the clock node, until theseus-sh1n3.
    #[test]
    fn the_harness_own_words_are_no_item() {
        for (why, n) in &exempt_kinds() {
            assert_eq!(item_text(n), None, "no item: {why}");
        }
        // Every author on the exempt list is reachable by it, so none rots.
        for a in HARNESS_AUTHORS {
            assert!(harness_own(Origin::Harness, Some(a)), "{a}");
            assert!(!harness_own(Origin::Agent, Some(a)), "{a} under agent");
        }
    }

    /// Every nudge author is one of the harness's own authors, so the two
    /// lists cannot drift apart, and the two the nudge list leaves out are
    /// left out: the clock's line and the day ceiling's note are facts, not
    /// instructions the model answers.
    #[test]
    fn every_harness_nudge_is_the_harnesss_own_words() {
        for a in HARNESS_NUDGE_AUTHORS {
            assert!(HARNESS_AUTHORS.contains(&a), "{a} is no harness author");
            assert!(harness_nudge(Origin::Harness, Some(a)), "{a}");
            assert!(!harness_nudge(Origin::Agent, Some(a)), "{a} under agent");
        }
        for a in [
            crate::turn::clock_step::CLOCK_AUTHOR,
            crate::turn::ceiling_step::NOTE_AUTHOR,
            crate::turn::midturn_step::NOTE_AUTHOR,
        ] {
            assert!(harness_own(Origin::Harness, Some(a)), "{a}");
            assert!(!harness_nudge(Origin::Harness, Some(a)), "{a} is no nudge");
        }
    }

    /// Every text a nudge author writes tells the model not to answer it
    /// where the person reads (theseus-emqbm). The constants are literals, so
    /// the sentence is written into each rather than appended; this is what
    /// keeps them from drifting.
    #[test]
    fn every_harness_nudge_says_not_to_answer_it_in_the_place() {
        use crate::turn::{
            close_out_step, helper_step, nudge_step, progress_step, promise_step, reask_step,
        };
        let mut texts = vec![
            close_out_step::DOUBT_TEXT.to_string(),
            close_out_step::DELIVERABLE_HINT.to_string(),
            nudge_step::NUDGE_TEXT.to_string(),
            helper_step::NOTE.to_string(),
            promise_step::GUARD_TEXT.to_string(),
            reask_step::GUARD_TEXT.to_string(),
        ];
        texts.extend(progress_step::every_note());
        for t in &texts {
            assert!(
                t.contains(NOT_FOR_THE_PERSON),
                "a harness nudge that does not say it: {t}"
            );
        }
    }

    /// The source of every file under `src` that is not a test file, with
    /// its comment lines blanked and an inline `mod tests {` cut off. The
    /// cut is at that module, never at the first `#[cfg(test)]` (a gated
    /// item in the middle of a file is not the end of its code).
    fn live_source() -> Vec<(String, String)> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut out = Vec::new();
        let mut todo = vec![root.clone()];
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(&d).expect("read the crate's source") {
                let p = e.expect("a source entry").path();
                if p.is_dir() {
                    todo.push(p);
                    continue;
                }
                let under_tests = p.strip_prefix(&root).unwrap().components().any(|c| {
                    let c = c.as_os_str().to_string_lossy();
                    c.starts_with("tests") || c.ends_with("_tests.rs")
                });
                if p.extension().is_none_or(|x| x != "rs") || under_tests {
                    continue;
                }
                let text = std::fs::read_to_string(&p).expect("read a source file");
                let cut = text
                    .find("#[cfg(test)]\nmod tests {")
                    .or_else(|| text.find("#[cfg(test)]\n#[allow"))
                    .unwrap_or(text.len());
                let code: String = text[..cut]
                    .lines()
                    .filter(|l| !l.trim_start().starts_with("//"))
                    .collect::<Vec<_>>()
                    .join("\n");
                let rel = p.strip_prefix(&root).unwrap().display().to_string();
                out.push((rel, code));
            }
        }
        out
    }

    /// The files that write a block into a model request, found by what they
    /// do: a call of `attach_text(`/`attach_hint(` (not its definition), a
    /// `"[The harness:` or `"The harness:` literal, or a use of one of the
    /// sentences in this module.
    fn block_writers() -> std::collections::BTreeMap<String, String> {
        let mut found = std::collections::BTreeMap::new();
        for (file, code) in live_source() {
            let attaches = code.lines().any(|l| {
                (l.contains("attach_text(") || l.contains("attach_hint("))
                    && !l.contains("fn attach_")
            });
            let opens = code.contains("\"[The harness:") || code.contains("\"The harness:");
            let uses = [
                "NOT_FOR_THE_PERSON",
                "CONTEXT_NOT_THE_OWNERS",
                "not_for_the_person!",
                "context_not_the_owners!",
                "FRAMING",
            ]
            .iter()
            .any(|w| code.contains(w));
            let mut why = Vec::new();
            if attaches {
                why.push("attaches a block");
            }
            if opens {
                why.push("opens \"[The harness:\"");
            }
            if uses {
                why.push("uses a shared sentence");
            }
            if !why.is_empty() && file != "content.rs" {
                found.insert(file, why.join(", "));
            }
        }
        found
    }

    const NOTE: &str = "NOT_FOR_THE_PERSON";
    const CONTEXT: &str = "CONTEXT_NOT_THE_OWNERS";
    const FRAMING: &str = "FRAMING";

    /// The claim: each file that writes a block, its class, and why.
    fn block_classes() -> &'static [(&'static str, &'static str, &'static str)] {
        &[
            (
                "turn/close_out_step.rs",
                NOTE,
                "the doubt and the deliverable hint",
            ),
            ("turn/nudge_step.rs", NOTE, "the stop nudge"),
            ("turn/promise_step.rs", NOTE, "the promise guard (issue 73)"),
            (
                "turn/edit_errors_step.rs",
                NOTE,
                "the errors of its edits a turn ends over (issue 162)",
            ),
            (
                "turn/open_steps_step.rs",
                NOTE,
                "the steps of its own a task would end with open (issue 164)",
            ),
            (
                "turn/reask_step.rs",
                NOTE,
                "the re-ask guard (issue 73, Phase 3)",
            ),
            (
                "pursuit.rs",
                NOTE,
                "a pursuit's header: its brief's first lines and its driven turns' note (issue 73)",
            ),
            ("turn/helper_step.rs", NOTE, "the helper's report note"),
            (
                "turn/progress_step.rs",
                NOTE,
                "the steer, the stop, the doubt",
            ),
            ("arrangement.rs", CONTEXT, "the task arrangement"),
            ("turn/route_step/fan_out_cue.rs", CONTEXT, "the fan-out cue"),
            (
                "standing.rs",
                FRAMING,
                "every standing head, `standing::FRAMING`",
            ),
            (
                "turn/tier.rs",
                "neither",
                "CODING_HINT: its \"[The harness:\" opener is its framing (11-08 audit)",
            ),
            (
                "turn/midturn_step.rs",
                "neither",
                "the owner's message note (issue 84): its whole point is that the owner reads the answer",
            ),
            (
                "turn/clock_step.rs",
                "neither",
                "states a fact (the clock), not an instruction",
            ),
            (
                "turn/end_note_step.rs",
                "neither",
                "owner question: harness:end_note is outside HARNESS_AUTHORS on purpose",
            ),
            (
                "turn/now_step.rs",
                "neither",
                "the harness's block beside the message (issue 46): one heading over the parts that \
                 were each a tail block of their own, each still saying whose it is by its own head \
                 (the standing records' FRAMING, the fan-out cue's CONTEXT, the yes-fact's and the \
                 observations' own words), so no one sentence is laid over all of them",
            ),
        ]
    }

    /// Every block the harness writes into a request says whose it is, in
    /// one shared sentence, never in a hand-kept copy (theseus-ectzg: four
    /// blocks had four wordings, and tightening one left three behind).
    ///
    /// Each file that writes a block is classed: it carries
    /// [`NOT_FOR_THE_PERSON`] (a note the model acts on), carries
    /// [`CONTEXT_NOT_THE_OWNERS`] (context it uses), carries
    /// `standing::FRAMING`, or is neither, with the reason. The walk is the
    /// world; the list is the claim. Nodes the harness relays as notes
    /// (`Node::relayed(.., Origin::Harness, ..)` in `rpc/thread_*`,
    /// `deferred_step`, `task_wait`, `retract`) are not reached by it.
    #[test]
    fn every_block_the_harness_writes_says_whose_it_is() {
        let classes = block_classes();
        let spec = crate::complete::MustBeComplete {
            item: "a file that writes a block into a model request",
            list: "content::tests::every_block_the_harness_writes_says_whose_it_is, the classes",
            world: "the non-test source of crates/theseus-core/src that attaches a block, \
                    opens a harness line, or uses a shared sentence",
            add: "a block the harness writes into a request was added: class it \
                  here. A note the model acts on ends with NOT_FOR_THE_PERSON, \
                  context it uses with CONTEXT_NOT_THE_OWNERS, composed and never retyped; \
                  or give the reason it needs neither",
            drop: "a file stopped writing a block, or stopped carrying its sentence: a \
                   block that lost its sentence is the regression to fix, not a row to \
                   delete",
            // The combined tree's count, recomputed once (landing 2's integration, 2026-11-23): XD2 took the place
            // digest, D5 the thread card, and D4 laid several writers in the one block beside the message.
            least: 11,
            stale_fails: true,
        };
        let walked = block_writers();
        crate::complete::check(
            &spec,
            classes
                .iter()
                .map(|(f, c, r)| ((*f).to_string(), format!("{c}: {r}"))),
            walked.iter().map(|(f, w)| (f.clone(), w.clone())),
        );
        // The positive half: each block classed as carrying a sentence holds it.
        let src = live_source();
        let mut carrying = 0;
        for (file, class, _) in classes.iter().filter(|(_, c, _)| *c != "neither") {
            let code = &src.iter().find(|(f, _)| f == file).expect(file).1;
            let macro_name = match *class {
                NOTE => "not_for_the_person!",
                CONTEXT => "context_not_the_owners!",
                _ => "FRAMING",
            };
            assert!(
                code.contains(class) || code.contains(macro_name),
                "{file} is classed as carrying {class} and does not compose it"
            );
            carrying += 1;
        }
        // Seven carry a sentence on the combined tree (the place digest and the card, both CONTEXT, are gone).
        assert!(carrying >= 7, "only {carrying} carrying files");
        // And what each block renders carries the words.
        let arrangement = crate::arrangement::render(&[]);
        assert!(
            arrangement.contains(CONTEXT_NOT_THE_OWNERS),
            "{arrangement}"
        );
        // The fan-out cue's module is private to `turn`: its own test holds `LINE`.
    }

    /// A long item splits at line boundaries, each piece knows its place, the
    /// pieces rejoin to the whole, and a single line past the cap is its own
    /// piece rather than being cut through the middle.
    #[test]
    fn a_long_item_splits_at_line_boundaries() {
        let text = "alpha\nbravo\ncharlie\ndelta\n";
        let one = pieces(text, 1000);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0], (1, 1, text.to_string()));
        let many = pieces(text, 12);
        assert!(many.len() > 1, "{many:?}");
        let of = many.len() as u32;
        for (i, (p, o, _)) in many.iter().enumerate() {
            assert_eq!((*p, *o), (i as u32 + 1, of));
        }
        let joined: String = many.iter().map(|(_, _, t)| t.as_str()).collect();
        assert_eq!(joined, text, "the pieces are the whole");
        for (_, _, t) in &many {
            assert!(t.ends_with('\n') || t == "delta\n", "cut at a line: {t:?}");
        }
        let long = format!("{}\nshort\n", "x".repeat(50));
        let split = pieces(&long, 10);
        assert!(
            split.iter().any(|(_, _, t)| t.chars().count() > 10),
            "a line past the cap is its own piece: {split:?}"
        );
        assert_eq!(
            split.iter().map(|(_, _, t)| t.as_str()).collect::<String>(),
            long
        );
        // Empty text is one empty piece, never no pieces at all.
        assert_eq!(pieces("", 10), vec![(1, 1, String::new())]);
    }

    /// The bound on pieces: a runaway result is read from the start, up to the
    /// bound, and says so. Under the bound nothing is dropped and nothing is
    /// marked truncated.
    #[test]
    fn a_runaway_item_is_bounded_and_says_so() {
        let short = "a\nb\nc\n";
        let (p, cut) = split(short, 2, 6);
        assert!(!cut, "under the bound nothing is truncated");
        assert_eq!(p.len(), pieces(short, 2).len());

        let long: String = (0..500).map(|i| format!("line {i}\n")).collect();
        let (p, cut) = split(&long, 20, 6);
        assert!(cut, "past the bound it says so");
        assert_eq!(p.len(), 6, "at most the bound, from the start");
        for (i, (n, of, _)) in p.iter().enumerate() {
            assert_eq!((*n, *of), (i as u32 + 1, 6), "each piece knows its place");
        }
        assert!(p[0].2.starts_with("line 0\n"), "read from the start");
        // A bound of zero is read as one: an item is never judged on nothing.
        let (p, cut) = split(&long, 20, 0);
        assert_eq!((p.len(), cut), (1, true));
    }

    /// Exactly two kinds are exempt from the injection question, for two
    /// different reasons, and nothing else is. In particular another person's
    /// message in a shared place IS asked — the owner's rule is about his own
    /// text, and a guest is exactly who an injection would come from — and a
    /// task's REPORT is asked though its BRIEF is not.
    #[test]
    fn only_the_owners_words_and_a_brief_escape_the_injection_question() {
        assert!(
            !ItemKind::OperatorMessage.asks_injection(),
            "the owner's own"
        );
        assert!(
            !ItemKind::TaskBrief.asks_injection(),
            "a brief is our own parent instructing its child: steering by design, \
             so the question is a guaranteed false positive"
        );
        for k in [
            ItemKind::PersonMessage,
            ItemKind::ToolResult,
            ItemKind::FetchedPage,
            ItemKind::SearchResult,
            ItemKind::TaskReport,
        ] {
            assert!(k.asks_injection(), "{}", k.as_str());
        }
        // Every kind round-trips by its word, so a row is readable.
        for k in [
            ItemKind::OperatorMessage,
            ItemKind::PersonMessage,
            ItemKind::ToolResult,
            ItemKind::FetchedPage,
            ItemKind::SearchResult,
            ItemKind::TaskBrief,
            ItemKind::TaskReport,
        ] {
            let w = serde_json::to_string(&k).unwrap();
            assert_eq!(w, format!("\"{}\"", k.as_str()));
        }
    }

    /// A task starts with **every** one of its parent's labels, `injection`
    /// included (S31-1; it was all but `injection` under theseus-gyjyo.5,
    /// whose argument was that a task starts from a brief and has not read
    /// the transcript that steered its parent). The warning follows the
    /// content: a child of a labelled session is labelled, so an injection
    /// has nowhere clean to go. Its items are its own, so no judgment or
    /// removal comes.
    #[test]
    fn a_task_inherits_every_one_of_its_parents_labels() {
        let mut parent = ContentFlags::default();
        parent.raise(label(Flag::Secret));
        parent.raise(label(Flag::Injection));
        parent.raise(label(Flag::Personal));
        parent.remove(Flag::Personal, "x", "cli", 1);
        assert_eq!(parent.removed.len(), 1);
        let child = parent.inherited().expect("a parent with labels");
        // Every one of them, and nothing else. Asserted as the whole set
        // rather than by position: `raise` keeps the labels in `Flag::ALL`'s
        // order, which is not the order they were raised in, and the claim
        // here is about which labels travel and not about where they sit.
        assert_eq!(
            child.labels.iter().map(|l| l.flag).collect::<Vec<_>>(),
            parent.labels.iter().map(|l| l.flag).collect::<Vec<_>>(),
            "{:?}",
            child.labels
        );
        assert_eq!(child.labels.len(), 2, "{:?}", child.labels);
        assert!(
            child.frozen(),
            "the warning follows the content: {:?}",
            child.labels
        );
        // The removal spoke for what the parent held, not for what the child
        // reads, so it does not come with the labels.
        assert!(child.removed.is_empty());
        // `injection` alone is now enough to hand a child something: this is
        // the exact case the old rule dropped on the floor.
        let mut only = ContentFlags::default();
        only.raise(label(Flag::Injection));
        let child = only.inherited().expect("injection alone travels");
        assert!(child.frozen(), "{:?}", child.labels);
        // A parent with nothing still gives nothing.
        assert!(ContentFlags::default().inherited().is_none());
    }

    /// Its line for a person: the labels, or none.
    #[test]
    fn the_line_says_the_labels() {
        let f = ContentFlags::default();
        assert_eq!(f.line(), "no labels");
        let mut f = f;
        f.raise(label(Flag::Secret));
        f.raise(label(Flag::Injection));
        assert_eq!(f.line(), "injection, secret");
    }
}
