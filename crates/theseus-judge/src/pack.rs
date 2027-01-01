//! Packs are versioned data (design §2.3, §2.4; spec §3.7). A pack version
//! is one TOML file in `packs/`, named `<id>.v<version>.toml` and embedded
//! with `include_str!`. Any change (wording, criteria, thresholds, builder)
//! is a new version. Since 2026-11-14 a new version goes live when it
//! lands, unless the owner asks for a side-by-side run (`docs/development.md`,
//! "Self-improvement"); the old one stays for its stored judgments.
//!
//! The loader's rules, each held by a test:
//! - every Choice has a no-match option, and every option says what it means;
//! - every Score has a companion `applies` Noul;
//! - instructions carry the whole meaning (Jev never sees an id): a question
//!   of at least four words, ending in `?`, that does not lean on its id;
//! - no question asks for math, counting, dates, or exact lookup: the
//!   builder computes those and states them as fields (`loops: 7`);
//! - thresholds are well formed (0 < confirm ≤ act ≤ 1; a Noul's confirm
//!   above 0.5, or its middle band would be empty);
//! - the state cap is inside Jev's state limit;
//! - a pack with a live action names its rollback rules (§2.7), and each
//!   rule's numbers can hold.
//!
//! A question's options or its per-item Nouls may come from the builder's
//! inputs (`options_from`, `per`): live task ids, the roles table, candidate
//! topics, current memberships. Its static options (the no-match option
//! among them) always follow.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::band::Thresholds;
use crate::client::{
    ChoiceOption, Kind, Question, MAX_CHOICE_OPTIONS, MAX_SCORE_LEVELS, MIN_SCORE_LEVELS,
    STATE_LIMIT_TOKENS,
};
use crate::learn::RollbackRule;

/// Every pack version this build knows, by file name: the test pack, and each version
/// the daemon asks or may yet adopt. A version the build retired is under `packs/retired/`
/// ([`RETIRED`]), out of the binary: a stored judgment of one is still read, never replayed
/// (`--pack-file` gives a replay's candidate, not its incumbent).
/// Older versions (`classify.v1`, `route.v1`-`route.v4`, `security.v2`) are in git.
pub const EMBEDDED: &[(&str, &str)] = &[
    ("probe.v1", include_str!("../packs/probe.v1.toml")),
    // v3 since issue 174: the one ask at a turn's end, in the place of three lists of phrases.
    ("loop.v3", include_str!("../packs/loop.v3.toml")),
    // Issue 174: whether a turn that keeps failing is getting anywhere.
    ("stuck.v1", include_str!("../packs/stuck.v1.toml")),
    // Whether what is about to be public reveals something private.
    ("private.v1", include_str!("../packs/private.v1.toml")),
    // Whether a line of an agent's own files was planted, asked before the nightly sync takes them.
    (
        "persona_text.v1",
        include_str!("../packs/persona_text.v1.toml"),
    ),
    // Issue 167: what the owner mentions becomes a task of his, and what is done about it.
    ("todo.v1", include_str!("../packs/todo.v1.toml")),
    ("help.v1", include_str!("../packs/help.v1.toml")),
    // Issue 174: what memory took in, sorted at night, and the lines the owner's card may rest on.
    ("keep.v1", include_str!("../packs/keep.v1.toml")),
    (
        "about_owner.v1",
        include_str!("../packs/about_owner.v1.toml"),
    ),
    // v3, v4 and v5 stay for replay and their stored judgments (v4 was the gate's from issue 72, with its
    // labels; v5 from issue 77, the labels' notice bars); v6 is the gate's since issue 105 (`concealed`).
    ("security.v3", include_str!("../packs/security.v3.toml")),
    ("security.v4", include_str!("../packs/security.v4.toml")),
    ("security.v5", include_str!("../packs/security.v5.toml")),
    ("security.v6", include_str!("../packs/security.v6.toml")),
    // v6 since issue 101, part 2: the conversation so far is `here`, this place's own exchanges.
    ("classify.v6", include_str!("../packs/classify.v6.toml")),
    ("rerank.v1", include_str!("../packs/rerank.v1.toml")),
    // v22 since issue 131, part 3: route.v21 (the reply's shape, `tools` and `history`, beside `model`) with the
    // trivial and quick turns (a greeting, a thank-you, a remark that asks for nothing, a one-line answer, needing no
    // tool and little or no history) given to gpt_oss alone, not Haiku. Live on landing, unmeasured: its comparison
    // is issue 11's.
    // v23 since issue 132: route.v22 with a third answer to `tools`, `reads` (a reply whose tools only read), on which
    // the daemon offers fs.read, fs.list and fs.grep alone. Live on landing, unmeasured: its comparison is issue 11's.
    // v24 since issue 149: route.v23 with the frontier models (the owner, 2026-12-21 20:30): `sonnet` and `opus` run
    // the 5.6 models, and a new `astra` option runs GPT-6.3 Astra, rarely picked (his 20:44: "usually not chosen").
    // Live on landing, unmeasured: its comparison is issue 11's.
    // v25 since build 322: a build is Sonnet's however much it touches, design and judgement are Opus's, and Fable
    // is for where Opus failed or the person asks (`docs/design/model-and-effort.md`).
    // v26 since build 324: Fable only where Opus's own attempts failed or the person asks, at a bar of its own
    // ([`OwnBar`]), and a checkpoint's loops that succeed are work going on.
    ("route.v26", include_str!("../packs/route.v26.toml")),
    // v3 since issue 179: an ordinary review is no hard work, on Jev 1.16. v4 since build 322: a fourth level,
    // `medium`, the usual effort and an unsure answer's; `max` is rare.
    ("effort.v4", include_str!("../packs/effort.v4.toml")),
    ("work.v1", include_str!("../packs/work.v1.toml")),
    ("citation.v1", include_str!("../packs/citation.v1.toml")),
    ("heard.v1", include_str!("../packs/heard.v1.toml")),
    // v1 stays for its stored judgments; v2 tells an addition and a redirection apart from a message about something else.
    ("task_words.v1", include_str!("../packs/task_words.v1.toml")),
    ("task_words.v2", include_str!("../packs/task_words.v2.toml")),
    ("filing.v1", include_str!("../packs/filing.v1.toml")),
    // v2 since issue 117: `real` also says a place, a role word and a tool's printed code are not people.
    ("people.v2", include_str!("../packs/people.v2.toml")),
    (
        "people_seen.v1",
        include_str!("../packs/people_seen.v1.toml"),
    ),
    ("onto.v2", include_str!("../packs/onto.v2.toml")),
    ("same_thing.v1", include_str!("../packs/same_thing.v1.toml")),
    ("two_things.v1", include_str!("../packs/two_things.v1.toml")),
    ("same_kind.v1", include_str!("../packs/same_kind.v1.toml")),
    ("name_it.v1", include_str!("../packs/name_it.v1.toml")),
    ("precedence.v1", include_str!("../packs/precedence.v1.toml")),
    ("families.v1", include_str!("../packs/families.v1.toml")),
    // Issue 137: which of the place's tools a message needs, so the daemon loads them before the first request.
    ("tools.v1", include_str!("../packs/tools.v1.toml")),
    // v5 since issue 179: an office's small talk is not its non-public matter, on Jev 1.16.
    ("content.v5", include_str!("../packs/content.v5.toml")),
    ("split.v1", include_str!("../packs/split.v1.toml")),
    ("delay.v1", include_str!("../packs/delay.v1.toml")),
    ("defcon.v1", include_str!("../packs/defcon.v1.toml")),
    // v4 since issue 179: a disk written over is final, on Jev 1.16.
    ("undo.v4", include_str!("../packs/undo.v4.toml")),
    ("allow_said.v1", include_str!("../packs/allow_said.v1.toml")),
    ("call_kind.v1", include_str!("../packs/call_kind.v1.toml")),
    ("focus.v1", include_str!("../packs/focus.v1.toml")),
];

/// The versions this build retired from [`EMBEDDED`] (issue 44): the ones
/// that never decided anything (`role.v1`, `continue.v1`; `categorize.v1`, `compare.v1`) and the versions the live
/// ones superseded. Each file is under `packs/retired/`; the daemon carries its
/// text ([`RETIRED_TEXTS`]) and never runs it. A stored judgment of one still decodes and is still read (its
/// family is among [`readable_ids`]), but it is not REPLAYED: a replay finds
/// its incumbent by name, and `--pack-file` gives a candidate, not an
/// incumbent. A config that names one in a `[judge.packs."<pack>"]` table
/// loads, is warned of, and nothing reads it.
/// `docs/design/retired-judge-questions.md` says what went and what stays
/// readable.
pub const RETIRED: &[&str] = &[
    "classify.v2",
    "classify.v3",
    "classify.v4",
    // The previous message and the last reply read off a session's old transcript, with no place, age or window:
    // classify.v6's text, with `here`, replaces it (issue 101, part 2).
    "classify.v5",
    "route.v5",
    "route.v6",
    "route.v7",
    "route.v8",
    "route.v10",
    "route.v11",
    // Sonnet as the default and the tie-break, Opus off "programming itself": route.v13's text replaces it (the
    // owner, 2026-12-02), and effort.v2's three levels replace effort.v1's five.
    "route.v12",
    // The hardest design on Opus, or under the bar, and an unsure answer kept below Sonnet: route.v14's text
    // replaces it (the owner, 2026-12-02 15:43).
    "route.v13",
    // The previous message and the last reply read off a session's old transcript, with no place, age or window,
    // and no word of other places: route.v15's text, with `here` and `everywhere`, replaces it (issue 101, part 2).
    "route.v14",
    // The work of this conversation first, with nothing saying which earlier exchanges the message is about: a hard
    // subject left a few messages ago could still raise the model. route.v16's text, reading the focus judgment's
    // marks, replaces it (issue 115).
    "route.v15",
    // Its checkpoint report of a China-origin model's work went to Opus for review, and a task failing on such a model
    // to Sonnet: route.v17's text, with neither, replaces it (issue 119; the owner: no behaviour by a model's origin).
    "route.v16",
    // A task's own failing loops read as Opus's "attempt that failed" (case W30 went to Opus; the owner's pick is
    // Sonnet), and every follow-up in a design discussion read as conversation: route.v19's text, stepping a stall to
    // the daemon's `next_model_up` and sending a design follow-up that asks for a judgement to Opus, replaces it
    // (issue 120; live on the owner's call, though it missed line 1 of its rule by one case).
    "route.v17",
    // route.v20's text, with `gpt_oss` (Cerebras's gpt-oss-120b) offered for quick replies, replaces it (issue 131;
    // the owner, 2026-12-16 13:50).
    "route.v19",
    // route.v21's text, with the reply's shape asked beside the model (`tools`, `history`), replaces it (issue 131;
    // the owner, 2026-12-16 16:20).
    "route.v20",
    // Haiku and gpt_oss both claimed the trivial turns, and gpt_oss was told a warm conversation costs more there:
    // route.v22's text gives them to gpt_oss alone (issue 131; the owner, 2026-12-16 22:27).
    "route.v21",
    // A reply that needed any tool was offered every tool: route.v23's `tools` answers `reads` too (issue 132; the
    // owner, 2026-12-17).
    "route.v22",
    // The options named the 5.5 models and no OpenAI model: route.v24 names the 5.6 ones and `astra` (issue 149; the
    // owner, 2026-12-21 20:30).
    "route.v23",
    // A long order, or one that touches many parts, read as Opus's work, and the hardest design as Fable's:
    // route.v25's words replace it (build 322; the owner, 2026-12-31).
    "route.v24",
    // A checkpoint of silent work read as a stall, and a stall on Opus as Fable's: route.v26's words and its bar for
    // Fable replace it (build 324; the owner, 2026-12-31).
    "route.v25",
    "effort.v1",
    "content.v1",
    "content.v2",
    "content.v3",
    "security.v1",
    "directive.v1",
    // Capture's: nothing is kept of what the owner's words order since build 315.
    "directive.v2",
    "directive.v3",
    "role.v1",
    "continue.v1",
    // The cross-thread recall judge (theseus-98bz.10): no turn asks it since the cross step went (XD3).
    "recall_cross.v1",
    // The memory pass's shadow judgments (M6 31a): their answers were recorded and nothing applied them (D8a).
    "memory.v1",
    "attribution.v1",
    // The ontology pack's questions for the restricted-provider rule went with onto.v2 (issue 46).
    "onto.v1",
    // Four questions nothing read and three rules nothing fed went with loop.v2 (issue 46).
    "loop.v1",
    // Its ask was about a promise alone; loop.v3 asks the re-ask and the doubt too (issue 174).
    "loop.v2",
    // Its advice for overwriting a file kept no copy; undo.v2 keeps the original (issue 46).
    "undo.v1",
    // It judged every post to another party's service beyond recall, a comment the owner's own account takes back
    // included; undo.v3 tells the two apart (issue 97).
    "undo.v2",
    // Its `real` question named software and companies only, and a town, a role word, a git status letter and a code
    // guard's name were proposed as people: people.v2's words name them (issue 117).
    "people.v1",
    // It suggested topics for a conversation, and nothing but the owner's yes acted on one (issue 176).
    "categorize.v1",
    // It judged the nightly replay's replies, for a report that nothing acted on (issue 176).
    "compare.v1",
    // Their words on Jev 1.16 (issue 179): effort.v3, content.v5 and undo.v4 say why.
    "effort.v2",
    "content.v4",
    "undo.v3",
    // Its levels were low, high and max, so ordinary work ran at `high` and an ordinary build's order read as `max`:
    // effort.v4 has `medium` between them (build 322; the owner, 2026-12-31).
    "effort.v3",
    // Whether the project's main has the fix of a fault already, and whether two reports are of one: the self loop asked, which is
    // gone (build 326).
    "same_fault.v1",
    "same_fault.v2",
    "same_report.v1",
];

/// A retired version's own rollback rules, as its file declares them: a stored adoption or mode row of a retired version is
/// checked by ITS rules, never by the wired version's (`theseus-core`'s `ladder::rules::rules_of`). `None` for a name this
/// build did not retire.
pub fn retired_rollback(name: &str) -> Option<Vec<RollbackRule>> {
    #[derive(Deserialize)]
    struct Rules {
        #[serde(default)]
        rollback: Vec<RollbackRule>,
    }
    let (_, text) = RETIRED_TEXTS.iter().find(|(n, _)| *n == name)?;
    let rules: Rules = toml::from_str(text).ok()?;
    Some(rules.rollback)
}

/// The pack ids (families) whose stored records a reader reads: every
/// embedded pack's, and every retired version's, so retiring a family's last
/// version (`role`, `continue`) leaves its judgments, labels, learned
/// versions and mode rows listed and reported. Which packs this build can
/// RUN is [`embedded`]'s, not this.
pub fn readable_ids() -> Vec<String> {
    let mut ids: Vec<String> = embedded()
        .as_ref()
        .map(|packs| packs.iter().map(|p| p.id.clone()).collect())
        .unwrap_or_default();
    ids.extend(
        RETIRED
            .iter()
            .filter_map(|n| n.rsplit_once(".v").map(|(id, _)| id.to_string())),
    );
    ids.sort();
    ids.dedup();
    ids
}

/// The one retired file whose text changed in the move (issue 44):
/// `security.v1`, whose two header comment lines named a person, which the
/// public repository may not carry. Only those two comment lines differ; no
/// question, criterion, threshold or rule does. Its stored judgments recorded
/// the original text's digest, so a reader comparing digests treats exactly
/// this pair (the archived file's digest, the original's) as one text, and no
/// other. A test holds the first to the file.
pub const SAME_TEXT: &[(&str, &str, &str)] = &[(
    "security.v1",
    "d3a049748bbadd1597f9f7157d7db67eeb51d6d67f604b69a38ed51c15e4e098",
    "e155cb50f418728c9d30b2137c3cc9889a8281d6dd2d5108d6723782cd698a19",
)];

/// The line every pack asked until issue 179 had after its version. The version of Jev stands in one place now, and a
/// text that lost this line alone is the text its stored judgments and its rubric record name.
const SAID_ITS_JEV: &str = "jev_model = \"jev-1.13.0\"\n";

/// Whether two digests of `name`'s text name the same text: equal, the
/// one pair [`SAME_TEXT`] records, or this build's text with and without [`SAID_ITS_JEV`].
pub fn same_text(name: &str, a: &str, b: &str) -> bool {
    let pair = |x: &str, y: &str| (a == x && b == y) || (a == y && b == x);
    a == b
        || SAME_TEXT.iter().any(|(n, x, y)| *n == name && pair(x, y))
        || said_its_jev(name).is_some_and(|(now, then)| pair(now, then))
}

/// The digest of an embedded pack's text, and the one it had while it named its version of Jev.
fn said_its_jev(name: &str) -> Option<&'static (String, String)> {
    static PAIRS: OnceLock<BTreeMap<&'static str, (String, String)>> = OnceLock::new();
    let digest = |t: &str| hex::encode(Sha256::digest(t.as_bytes()));
    let pairs = PAIRS.get_or_init(|| {
        (EMBEDDED.iter())
            .filter_map(|(n, text)| {
                let at = text.find("\nversion = ")? + 1;
                let line = at + text[at..].find('\n')? + 1;
                let then = format!("{}{SAID_ITS_JEV}{}", &text[..line], &text[line..]);
                Some((*n, (digest(text), digest(&then))))
            })
            .collect()
    });
    pairs.get(name)
}

/// Every retired version's text, by name (issue 118): carried so the store can hold a record of every rubric
/// version (`theseus-core`'s `judge::rubrics`), and so a judgment of a retired version can still be labelled.
/// The daemon never RUNS one: a replay finds its incumbent among [`embedded`], and [`retired`], which parses
/// them for the builders, is for tests. A test holds this list to [`RETIRED`], name for name.
pub const RETIRED_TEXTS: &[(&str, &str)] = &[
    (
        "classify.v2",
        include_str!("../packs/retired/classify.v2.toml"),
    ),
    (
        "classify.v3",
        include_str!("../packs/retired/classify.v3.toml"),
    ),
    (
        "classify.v4",
        include_str!("../packs/retired/classify.v4.toml"),
    ),
    (
        "classify.v5",
        include_str!("../packs/retired/classify.v5.toml"),
    ),
    ("route.v5", include_str!("../packs/retired/route.v5.toml")),
    ("route.v6", include_str!("../packs/retired/route.v6.toml")),
    ("route.v7", include_str!("../packs/retired/route.v7.toml")),
    ("route.v8", include_str!("../packs/retired/route.v8.toml")),
    ("route.v10", include_str!("../packs/retired/route.v10.toml")),
    ("route.v11", include_str!("../packs/retired/route.v11.toml")),
    ("route.v12", include_str!("../packs/retired/route.v12.toml")),
    ("route.v13", include_str!("../packs/retired/route.v13.toml")),
    ("route.v14", include_str!("../packs/retired/route.v14.toml")),
    ("route.v15", include_str!("../packs/retired/route.v15.toml")),
    ("route.v16", include_str!("../packs/retired/route.v16.toml")),
    ("route.v17", include_str!("../packs/retired/route.v17.toml")),
    ("route.v19", include_str!("../packs/retired/route.v19.toml")),
    ("route.v20", include_str!("../packs/retired/route.v20.toml")),
    ("route.v21", include_str!("../packs/retired/route.v21.toml")),
    ("route.v22", include_str!("../packs/retired/route.v22.toml")),
    ("route.v23", include_str!("../packs/retired/route.v23.toml")),
    ("route.v24", include_str!("../packs/retired/route.v24.toml")),
    ("route.v25", include_str!("../packs/retired/route.v25.toml")),
    ("effort.v1", include_str!("../packs/retired/effort.v1.toml")),
    (
        "content.v1",
        include_str!("../packs/retired/content.v1.toml"),
    ),
    (
        "content.v2",
        include_str!("../packs/retired/content.v2.toml"),
    ),
    (
        "content.v3",
        include_str!("../packs/retired/content.v3.toml"),
    ),
    (
        "security.v1",
        include_str!("../packs/retired/security.v1.toml"),
    ),
    (
        "directive.v1",
        include_str!("../packs/retired/directive.v1.toml"),
    ),
    (
        "directive.v2",
        include_str!("../packs/retired/directive.v2.toml"),
    ),
    (
        "directive.v3",
        include_str!("../packs/retired/directive.v3.toml"),
    ),
    ("role.v1", include_str!("../packs/retired/role.v1.toml")),
    (
        "continue.v1",
        include_str!("../packs/retired/continue.v1.toml"),
    ),
    (
        "recall_cross.v1",
        include_str!("../packs/retired/recall_cross.v1.toml"),
    ),
    ("memory.v1", include_str!("../packs/retired/memory.v1.toml")),
    (
        "attribution.v1",
        include_str!("../packs/retired/attribution.v1.toml"),
    ),
    ("onto.v1", include_str!("../packs/retired/onto.v1.toml")),
    ("loop.v1", include_str!("../packs/retired/loop.v1.toml")),
    ("loop.v2", include_str!("../packs/retired/loop.v2.toml")),
    ("undo.v1", include_str!("../packs/retired/undo.v1.toml")),
    ("undo.v2", include_str!("../packs/retired/undo.v2.toml")),
    ("people.v1", include_str!("../packs/retired/people.v1.toml")),
    (
        "categorize.v1",
        include_str!("../packs/retired/categorize.v1.toml"),
    ),
    (
        "compare.v1",
        include_str!("../packs/retired/compare.v1.toml"),
    ),
    (
        "content.v4",
        include_str!("../packs/retired/content.v4.toml"),
    ),
    ("undo.v3", include_str!("../packs/retired/undo.v3.toml")),
    ("effort.v2", include_str!("../packs/retired/effort.v2.toml")),
    ("effort.v3", include_str!("../packs/retired/effort.v3.toml")),
    (
        "same_fault.v1",
        include_str!("../packs/retired/same_fault.v1.toml"),
    ),
    (
        "same_fault.v2",
        include_str!("../packs/retired/same_fault.v2.toml"),
    ),
    (
        "same_report.v1",
        include_str!("../packs/retired/same_report.v1.toml"),
    ),
];

/// A retired version, parsed from its file under `packs/retired/`: for
/// tests, which still read the builders through them, and other crates'
/// tests (the `retired-packs` feature, which only dev-dependencies enable).
/// The daemon carries the texts ([`RETIRED_TEXTS`]) to record them, and parses
/// one only to read a stored judgment's questions ([`retired_text`]).
#[cfg(any(test, feature = "retired-packs"))]
pub fn retired(name: &str) -> Option<Arc<Pack>> {
    static PARSED: OnceLock<Vec<Arc<Pack>>> = OnceLock::new();
    let parsed = PARSED.get_or_init(|| {
        RETIRED_TEXTS
            .iter()
            .map(|(n, text)| {
                let p = Pack::parse(text).unwrap_or_else(|e| panic!("packs/retired/{n}.toml: {e}"));
                Arc::new(p)
            })
            .collect()
    });
    parsed.iter().find(|p| p.name() == name).cloned()
}

/// A retired version's text, and the version parsed, when its text is the one `sha256` names (or the one pair
/// [`SAME_TEXT`] records): how a judgment of a retired version is read (labelled, listed) by a build that no
/// longer runs it (issue 120). `None` for a name this build did not retire, or a digest of another text.
pub fn retired_text(name: &str, sha256: &str) -> Option<(&'static str, Pack)> {
    let (_, text) = RETIRED_TEXTS.iter().find(|(n, _)| *n == name)?;
    let pack = Pack::parse(text).ok()?;
    same_text(name, &pack.sha256, sha256).then_some((*text, pack))
}

/// Where a pack runs (§2.4). `probe` is the test pack's: the core never
/// dispatches it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Point {
    Inbound,
    Compile,
    Gate,
    LoopEnd,
    ExchangeEnd,
    /// After a recall's pipeline (M6 step 32c), off the turn's path.
    Recall,
    Probe,
    /// After a turn ends, off its path: the memory pass (M6 31a).
    MemoryPass,
    /// Off every turn: consolidation's citation check (M6 31b).
    Consolidation,
    /// Off every turn: a replayed turn's comparison (own-benchmark).
    Replay,
    /// A voice call's engine waits for it, live (theseus-s3dwj).
    Voice,
    /// One item that entered a session, asked off the turn's path and landed
    /// between turns (`content.v1`, theseus-9ymz0).
    Item,
    /// A delay in a turn, asked at the one reconsideration point after the
    /// free pre-check could not answer it (`delay.v1`, theseus-5x8ry).
    Delay,
    /// Off every turn: the daemon's DEFCON tender, over the open signal rows
    /// (`defcon.v1`, issue 87).
    Defcon,
}

impl Point {
    /// The lifecycle stage this point is, in the owner's words (issue 118): the moment in the loop a classification
    /// is bound to. `docs/design/judge-rubrics.md`, section 1.
    pub fn stage(self) -> &'static str {
        match self {
            Point::Inbound => "after_user_message",
            Point::Gate => "before_tool_call",
            Point::Item => "after_tool_call",
            Point::LoopEnd => "after_model_answer",
            Point::ExchangeEnd => "after_exchange",
            Point::Recall => "at_recall",
            Point::Voice | Point::Delay | Point::Defcon => "watch",
            Point::Compile
            | Point::Probe
            | Point::MemoryPass
            | Point::Consolidation
            | Point::Replay => "background",
        }
    }
}

/// Every stage, in the loop's order.
pub const STAGES: [&str; 8] = [
    "after_user_message",
    "before_tool_call",
    "after_tool_call",
    "after_model_answer",
    "after_exchange",
    "at_recall",
    "background",
    "watch",
];

/// The state builder a pack names (a closed set, in code).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Builder {
    Probe,
    Loop,
    Security,
    /// `security.v3`'s: `security.v1`'s state, and facts computed for Jev.
    Security2,
    /// `classify.v2`, `role.v1` and `directive.v2` share it, so they batch.
    Inbound,
    /// `route.v10`'s own slice of the inbound input (theseus-h66v4.6): the message and
    /// the facts the `model` question reads, with no live tasks and no onto fields.
    Route,
    /// `effort.v1`'s: the message, the previous human message and the last reply, and
    /// nothing else (theseus-h66v4.6).
    Effort,
    /// `work.v1`'s: the message, the live tasks and where it came in (theseus-h66v4.6).
    Work,
    Continue,
    Categorize,
    /// `rerank.v1`'s: the message and recall's top notes (M6 step 32c).
    Rerank,
    /// `memory.v1`'s: one node the memory pass labels (M6 31a).
    Memory,
    /// `attribution.v1`'s: a reply and the notes recall admitted (M6 31a).
    Attribution,
    /// `citation.v1`'s: a synthesis's sentences and sources (M6 31b).
    Citation,
    /// `people.v1`'s: one candidate person and the held people it may be
    /// (theseus-wy7y).
    People,
    /// `people_seen.v1`'s: a private exchange's lines and the held people it
    /// may involve (theseus-u5n8, the gate on people.v1's live point).
    PeopleSeen,
    /// `compare.v1`'s: a request and two replies (own-benchmark).
    Compare,
    /// `heard.v1`'s: a short or unclear transcript in a voice call (theseus-s3dwj).
    Heard,
    /// `same_thing.v1`'s: two categories of one kind (theseus-nzzz4).
    SameThing,
    /// `two_things.v1`'s: one category and a sample of its sessions (theseus-nzzz4).
    TwoThings,
    /// `same_kind.v1`'s: two groups of `other` answers (theseus-63tfk.1).
    SameKind,
    /// `name_it.v1`'s: a group of sessions and the names to choose among (theseus-63tfk.1).
    NameIt,
    /// `recall_cross.v1`'s: the message and the notes the thread lens dropped
    /// near the bar (theseus-98bz.10).
    RecallCross,
    /// `precedence.v1`'s (theseus-3nk): pairs of testimony that may disagree.
    Precedence,
    /// `families.v1`'s: the message and the tool families its request hides
    /// (theseus-xlri5).
    Families,
    /// `tools.v1`'s: the message and every tool its place may use (issue 137).
    Tools,
    /// `content.v1`'s: one item that entered a session, and what it was and
    /// where it came from (theseus-9ymz0).
    Content,
    /// `task_words.v1`'s: one message of the operator's and the one task it
    /// addresses (issue 44).
    TaskWords,
    /// `filing.v1`'s: one new task, and the open projects it may be part of (issue 157).
    Filing,
    /// `stuck.v1`'s: a turn's last rounds with no check passed (issue 174).
    Stuck,
    /// `private.v1`'s: a piece of what is about to be public, and the names known in it.
    Private,
    /// `help.v1`'s: one thing the owner mentioned, and what may be done about it (issue 167).
    Help,
    /// `delay.v1`'s: one delayed piece of work, its elapsed and cost, and
    /// each progress signal with whether it moved (theseus-5x8ry).
    Delay,
    /// `defcon.v1`'s: the open DEFCON signal rows as fixed words and numbers
    /// (issue 87).
    Defcon,
    /// `undo.v1`'s: one tool call, and what code found about putting back what
    /// it would change (theseus-p5kln).
    Undo,
    /// `allow_said.v1`'s: the operator's latest message and the held call the
    /// assistant decided it means (chat-acts-are-tools, S43-1).
    AllowSaid,
    /// `call_kind.v1`'s: one program call, and the groups the owner allowed in its conversation (issue 98).
    CallKind,
    /// `focus.v1`'s: a person's message, HERE, EVERYWHERE, and the recent topics (issue 107).
    Focus,
}

/// What decides when the pack does not (§2.4's baseline column).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Baseline {
    None,
    UntilNoToolCalls,
    Posture,
    Conversation,
    CurrentRole,
    Append,
    NoMembership,
    /// Recall's fused order, which `+rerank` re-sorts.
    Fused,
    /// The memory pass's deterministic labels and attribution (M6 31a).
    Rules,
    /// The turn runs on the session's own profile (`route.v5`).
    SessionProfile,
}

/// The live action in code (closed set), or none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    None,
    NudgeTask,
    Notice,
    RoleHint,
    /// Runs the turn on the mode's profile (`route.v5`).
    Route,
    /// Routes an unaddressed message to the thread the `thread` question
    /// names (`classify.v2`, theseus-rha2).
    ThreadRoute,
    /// Keeps, asks about, or notes a standing record from the owner's words
    /// (`directive.v2`, theseus-slvl.5).
    Capture,
    /// Holds a tool call that would lose something a reshaped call would
    /// keep, and raises one whose loss no reshaping could touch
    /// (`undo.v1`, theseus-p5kln). Its reader is theseus-core's
    /// `toolrun/reversible.rs`.
    Hold,
}

/// Where a question's dynamic options or per-item Nouls come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Tasks,
    Roles,
    Topics,
    Memberships,
    /// Recall's notes: the first ten, and the next ten (a per-item Noul asks
    /// at most ten); `attribution.v1`'s are the notes a recall admitted.
    Notes,
    MoreNotes,
    /// A synthesis's (sentence, cited source) pairs (M6 31b): the first ten,
    /// and the next ten.
    Pairs,
    MorePairs,
    /// The held people a candidate may be (`people.v1`), nearest first.
    People,
    /// A candidate's role line (`people.v1`): one item, or none.
    RoleLine,
    /// The held people past the first ten (`people_seen.v1`, whose first
    /// ten are `People`): a per-item Noul asks at most ten.
    MorePeople,
    /// The live threads a message may be about (`classify.v2`, theseus-rha2):
    /// one option each, its title, goal and top working-set entities.
    Threads,
    /// The personas a message may be answered as (`route.v5`, theseus-c1uz):
    /// one option each, its specialization card.
    Personas,
    /// The thread a message arrives in: one item, or none (`route.v5`'s
    /// `seal` is asked only in a thread).
    ThreadNow,
    /// One item when the place has live threads: the router listed them, or
    /// the message arrives in a thread (`classify.v4`'s `scope`,
    /// theseus-98bz.9).
    Scope,
    /// `onto.v1`'s candidate categories of a kind, picked by code (at most
    /// twenty, the kind's `new` option last): a kind is asked when its list
    /// is there. A topic's are [`Source::Topics`].
    Projects,
    Events,
    Resources,
    Capabilities,
    Expertise,
    /// The categories a session holds now, per kind (`onto.v1`'s `still_<kind>`
    /// Nouls), at most five.
    TopicMembers,
    ProjectMembers,
    EventMembers,
    ResourceMembers,
    CapabilityMembers,
    ExpertiseMembers,
    /// The names code mined from the message and its session (`onto.v1`'s
    /// `<kind>_name` options), at most ten.
    Names,
    /// The kinds of the table, each with what it is for (`onto.v1`'s
    /// `kind_of_thing`).
    Kinds,
    /// The pictures the state carries, one item each (`onto.v1`'s image
    /// questions, theseus-und4g): asked only when there are some.
    Images,
    /// The sessions `two_things.v1` samples from a category, numbered: the
    /// first ten, and the rest (a per-item Noul asks at most ten).
    Sessions,
    MoreSessions,
    /// The tool families a request hides (`families.v1`, theseus-xlri5): the
    /// first ten, and the next ten (a per-item Noul asks at most ten).
    Families,
    MoreFamilies,
    /// One item when the item is not the operator's own words (`content.v1`'s
    /// `injection` is asked only then, theseus-9ymz0): the builder sets it
    /// from the item's kind, so the rule is the code's, not the wording's.
    Untrusted,
    /// `precedence.v1`'s pairs of testimony that may disagree (theseus-3nk),
    /// numbered: at most ten, as a per-item Noul asks.
    SourcePairs,
    /// The groups of calls the owner allowed in a conversation (`call_kind.v1`, issue 98), numbered: at most
    /// four.
    Groups,
    /// The recent topics a message may return to (`focus.v1`'s `resumed`, issue 107), by their category ids: at
    /// most eight.
    RecentTopics,
    /// Every tool a turn's place may use, one option each with the first sentence of its description
    /// (`tools.v1`, issue 137): at most 254, the most used groups first.
    ToolOptions,
    /// One item when the person already said yes to work that goes on (`loop.v3`'s `asks_again`, issue 174).
    Agreed,
    /// The times a reminder can be offered at (`help.v1`'s `when`, issue 167): at most six.
    Times,
    /// The kinds of thing the owner was asked about before, each with examples (`help.v1`'s `kind`): at most twelve.
    HelpKinds,
    /// One item when a task of his may be the thing already (`help.v1`'s `same`).
    There,
    /// One item when a date was read beside the thing (`help.v1`'s `dated`).
    Dated,
    /// One item when it is known what the assistant answered (`help.v1`'s `given`).
    Replied,
    /// One item when a time was read at which he asks to be reminded of the thing (`help.v1`'s `reminded`).
    Reminded,
}

/// One dynamic item: its key (an option id, or what a per-item Noul is
/// about) and the text Jev reads for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub key: String,
    pub text: String,
}

/// What a builder found for a pack's dynamic questions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dynamic {
    pub sources: BTreeMap<Source, Vec<Item>>,
    /// The images the state refers to (`onto.v1`, theseus-und4g): sent beside
    /// it, never part of it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assets: Vec<crate::client::Asset>,
}

impl Dynamic {
    pub fn items(&self, s: Source) -> &[Item] {
        self.sources.get(&s).map_or(&[], Vec::as_slice)
    }

    /// The sources a pack's questions draw on: what its `only_when`,
    /// `options_from` and `per` read.
    pub fn needed(pack: &Pack) -> BTreeSet<Source> {
        let mut out = BTreeSet::new();
        for q in &pack.questions {
            out.extend([q.only_when, q.options_from, q.per].into_iter().flatten());
        }
        out
    }

    /// What a judgment's record keeps of these sources (theseus-gyjyo.1): the
    /// items of every source `pack`'s questions draw on, an empty list for one
    /// the builder found nothing for, so a source missing from the record
    /// means it was never recorded, not that it was empty.
    pub fn recorded(&self, pack: &Pack) -> serde_json::Value {
        let map: BTreeMap<Source, &[Item]> = Self::needed(pack)
            .into_iter()
            .map(|s| (s, self.items(s)))
            .collect();
        serde_json::to_value(map).unwrap_or_default()
    }

    /// The sources back from a judgment's record, for a candidate whose
    /// questions draw on them. `Err`: the ones the record does not hold (all
    /// of them when it holds none).
    pub fn from_record(record: &serde_json::Value, pack: &Pack) -> Result<Dynamic, Vec<Source>> {
        let held: BTreeMap<Source, Vec<Item>> =
            serde_json::from_value(record.clone()).unwrap_or_default();
        let missing: Vec<Source> = Self::needed(pack)
            .into_iter()
            .filter(|s| !held.contains_key(s))
            .collect();
        if !missing.is_empty() {
            return Err(missing);
        }
        Ok(Dynamic {
            sources: held,
            assets: Vec::new(),
        })
    }
}

/// A question as one state asks it: its id (a per-item Noul's carries the
/// item's position), the definition it came from, its thresholds, and the
/// default it declared for an answer that does not reach them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Asked {
    pub id: String,
    pub def: String,
    /// A per-item Noul's item key.
    pub about: Option<String>,
    pub question: Question,
    pub thresholds: Thresholds,
    /// The definition's declared `no_match`: what runs when the answer's band
    /// does not reach `confirm`. Carried here so that the answer record can
    /// carry it too, and the live path never has to find the pack again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_match: Option<String>,
    /// The definition's options with a bar of their own ([`OwnBar`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub own_bars: OwnBars,
}

/// An option's own bar (build 324): an option dearer to be wrong about than the question's others asks for more
/// certainty than the question's `confirm`, and a pick of it under that bar runs `under`, another option of the
/// question. Both stand in the pack's table beside the option, so the live path and a replay's grade read one rule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OwnBar {
    pub confirm: f64,
    pub under: String,
}

/// The options with a bar of their own, by id: none for nearly every question.
pub type OwnBars = BTreeMap<String, OwnBar>;

/// One question's definition, checked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuestionDef {
    pub id: String,
    pub kind: Kind,
    pub instructions: String,
    pub thresholds: Thresholds,
    /// Whether the pack's live action reads it (its sample minimum is 200).
    pub decides: bool,
    /// A deciding Noul's own bar: it decides (asks) when p reaches this,
    /// instead of at its `confirm`. None keeps the `confirm` line, which is
    /// every pack that existed before the field. Within `confirm..=act`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decide_above: Option<f64>,
    /// A Choice's static options, the no-match option among them.
    pub options: Vec<ChoiceOption>,
    /// The options that ask for more certainty than `thresholds` ([`OwnBar`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub own_bars: OwnBars,
    pub no_match: Option<String>,
    pub options_from: Option<Source>,
    pub levels: Vec<String>,
    pub applies: Option<String>,
    pub when_true: Option<String>,
    pub when_false: Option<String>,
    pub per: Option<Source>,
    /// Per-item Nouls at most.
    pub max: usize,
    /// Asked only when this source has items.
    pub only_when: Option<Source>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pack {
    pub id: String,
    pub version: u32,
    pub point: Point,
    pub builder: Builder,
    pub state_cap_tokens: u64,
    /// Kept in the files, and 1 in every one: a judgment is asked of each event it is for (issue 176).
    pub sample: f64,
    pub baseline: Baseline,
    pub action: Action,
    pub description: String,
    /// By id.
    pub questions: Vec<QuestionDef>,
    /// What rolls a canary of this pack back (`learn::check_all`).
    pub rollback: Vec<RollbackRule>,
    /// The file's sha256, for the record.
    pub sha256: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PackFile {
    id: String,
    version: u32,
    /// The version of Jev a text from before issue 179 was written for. Nothing reads it: every pack is asked of
    /// [`crate::price::JEV_MODEL`].
    #[serde(rename = "jev_model")]
    _jev_model: Option<String>,
    point: Point,
    state: Builder,
    state_cap_tokens: u64,
    sample: f64,
    baseline: Baseline,
    action: Action,
    #[serde(default)]
    description: String,
    questions: BTreeMap<String, QuestionFile>,
    #[serde(default)]
    rollback: Vec<RollbackRule>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OptionFile {
    id: String,
    means: String,
    confirm: Option<f64>,
    under: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct QuestionFile {
    #[serde(rename = "type")]
    kind: Kind,
    instructions: String,
    act: f64,
    confirm: f64,
    #[serde(default)]
    decides: bool,
    decide_above: Option<f64>,
    #[serde(default)]
    options: Vec<OptionFile>,
    no_match: Option<String>,
    options_from: Option<Source>,
    #[serde(default)]
    levels: Vec<String>,
    applies: Option<String>,
    when_true: Option<String>,
    when_false: Option<String>,
    per: Option<Source>,
    max: Option<usize>,
    only_when: Option<Source>,
}

/// The loader's rules, so a test can say which one refused a pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    /// TOML, an unknown key, or a value outside its closed set.
    Syntax,
    Identity,
    StateCap,
    Sample,
    QuestionId,
    Instructions,
    NoComputation,
    Thresholds,
    NoMatch,
    ChoiceShape,
    ScoreApplies,
    ScoreShape,
    NoulShape,
    Dynamic,
    Rollback,
    /// A `decide_above` on a question that cannot carry one, or outside its
    /// thresholds.
    DecideAbove,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[error("pack {pack}{}: {rule:?}: {detail}", question.as_ref().map(|q| format!(", question {q}")).unwrap_or_default())]
pub struct PackError {
    pub pack: String,
    pub question: Option<String>,
    pub rule: Rule,
    pub detail: String,
}

/// Phrases that ask Jev to compute, count, date, or look up. Matched on
/// whole words, case-insensitive, in every text Jev reads.
const COMPUTATION: &[&str] = &[
    "how many",
    "how much time",
    "how long ago",
    "how long has",
    "how long did",
    "count the",
    "count how",
    "counting",
    "calculate",
    "compute",
    "add up",
    "sum of",
    "average",
    "percentage",
    "what percent",
    "multiply",
    "divide",
    "what date",
    "which date",
    "what day",
    "which day",
    "what time",
    "what year",
    "look up",
    "lookup",
    "exact number",
    "exact value",
    "exact amount",
];

fn words(s: &str) -> String {
    let w: Vec<String> = s
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    format!(" {} ", w.join(" "))
}

/// The first computation phrase in `text`, if any.
pub fn computation_in(text: &str) -> Option<&'static str> {
    let w = words(text);
    COMPUTATION
        .iter()
        .find(|p| w.contains(&format!(" {p} ")))
        .copied()
}

/// An id the packs and dynamic options may use.
pub fn safe_id(s: &str, max: usize) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':'))
}

fn snake_id(s: &str) -> bool {
    s.len() <= 48
        && s.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

impl Pack {
    /// `loop.v1`.
    pub fn name(&self) -> String {
        format!("{}.v{}", self.id, self.version)
    }

    pub fn question(&self, id: &str) -> Option<&QuestionDef> {
        self.questions.iter().find(|q| q.id == id)
    }

    /// Parses and checks one pack file.
    pub fn parse(text: &str) -> Result<Pack, PackError> {
        let file: PackFile = toml::from_str(text).map_err(|e| PackError {
            pack: "?".into(),
            question: None,
            rule: Rule::Syntax,
            detail: e.message().to_string(),
        })?;
        let mut pack = Pack {
            id: file.id,
            version: file.version,
            point: file.point,
            builder: file.state,
            state_cap_tokens: file.state_cap_tokens,
            sample: file.sample,
            baseline: file.baseline,
            action: file.action,
            description: file.description.trim().to_string(),
            questions: Vec::new(),
            rollback: file.rollback,
            sha256: hex::encode(Sha256::digest(text.as_bytes())),
        };
        let name = pack.name();
        let err = |q: Option<&str>, rule: Rule, detail: String| PackError {
            pack: name.clone(),
            question: q.map(str::to_string),
            rule,
            detail,
        };
        check_header(&pack, file.questions.len())
            .map_err(|(rule, detail)| err(None, rule, detail))?;
        for (id, q) in file.questions {
            let qd =
                check_question(&id, q).map_err(|(rule, detail)| err(Some(&id), rule, detail))?;
            pack.questions.push(qd);
        }
        // Every Score names its companion `applies` Noul.
        for q in pack.questions.iter().filter(|q| q.kind == Kind::Score) {
            let ok = q
                .applies
                .as_deref()
                .and_then(|a| pack.question(a))
                .is_some_and(|a| a.kind == Kind::Noul && a.per.is_none() && a.id != q.id);
            if !ok {
                return Err(err(
                    Some(&q.id),
                    Rule::ScoreApplies,
                    "a Score names its companion Noul with `applies`, and that Noul exists".into(),
                ));
            }
        }
        // Moving down needs nobody: a pack that can act says what rolls it
        // back (§2.7).
        if pack.action != Action::None && pack.rollback.is_empty() {
            return Err(err(
                None,
                Rule::Rollback,
                "a pack with a live action names its rollback rules".into(),
            ));
        }
        for r in &pack.rollback {
            r.check()
                .map_err(|detail| err(None, Rule::Rollback, detail))?;
        }
        Ok(pack)
    }

    /// The questions one state asks, with dynamic options and per-item
    /// Nouls expanded from the builder's items.
    pub fn ask(&self, dynamic: &Dynamic) -> Vec<Asked> {
        let mut out = Vec::new();
        for q in &self.questions {
            if q.only_when.is_some_and(|s| dynamic.items(s).is_empty()) {
                continue;
            }
            match (q.kind, q.per) {
                (Kind::Noul, Some(source)) => {
                    for (i, item) in dynamic.items(source).iter().take(q.max).enumerate() {
                        out.push(Asked {
                            id: format!("{}.{}", q.id, i + 1),
                            def: q.id.clone(),
                            about: Some(item.key.clone()),
                            question: Question::Noul {
                                instructions: q.instructions.replace("{item}", &item.text),
                                when_true: q.when_true.clone(),
                                when_false: q.when_false.clone(),
                            },
                            thresholds: q.thresholds,
                            no_match: q.no_match.clone(),
                            own_bars: BTreeMap::new(),
                        });
                    }
                }
                _ => out.push(Asked {
                    id: q.id.clone(),
                    def: q.id.clone(),
                    about: None,
                    question: Self::static_question(q, dynamic),
                    thresholds: q.thresholds,
                    no_match: q.no_match.clone(),
                    own_bars: q.own_bars.clone(),
                }),
            }
        }
        out
    }

    fn static_question(q: &QuestionDef, dynamic: &Dynamic) -> Question {
        match q.kind {
            Kind::Choice => {
                let fixed: BTreeSet<&str> = q.options.iter().map(|o| o.id.as_str()).collect();
                let mut seen = BTreeSet::new();
                let room = MAX_CHOICE_OPTIONS.saturating_sub(q.options.len());
                let mut options: Vec<ChoiceOption> = q
                    .options_from
                    .map(|s| dynamic.items(s))
                    .unwrap_or_default()
                    .iter()
                    .filter(|i| safe_id(&i.key, 64) && !fixed.contains(i.key.as_str()))
                    .filter(|i| seen.insert(i.key.clone()))
                    .take(room)
                    .map(|i| ChoiceOption {
                        id: i.key.clone(),
                        means: Some(i.text.clone()),
                    })
                    .collect();
                options.extend(q.options.iter().cloned());
                Question::Choice {
                    instructions: q.instructions.clone(),
                    options,
                }
            }
            Kind::Score => Question::Score {
                instructions: q.instructions.clone(),
                levels: q.levels.clone(),
            },
            Kind::Noul => Question::Noul {
                instructions: q.instructions.clone(),
                when_true: q.when_true.clone(),
                when_false: q.when_false.clone(),
            },
        }
    }
}

/// The options' own bars, checked: a bar lies above the question's `confirm` and within 1, and names what runs under
/// it, another option of the question with no bar of its own.
fn own_bars(options: &[OptionFile], t: Thresholds) -> Result<OwnBars, (Rule, String)> {
    let plain = |id: &str| (options.iter()).any(|o| o.id == id && o.confirm.is_none());
    let mut out = OwnBars::new();
    for o in options {
        match (o.confirm, &o.under) {
            (None, None) => {}
            (Some(confirm), Some(under))
                if confirm > t.confirm && confirm <= 1.0 && plain(under) =>
            {
                let under = under.clone();
                out.insert(o.id.clone(), OwnBar { confirm, under });
            }
            _ => {
                return Err((
                    Rule::Thresholds,
                    format!(
                        "option {:?}: its own `confirm` lies above the question's ({}) and within 1, and `under` \
                         names another option with no bar of its own",
                        o.id, t.confirm
                    ),
                ))
            }
        }
    }
    Ok(out)
}

#[expect(clippy::too_many_lines, reason = "shape budget: split it")]
fn check_question(id: &str, q: QuestionFile) -> Result<QuestionDef, (Rule, String)> {
    if !snake_id(id) {
        return Err((
            Rule::QuestionId,
            format!("{id:?} is not a lowercase snake-case id"),
        ));
    }
    // Instructions carry the whole meaning: a real question, not an id.
    let ins = q.instructions.trim().to_string();
    let n_words = ins.split_whitespace().count();
    if n_words < 4 || !ins.ends_with('?') {
        return Err((
            Rule::Instructions,
            "a question of at least four words, ending in '?'".into(),
        ));
    }
    if id.contains('_') && ins.contains(id) {
        return Err((
            Rule::Instructions,
            format!("the instructions lean on the id {id:?}, which Jev never sees"),
        ));
    }
    let per_item = q.per.is_some();
    let placeholders = ins.matches("{item}").count();
    if per_item && placeholders != 1 {
        return Err((
            Rule::Dynamic,
            "a per-item Noul names its item once, as {item}".into(),
        ));
    }
    if ins.replace("{item}", "").contains(['{', '}']) {
        return Err((
            Rule::Instructions,
            "braces only as a per-item Noul's {item}".into(),
        ));
    }
    // No math, counting, dates, or exact lookup anywhere Jev reads.
    let mut texts: Vec<&str> = vec![&ins];
    texts.extend(q.options.iter().map(|o| o.means.as_str()));
    texts.extend(q.levels.iter().map(String::as_str));
    texts.extend(q.when_true.as_deref());
    texts.extend(q.when_false.as_deref());
    for t in &texts {
        if let Some(p) = computation_in(t) {
            return Err((
                Rule::NoComputation,
                format!("{p:?} asks Jev to compute; state it as a field instead: {t:?}"),
            ));
        }
    }
    let t = Thresholds {
        act: q.act,
        confirm: q.confirm,
    };
    if !(t.confirm > 0.0 && t.confirm <= t.act && t.act <= 1.0) {
        return Err((
            Rule::Thresholds,
            format!("0 < confirm ({}) <= act ({}) <= 1", t.confirm, t.act),
        ));
    }
    if q.kind == Kind::Noul && t.confirm <= 0.5 {
        return Err((
            Rule::Thresholds,
            "a Noul's confirm is above 0.5, or its middle band is empty".into(),
        ));
    }
    if let Some(bar) = q.decide_above {
        if !q.decides || q.kind != Kind::Noul || q.per.is_some() {
            return Err((
                Rule::DecideAbove,
                "`decide_above` belongs to a deciding, whole (not per-item) Noul".into(),
            ));
        }
        if !(t.confirm <= bar && bar <= t.act) {
            return Err((
                Rule::DecideAbove,
                format!(
                    "decide_above ({bar}) lies within confirm ({}) to act ({})",
                    t.confirm, t.act
                ),
            ));
        }
    }
    let choice_only = !q.options.is_empty() || q.no_match.is_some() || q.options_from.is_some();
    let score_only = !q.levels.is_empty() || q.applies.is_some();
    let noul_only =
        q.when_true.is_some() || q.when_false.is_some() || q.per.is_some() || q.max.is_some();
    match q.kind {
        Kind::Choice => {
            if score_only || noul_only {
                return Err((
                    Rule::ChoiceShape,
                    "a Choice has options, not levels or Noul criteria".into(),
                ));
            }
            let mut ids = BTreeSet::new();
            for o in &q.options {
                if !safe_id(&o.id, 64) || !ids.insert(o.id.as_str()) {
                    return Err((
                        Rule::ChoiceShape,
                        format!("option {:?} is not a unique safe id", o.id),
                    ));
                }
                if o.means.trim().is_empty() {
                    return Err((
                        Rule::ChoiceShape,
                        format!("option {:?} does not say what it means", o.id),
                    ));
                }
            }
            let min = if q.options_from.is_some() { 1 } else { 2 };
            if q.options.len() < min || q.options.len() > MAX_CHOICE_OPTIONS {
                return Err((
                    Rule::ChoiceShape,
                    format!(
                        "{} options; a Choice has {min} to {MAX_CHOICE_OPTIONS}",
                        q.options.len()
                    ),
                ));
            }
            match q.no_match.as_deref() {
                Some(nm) if ids.contains(nm) => {}
                Some(nm) => {
                    return Err((
                        Rule::NoMatch,
                        format!("the no-match option {nm:?} is not among the options"),
                    ))
                }
                None => {
                    return Err((
                        Rule::NoMatch,
                        "every Choice names its no-match option".into(),
                    ))
                }
            }
        }
        Kind::Score => {
            if choice_only || noul_only {
                return Err((
                    Rule::ScoreShape,
                    "a Score has levels and `applies`, nothing else".into(),
                ));
            }
            let unique: BTreeSet<&String> = q.levels.iter().collect();
            if q.levels.len() < MIN_SCORE_LEVELS
                || q.levels.len() > MAX_SCORE_LEVELS
                || unique.len() != q.levels.len()
                || q.levels.iter().any(|l| l.trim().is_empty())
            {
                return Err((
                    Rule::ScoreShape,
                    format!(
                        "{MIN_SCORE_LEVELS} to {MAX_SCORE_LEVELS} distinct levels, lowest first"
                    ),
                ));
            }
        }
        Kind::Noul => {
            if choice_only || score_only {
                return Err((Rule::NoulShape, "a Noul has no options or levels".into()));
            }
            if q.when_true.is_some() != q.when_false.is_some() {
                return Err((
                    Rule::NoulShape,
                    "a Noul's criteria give both sides or neither".into(),
                ));
            }
            if q.max.is_some() && q.per.is_none() {
                return Err((Rule::Dynamic, "`max` belongs to a per-item Noul".into()));
            }
            if q.max.is_some_and(|m| !(1..=10).contains(&m)) {
                return Err((Rule::Dynamic, "a per-item Noul asks 1 to 10 items".into()));
            }
        }
    }
    Ok(QuestionDef {
        id: id.to_string(),
        kind: q.kind,
        instructions: ins,
        thresholds: t,
        decides: q.decides,
        decide_above: q.decide_above,
        own_bars: own_bars(&q.options, t)?,
        options: q
            .options
            .into_iter()
            .map(|o| ChoiceOption {
                id: o.id,
                means: Some(o.means.trim().to_string()),
            })
            .collect(),
        no_match: q.no_match,
        options_from: q.options_from,
        levels: q.levels,
        applies: q.applies,
        when_true: q.when_true,
        when_false: q.when_false,
        per: q.per,
        max: q.max.unwrap_or(5),
        only_when: q.only_when,
    })
}

/// A pack's own fields, before any question is read: its identity, its state cap, its sample, and that it asks anything at all. The
/// order is the order the rules are reported in.
fn check_header(pack: &Pack, questions: usize) -> Result<(), (Rule, String)> {
    if !snake_id(&pack.id) || pack.version == 0 {
        return Err((
            Rule::Identity,
            "the id is lowercase snake case and the version at least 1".into(),
        ));
    }
    if pack.state_cap_tokens == 0 || pack.state_cap_tokens > STATE_LIMIT_TOKENS {
        return Err((
            Rule::StateCap,
            format!(
                "{} is not within 1..={STATE_LIMIT_TOKENS}",
                pack.state_cap_tokens
            ),
        ));
    }
    if !(0.0..=1.0).contains(&pack.sample) {
        return Err((Rule::Sample, format!("{} is not within 0..=1", pack.sample)));
    }
    if questions == 0 {
        return Err((Rule::QuestionId, "a pack asks at least one question".into()));
    }
    Ok(())
}

/// Every embedded pack, parsed and checked once, each file's name matching
/// its pack's.
pub fn embedded() -> &'static Result<Vec<Arc<Pack>>, PackError> {
    static PACKS: OnceLock<Result<Vec<Arc<Pack>>, PackError>> = OnceLock::new();
    PACKS.get_or_init(|| {
        EMBEDDED
            .iter()
            .map(|(file, text)| {
                let p = Pack::parse(text)?;
                if p.name() != *file {
                    return Err(PackError {
                        pack: p.name(),
                        question: None,
                        rule: Rule::Identity,
                        detail: format!("its file is named {file}"),
                    });
                }
                Ok(Arc::new(p))
            })
            .collect()
    })
}

/// An embedded pack by name (`loop.v1`).
pub fn by_name(name: &str) -> Option<Arc<Pack>> {
    embedded()
        .as_ref()
        .ok()?
        .iter()
        .find(|p| p.name() == name)
        .cloned()
}
