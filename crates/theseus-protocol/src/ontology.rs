//! The ontology's wire shapes (spec §4.1a; M4 design §2.8; theseus-8kk.1):
//! `ontology.list`, and the operator's three writes, `ontology.category.add`,
//! `ontology.guidance.set`, and `ontology.membership.set`. The records
//! themselves, their rules, and the compile walk are `theseus-ontology`'s and
//! the core's; these are what a client sends and reads.

use serde::{Deserialize, Serialize};

use crate::DiscordOrigin;

/// `ontology.list`: the kinds table, every category with its guidance and
/// its count of sessions, and memberships: one session's (given ones from
/// its place, and interpreted ones), or, without a session, every
/// interpreted one stored.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyListParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub session_id: Option<String>,
    /// `false` leaves the memberships out (each category's `members` still
    /// counts them): a reader of the tree alone, at an import's size (tens of
    /// thousands of memberships), reads only the tree. Default `true`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub memberships: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyListResult {
    /// By precedence, lowest first: the order the compile walk admits them.
    pub kinds: Vec<OntologyKind>,
    /// The category tree, depth first: the roots by name, each followed by
    /// its children.
    pub categories: Vec<OntologyCategory>,
    pub memberships: Vec<OntologyMembership>,
}

/// A row of the kinds table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyKind {
    pub name: String,
    /// `given` (the transport's facts) or `interpreted`.
    pub basis: String,
    /// The origins that may assign a membership: `transport`, `operator`.
    pub assigned_by: Vec<String>,
    /// How many a session may hold: a number, or `many`.
    pub per_session: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub parent: Option<String>,
    pub precedence: u32,
    /// `chain` or `intent_line`.
    pub rule: String,
    #[serde(default)]
    pub description: String,
    pub version: u32,
    pub added_by: String,
}

/// A category, with its guidance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyCategory {
    /// `<kind>:<local>`: `topic:theseus`, `channel:<id>`.
    pub id: String,
    pub kind: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub parent: Option<String>,
    /// How deep it nests: a root is 1.
    pub depth: u32,
    #[serde(default)]
    pub description: String,
    pub added_by: String,
    /// Absent when it has none, or its guidance was taken away (empty text).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub guidance: Option<OntologyGuidance>,
    /// The sessions whose stored memberships hold it (an interpreted kind's;
    /// a given one is read from a place, and counts none).
    #[serde(default)]
    #[cfg_attr(test, ts(type = "number"))]
    pub members: u64,
    /// A person's handles (theseus-wy7y): `discord:<id>`, `slack:<id>`,
    /// `email:<addr>`, `name:<display name>`; a DM's person holds its
    /// `discord:<id>` without storing it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<String>>", optional))]
    pub handles: Vec<String>,
}

/// A category's guidance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyGuidance {
    pub category: String,
    /// Empty: no guidance.
    pub text: String,
    /// 1 when first written, and one more at each change.
    pub version: u32,
    /// The first 16 hex digits of the SHA-256 of `text`, as a compile's
    /// manifest records it.
    pub digest: String,
    pub added_by: String,
}

/// A session's membership in a category.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyMembership {
    pub session_id: String,
    pub kind: String,
    pub category: String,
    /// `transport` (given, read from the session's place, never stored),
    /// `operator`, or `import` (an imported session's labels, by
    /// `import.topics`).
    pub origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub confidence: Option<f32>,
    pub as_of_ms: u64,
}

/// `ontology.category.add`: the operator declares a category of an
/// interpreted kind (a topic). Its id is made from its name. Given kinds'
/// categories come from the transport, and are refused here.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyCategoryAddParams {
    /// Default `topic`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub kind: Option<String>,
    pub name: String,
    /// The parent: its id, or its name among its kind's categories.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub description: Option<String>,
    /// A person's handles (theseus-wy7y): `discord:<id>`, `slack:<id>`,
    /// `email:<addr>`, `name:<name>`. A handle another person holds exactly
    /// (not a name) merges this one into that person instead.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<String>>", optional))]
    pub handles: Vec<String>,
    /// Who made it, as a label. Default: the connection. It names and
    /// proves nothing; the connection's surface decides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<DiscordOrigin>,
}

/// `ontology.guidance.set`: a category's guidance, replaced whole. Empty
/// text takes it away. A session whose compilation carries it recompiles
/// once (`system_changed`) at its next turn.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyGuidanceSetParams {
    /// Its id, or its name among the topics.
    pub category: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<DiscordOrigin>,
}

/// `ontology.membership.set`: add a session to categories of interpreted
/// kinds, or take it out. Given kinds' memberships are the session's place,
/// and are refused here. The change waits for the session's next recompile.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyMembershipSetParams {
    pub session_id: String,
    /// Categories, each by id or by its name among the topics.
    #[serde(default)]
    pub add: Vec<String>,
    #[serde(default)]
    pub remove: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<DiscordOrigin>,
}

/// What `ontology.membership.set` left: the session's interpreted
/// memberships, every kind's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyMembershipResult {
    pub session_id: String,
    pub memberships: Vec<OntologyMembership>,
    /// The lists it wrote: none when nothing changed.
    pub changed: Vec<String>,
}

/// `ontology.proposals` (M5 28b): what `categorize.v1`, in shadow, proposed
/// and the operator has not answered: each answered judgment whose `topic`
/// names a topic its session is not in, or `new_topic`, newest first. Jev
/// writes no membership; the operator accepts or rejects each.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyProposalsParams {
    /// Only this session's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub session_id: Option<String>,
    /// At most this many (default 50); with `by_person`, this many topics'
    /// proposals and this many people.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub limit: Option<u32>,
    /// People's proposals one row per proposed person (theseus-fvyx), in
    /// `people`; `proposals` then holds the topics' alone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(as = "Option<bool>", optional))]
    pub by_person: bool,
    /// Only proposals at this top-choice probability or more; with
    /// `by_person`, only people whose best proposal reaches it (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub min_confidence: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyProposalsResult {
    pub proposals: Vec<OntologyProposal>,
    /// Unanswered proposals past `limit`, left out.
    #[serde(default)]
    pub more: u32,
    /// Unanswered proposals of a person the exclusions exclude (the owner,
    /// his agents, the house's names: theseus-0p1r), not listed and never
    /// taken in bulk; nothing deleted, nothing answered for the owner.
    #[serde(default)]
    pub hidden: u32,
    /// With `by_person`: one row per proposed person, most sessions first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<OntologyPersonProposals>>", optional))]
    pub people: Vec<OntologyPersonProposals>,
    /// People past `limit`, left out.
    #[serde(default)]
    pub people_more: u32,
}

/// One proposed person's proposals (theseus-fvyx): every unanswered
/// `people.v1` and `people_seen.v1` proposal of one person, a held person by
/// its id or a new one by its folded name, with one answer for them all
/// (`ontology.proposal.accept_all` with `judgments` and `as_person`, or
/// `ontology.proposal.reject_all`). A new person whose whole name is one
/// word that is a word of exactly one other person's name, proposed or
/// held, is listed inside that person (`first_names`) and accepted as them;
/// one with two or more such people is its own row, `ambiguous` naming them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyPersonProposals {
    /// `person:<id>` for a held person, `name:<folded name>` for a new one.
    pub key: String,
    /// What was judged: always `person`, set by code from the pack that proposed it, never chosen by a model
    /// (issue 117).
    #[serde(default = "person_kind")]
    #[cfg_attr(test, ts(as = "Option<String>", optional))]
    pub kind: String,
    /// The real-person score (`people.*`'s `real`, the probability the name is a person), least and greatest over
    /// its proposals; absent where none was asked it (a gate's `people_seen` proposal alone) (issue 117).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub real_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub real_max: Option<f64>,
    /// The held person's name, or the name most of its proposals give.
    pub name: String,
    /// No person holds it yet: the first accept declares it.
    pub new: bool,
    /// What `as_person` names at the group's accept: the held person's id,
    /// or the name.
    pub as_person: String,
    /// Every proposal of it, newest first.
    pub judgments: Vec<String>,
    /// The sessions they are for.
    pub sessions: u32,
    /// Their top-choice probabilities, least and greatest.
    pub confidence_min: f64,
    pub confidence_max: f64,
    /// Their bands, the best first (`act`, `confirm`, `escalate`).
    pub bands: Vec<String>,
    /// The handles its proposals read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<String>>", optional))]
    pub handles: Vec<String>,
    /// The newest role line Jev kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub role_line: Option<String>,
    /// A few of its sessions' titles, newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<String>>", optional))]
    pub titles: Vec<String>,
    /// The bare first names listed inside it ("Marlo" beside "Marlo
    /// Quill"), accepted as this person.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<String>>", optional))]
    pub first_names: Vec<String>,
    /// A bare first name two or more people's names hold: their names. It
    /// is never accepted in bulk; `as_person` picks one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<String>>", optional))]
    pub ambiguous: Vec<String>,
    /// The newest proposal's time.
    pub at_ms: u64,
}

/// What a person's proposals row judged (issue 117): the one kind, by code.
pub fn person_kind() -> String {
    "person".into()
}

/// One proposal: a `categorize.v1` judgment's `topic` answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyProposal {
    /// The judgment (`jdg_…`), which `ontology.proposal.accept` and
    /// `ontology.proposal.reject` name.
    pub judgment: String,
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub session_title: Option<String>,
    /// The topic it proposes (`topic:harbor`); absent for `new_topic`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub topic: Option<String>,
    /// The topic's name, as the ontology holds it now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub topic_name: Option<String>,
    /// Jev's answer was `new_topic`: the messages share a subject no topic
    /// covers, and the operator names it at accept.
    pub new_topic: bool,
    /// The top choice's probability.
    pub confidence: f64,
    /// `act`, `confirm`, or `escalate`, by the pack's thresholds.
    pub band: String,
    /// When it was judged.
    pub at_ms: u64,
    /// A person `people.v1` proposes (theseus-wy7y): absent for a topic's
    /// proposal. For a held person, `topic` names it (`person:<id>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub person: Option<ProposedPerson>,
}

/// A person a proposal names (theseus-wy7y): what the extractor read and Jev
/// kept. `new` when Jev matched no held person: an accept declares it (or
/// joins the held person an exact handle or name finds by then).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProposedPerson {
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<String>>", optional))]
    pub handles: Vec<String>,
    /// What the person does or owns; absent when the text said nothing, or
    /// Jev found the line judged the person rather than stating a role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub role_line: Option<String>,
    pub new: bool,
    /// The real-person score: `real`'s probability that the name is a person (issue 117); absent for a gate's
    /// proposal, which asks no such question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub real: Option<f64>,
}

/// `ontology.proposal.accept`: the operator's yes to a proposal. The
/// session joins the topic (an `operator`-origin membership, through the
/// ontology's write path) and the judgment gets its `judge.label` row, in
/// one frame. For `new_topic`, `topic` names the topic: an existing one, or
/// a new one made in the same frame, with `description`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyProposalAcceptParams {
    pub judgment: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub topic: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub description: Option<String>,
    /// A new person's proposal accepted as this person (theseus-fvyx): a
    /// held person by id or name, or else the name of the person the accept
    /// declares; a bare first name beside its full name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub as_person: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<DiscordOrigin>,
}

/// `ontology.proposal.reject`: the operator's no; the judgment gets its
/// `judge.label` row, and nothing else changes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyProposalRejectParams {
    pub judgment: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<DiscordOrigin>,
}

/// What an accept or a reject wrote.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyProposalAnswered {
    pub judgment: String,
    pub session_id: String,
    /// The label row's key (`lbl_…`).
    pub label_id: String,
    /// `accepted` or `rejected`.
    pub label: String,
    /// The topic the session joined (accept).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub topic: Option<String>,
    /// The session's interpreted memberships after it.
    pub memberships: Vec<OntologyMembership>,
}

/// `ontology.person.merge` (theseus-wy7y): two people who are one. `survivor`
/// keeps its id and takes `absorbed`'s handles, memberships and guidance;
/// `absorbed` is written as merged into it, and the `ontology.merged` row
/// holds what moved, which `ontology.person.unmerge` reads to undo it. A DM's
/// person (the transport's) always survives. The owner's act, from a private
/// place.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyPersonMergeParams {
    /// Each by id, or by its name among the people.
    pub absorbed: String,
    pub survivor: String,
    /// `ontology.person.unmerge`: undo the newest merge of `absorbed` (an id),
    /// from its row; `survivor` is then ignored.
    #[serde(default)]
    pub undo: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<DiscordOrigin>,
}

/// What a merge, or its undo, did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyPersonMerged {
    pub survivor: OntologyCategory,
    pub absorbed: String,
    /// The sessions whose person lists moved.
    #[cfg_attr(test, ts(type = "number"))]
    pub sessions: u64,
    pub guidance_moved: bool,
    /// True for an undo.
    #[serde(default)]
    pub undone: bool,
}

/// `ontology.proposal.accept_all` (theseus-wy7y): the operator's yes to every
/// unanswered proposal of a kind at or above a confidence, each as
/// `ontology.proposal.accept` would take it (a proposal naming a new topic
/// or person with no name is left for one at a time). People are taken a
/// person at a time (theseus-fvyx): each proposed person whose best
/// proposal reaches the confidence, all its proposals, a bare first name
/// beside its full name as that person; a first name two people's names
/// hold is left, with why.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyProposalAcceptAllParams {
    /// `topic` or `person`; absent: both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub kind: Option<String>,
    /// At least this top-choice probability (default 0); a person's best.
    #[serde(default)]
    pub min_confidence: f64,
    /// Exactly these judgments (the cockpit's selection, or one person's
    /// row), else every match.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<String>>", optional))]
    pub judgments: Vec<String>,
    /// With `judgments`: each new person's proposal accepted as this person
    /// (`ontology.proposal.accept`'s `as_person`; a person row's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub as_person: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<DiscordOrigin>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyProposalAcceptAllResult {
    pub accepted: Vec<String>,
    /// Matching proposals left unanswered, each with why.
    pub left: Vec<String>,
}

/// `ontology.proposal.reject_all` (theseus-fvyx): the operator's no to each
/// named proposal (one person's row), each as `ontology.proposal.reject`
/// takes it: its label, and nothing else.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyProposalRejectAllParams {
    pub judgments: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<DiscordOrigin>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyProposalRejectAllResult {
    pub rejected: Vec<String>,
    /// Named proposals left unanswered, each with why.
    pub left: Vec<String>,
}

/// `ontology.undo` (theseus-xzxqv): the operator takes back what a machine
/// origin wrote, by its write's id (the judgment's, for Jev's): the earlier
/// member lists come back byte for byte, a category the write minted is
/// retired unless another session's list holds it, and one `ontology.undo`
/// row, labelled `wrong`, is written for the pack's learning ledger.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyUndoParams {
    /// The write: a judgment's id (`judge.list`, the mint card, `filed:`).
    pub write: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<DiscordOrigin>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyUndoResult {
    pub write: String,
    /// The records put back, by key.
    pub keys: Vec<String>,
}

/// `ontology.kind.add` (theseus-xzxqv): the operator adds a row to the
/// kinds table. An interpreted kind, assigned by the origins named (default
/// `operator` and `jev`), at most `per_session` of it a session; the loader
/// checks the rest (a precedence no other kind holds, a rule that is built).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyKindAddParams {
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// The origins that may assign it; default `operator` and `jev`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<String>>", optional))]
    pub assigned_by: Vec<String>,
    /// A number or `many` (default 3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub per_session: Option<String>,
    /// Its categories nest under the kind's own, or under another kind's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub parent: Option<String>,
    /// Default: after the last kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub precedence: Option<u32>,
    /// `chain` (default) or `intent_line`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub rule: Option<String>,
    /// Up to five category names that show what it is for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<String>>", optional))]
    pub examples: Vec<String>,
    /// Where names are mined from: `titles`, `paths`, `hosts`, `capitalised`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<String>>", optional))]
    pub mined_from: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<DiscordOrigin>,
}

/// `ontology.kind.retire`: the operator takes a kind away (it holds no
/// category and no session's list, and is neither given nor seeded).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyKindRetireParams {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<DiscordOrigin>,
}

/// The row a kind's add or retire left.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyKindResult {
    pub kind: OntologyKind,
    pub retired: bool,
}

/// `ontology.proposal.never` (theseus-648f8): the owner's "never propose
/// this". Each named proposal is rejected (as `ontology.proposal.reject_all`
/// takes it) and what it proposes is kept as a never: a topic's name, a
/// person's name, or, for a new topic that has no name yet, its session
/// (never propose a new topic for it). The record is the store's, not the
/// config's; `ontology.never.undo` takes one back.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyProposalNeverParams {
    pub judgments: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<DiscordOrigin>,
}

/// One never the owner kept.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyNever {
    /// What `ontology.never.undo` names (`topic:<name>`, `person:<name>`,
    /// `session:<id>`, the name folded).
    pub key: String,
    /// `topic`, `person` or `session`.
    pub kind: String,
    /// The name as the owner saw it (a session's: its id).
    pub name: String,
    pub who: String,
    pub at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyProposalNeverResult {
    /// The proposals rejected.
    pub rejected: Vec<String>,
    /// The nevers this call kept (one a name, however many proposals).
    pub nevers: Vec<OntologyNever>,
    /// Named proposals left unanswered, each with why.
    pub left: Vec<String>,
}

/// `ontology.never.list`: the nevers in force, newest first (the config's
/// `not_topics` and `not_people` are listed in `config`, not undoable here).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyNeverListParams {}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyNeverListResult {
    pub nevers: Vec<OntologyNever>,
    /// The config's `[ontology] not_topics`, as written.
    pub config_topics: Vec<String>,
    /// The config's `[people] not_people`, as written.
    pub config_people: Vec<String>,
}

/// `ontology.never.undo`: take a never back (nothing is lost: the record
/// stays, marked undone).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyNeverUndoParams {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<DiscordOrigin>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyNeverUndoResult {
    pub undone: OntologyNever,
}

/// `ontology.person.not_same` (theseus-jrffh): the owner's word that two
/// people are not one. The pair is kept (as a never of kind `pair`, so
/// `ontology.never.undo` takes it back) and is never proposed again, and the
/// automatic merge of two equal name keys skips it. With `undo`, the word is
/// taken back.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyPersonNotSameParams {
    /// Two person ids (`person:<local>`), in either order.
    pub a: String,
    pub b: String,
    #[serde(default)]
    pub undo: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<DiscordOrigin>,
}

/// One recorded pair.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyPersonNotSame {
    /// What `ontology.never.undo` names: `pair:<id>|<id>`, the smaller id first.
    pub key: String,
    pub a: String,
    pub b: String,
    pub who: String,
    pub at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub note: Option<String>,
    /// True when this call took the pair back.
    #[serde(default)]
    pub undone: bool,
}

/// `ontology.person.not_same_list`: the pairs in force, newest first.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyPersonNotSameListParams {}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyPersonNotSameListResult {
    pub pairs: Vec<OntologyPersonNotSame>,
}

/// `ontology.person.candidates` (theseus-jrffh): pairs of people that may be
/// one person, found without a model, for the owner to decide: "Join" is
/// `ontology.person.merge`, "Not the same" is `ontology.person.not_same`.
/// Nothing is merged or written.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyPersonCandidatesParams {
    /// At most this many, best first (50 when absent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub limit: Option<u32>,
}

/// One pair put to the owner.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyPersonCandidate {
    pub a: String,
    pub b: String,
    pub a_name: String,
    pub b_name: String,
    /// `handle`, `first_name`, `ambiguous` or `role`.
    pub kind: String,
    /// 0 to 1: how likely they are one person.
    pub score: f64,
    pub why: String,
    /// For `ambiguous`: every full name the short one could be.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<String>>", optional))]
    pub could_be: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OntologyPersonCandidatesResult {
    pub candidates: Vec<OntologyPersonCandidate>,
    /// Pairs left out: recorded as not the same, or named together in one message.
    pub left_out: u64,
}
