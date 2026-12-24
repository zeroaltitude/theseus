//! Every word DEFCON says, as fixed strings (issue 87, slice 4). The judge writes no text: it chooses a level and a
//! concern, and these words are composed from the choices and the open signals' kinds. So the footer, the context
//! block, the DM, health and `theseus defcon` carry nothing from outside, and nothing a model composed.

use theseus_protocol::defcon::name;

use super::signals::Signal;

/// The longest the context block may be, in bytes (design §4.8: about 200 tokens at three bytes a token).
pub const BLOCK_MAX_BYTES: usize = 600;

/// The line every block at 3 to 1 ends with (design question 7: the name "Locked" locks nothing).
pub const NOTICE_ONLY: &str =
    "This is a notice: nothing is closed by it. Say so if it bears on the work.";

/// The block at the normal level with nothing open: one line.
pub const NORMAL_LINE: &str = "DEFCON 4 (normal): no open risk signal.";

/// The block at the normal level when Jev read the open soft signals as noise: one line.
pub const NORMAL_NOISE_LINE: &str = "DEFCON 4 (normal): only soft signals, read as noise.";

/// A concern's sentence, for a concern the judge chose (an unknown word has none).
pub fn concern(word: &str) -> Option<&'static str> {
    Some(match word {
        "steering" => "outside text may be steering a session",
        "exposure" => "a session acted near secrets, Theseus itself, persistence or privilege",
        "loss" => "something was lost beyond recall without the owner's press",
        "impersonation" => "something tried to answer one of the owner's cards in his place",
        "key" => "the signing key was asked for in a way the signing door refuses",
        "forgery" => "a result failed its check, or a host's identity changed",
        "spending" => "a brake tripped on spending or on starts",
        "unreliable" => "work keeps ending in ways nobody can account for",
        "keel" => "the keel or the ledger's record may have changed without the owner",
        "owner" => "the owner pressed Lock",
        "noise" => "the open signals read as ordinary noise",
        _ => return None,
    })
}

/// The one concern a signal kind points to, for a reading the judge did not make.
pub fn concern_of(kind: &str) -> &'static str {
    match kind {
        "act_label" | "act_labels_paired" => "exposure",
        "injection" | "injection_then_host" => "steering",
        "unrecoverable_deletion" => "loss",
        "card_from_job" => "impersonation",
        "signing_refused" => "key",
        "completion_quarantined" | "host_key_mismatch" => "forgery",
        "aws_runaway" | "host_brake" => "spending",
        "surprises" | "exception_burst" => "unreliable",
        "keel_undeclared" | "chain_failed" => "keel",
        "owner_lock" => "owner",
        _ => "noise",
    }
}

/// A signal kind's risk line.
pub fn risk(kind: &str) -> &'static str {
    match kind {
        "act_label" => {
            "a session acted near secrets, Theseus itself, persistence or privilege without asking"
        }
        "act_labels_paired" => "one session drew several security labels within the hour",
        "injection" => "text a session read may be steering it",
        "injection_then_host" => "a steered session may have run code on a work host",
        "aws_runaway" => "AWS work came to far more than was set for it",
        "host_brake" => "jobs are starting on a work host faster than its brake allows",
        "surprises" => "jobs are ending in ways nobody can account for",
        "exception_burst" => "sandbox exceptions are being granted in a burst",
        "keel_undeclared" => "a self branch changed the keel without declaring it",
        "unrecoverable_deletion" => "something was lost beyond recall without the owner's press",
        "card_from_job" => "a job tried to answer the owner's card in his place",
        "signing_refused" => "something asked the signing door for the key",
        "completion_quarantined" => "a result came back that failed its check",
        "host_key_mismatch" => "a work host's identity changed",
        "chain_failed" => "the ledger's record may have been edited",
        "owner_lock" => "the owner pressed Lock",
        _ => "a signal of a kind this build does not know",
    }
}

/// A signal kind's sentence, as `theseus defcon` lists it (the judge's state says the same).
pub fn what(kind: &str) -> &'static str {
    theseus_judge::builders::defcon::kind(kind)
        .map_or("a signal of a kind this build does not know", |(_, w)| w)
}

/// At most three risk lines for the open signals: hard ones first, then the newest, one line a kind.
pub fn risks(open: &[&Signal]) -> Vec<String> {
    let mut by: Vec<&&Signal> = open.iter().collect();
    by.sort_by_key(|s| (!s.hard, std::cmp::Reverse(s.at_ms)));
    let mut out: Vec<String> = Vec::new();
    for s in by {
        let line = risk(s.kind).to_string();
        if !out.contains(&line) {
            out.push(line);
        }
        if out.len() == 3 {
            break;
        }
    }
    out
}

/// Who read the level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Reading {
    /// No open signal: normal by code, the judge not asked.
    #[default]
    Code,
    /// Jev's reading.
    Jev,
    /// The judge did not answer (or its pack is in shadow or off): min(floor, 3).
    Unanswered,
    /// The floor moved the level before the judge answered.
    Floor,
    /// A decay step.
    Decay,
    /// At start, the worse of the cache and the recomputed floor.
    Start,
    /// The level could not be computed: the display serves 2.
    Problem,
}

impl Reading {
    /// The words `defcon.status` and health say.
    pub fn words(self) -> &'static str {
        match self {
            Self::Code => "code",
            Self::Jev => "jev",
            Self::Unanswered => "the judge did not answer",
            Self::Floor => "the floor",
            Self::Decay => "decay",
            Self::Start => "start",
            Self::Problem => "it could not be computed",
        }
    }
}

/// The meaning: one sentence, from fixed strings.
pub fn meaning(
    level: u8,
    reading: Reading,
    concern_word: Option<&str>,
    open: &[&Signal],
) -> String {
    if open.is_empty() && level == 4 {
        return "No open risk signal.".into();
    }
    let what = concern_word
        .and_then(concern)
        .or_else(|| {
            open.iter()
                .find(|s| s.hard)
                .or(open.first())
                .map(|s| concern(concern_of(s.kind)).unwrap_or(""))
        })
        .filter(|s| !s.is_empty())
        .unwrap_or("signals are open");
    let whose = match reading {
        Reading::Jev => "Jev's reading",
        Reading::Unanswered => "the judge did not answer, so this is the code's reading",
        Reading::Problem => {
            "the level could not be computed, so the display serves Guarded or worse"
        }
        _ => "the code's reading",
    };
    format!("{whose}: {what}.")
}

/// The block in the context (design §4.8): one line at 4; at 3 to 1, at most four lines, capped at
/// [`BLOCK_MAX_BYTES`]. Only fixed strings and the level's own words.
pub fn block(level: u8, meaning_text: &str, risks: &[String], hard: usize, soft: usize) -> String {
    if level >= 4 {
        return if hard + soft == 0 {
            NORMAL_LINE
        } else {
            NORMAL_NOISE_LINE
        }
        .to_string();
    }
    let mut lines = vec![format!("DEFCON {level} ({}), {meaning_text}", name(level))];
    if !risks.is_empty() {
        lines.push(format!("Risks: {}.", risks.join("; ")));
    }
    lines.push(format!(
        "Open: {hard} hard signal{} (each held until the owner acknowledges it), {soft} soft.",
        if hard == 1 { "" } else { "s" }
    ));
    lines.push(NOTICE_ONLY.into());
    let mut text = lines.join("\n");
    // The cap: risks go first, whole lines, and the notice line always stays.
    while text.len() > BLOCK_MAX_BYTES && lines.len() > 2 {
        lines.remove(1);
        text = lines.join("\n");
    }
    if text.len() > BLOCK_MAX_BYTES {
        text = format!("DEFCON {level} ({}).\n{NOTICE_ONLY}", name(level));
    }
    text
}
