//! `help.v1` (issue 167): one thing the owner mentioned, and what Theseus may do about it. The state is his message as he
//! wrote it, the reply it got, the thing in words, its date, the task of his it may be already, the times that can be
//! offered and the kinds of thing he was asked about before. What is a time and what is a kind is the caller's; which one
//! fits is the question.

use super::*;

/// The most kinds that are offered: what is assumed first, then the ones he was asked about last.
pub const HELP_KINDS: usize = 12;
const TIMES: usize = 6;
const THING_CHARS: usize = 300;
const LINE_CHARS: usize = 160;

/// A time that can be offered, or a kind of thing: its key, and what is read for it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HelpOption {
    pub key: String,
    pub means: String,
}

/// `help.v1`'s input.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HelpInput {
    pub message: String,
    /// What the assistant answered; empty where it is not known.
    #[serde(default)]
    pub reply: String,
    pub thing: String,
    /// Its date, as a person says it.
    #[serde(default)]
    pub date: Option<String>,
    /// The time he asks to be reminded of it at.
    #[serde(default)]
    pub remind_at: Option<String>,
    /// The task on his list that it may be already.
    #[serde(default)]
    pub there: Option<String>,
    #[serde(default)]
    pub times: Vec<HelpOption>,
    #[serde(default)]
    pub kinds: Vec<HelpOption>,
}

pub fn help(i: &HelpInput, cap: u64, scrub: &dyn Scrub) -> Prepared {
    let c = Clipper::new(scrub);
    let mut b = StateBuilder::new("help", HELP_VERSION, cap, scrub);
    b.text("message", 9, share(cap, 45), Keep::Both, i.message.trim());
    b.scalar("thing", c.clip(i.thing.trim(), THING_CHARS))
        .cut_if("thing", c.cut());
    let mut dynamic = Dynamic::default();
    let one = || Item {
        key: "it".into(),
        text: String::new(),
    };
    if !i.reply.trim().is_empty() {
        b.text("reply", 4, share(cap, 15), Keep::Both, i.reply.trim());
        dynamic.sources.insert(Source::Replied, vec![one()]);
    }
    if let Some(d) = &i.date {
        b.scalar("date", c.clip(d, LINE_CHARS));
        dynamic.sources.insert(Source::Dated, vec![one()]);
    }
    if let Some(d) = &i.remind_at {
        b.scalar("remind_at", c.clip(d, LINE_CHARS));
        dynamic.sources.insert(Source::Reminded, vec![one()]);
    }
    if let Some(t) = &i.there {
        b.scalar("there_already", c.clip(t.trim(), THING_CHARS));
        dynamic.sources.insert(Source::There, vec![one()]);
    }
    for (source, all, most) in [
        (Source::Times, &i.times, TIMES),
        (Source::HelpKinds, &i.kinds, HELP_KINDS),
    ] {
        let items = all.iter().take(most).map(|o| Item {
            key: o.key.clone(),
            text: clip_with(scrub, &o.means, LINE_CHARS),
        });
        dynamic.sources.insert(source, items.collect());
    }
    Prepared {
        state: Arc::new(b.build()),
        dynamic,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::by_name;
    use crate::state::NoScrub;

    fn asked(i: HelpInput) -> (Value, Vec<String>) {
        let p = by_name("help.v1").unwrap();
        let prepared = prepare(&p, &Input::Help(i), &NoScrub).unwrap();
        let ids = p.ask(&prepared.dynamic).into_iter().map(|a| a.id);
        (prepared.state.value(), ids.collect())
    }

    /// Only what there is something to ask about is asked: no time, no kind and no task that is there, no question of them.
    #[test]
    fn a_thing_with_nothing_beside_it_is_asked_three_questions() {
        let (state, ids) = asked(HelpInput {
            message: "I need to buy rope.".into(),
            thing: "Buy rope".into(),
            ..HelpInput::default()
        });
        assert_eq!(ids, ["fits", "his", "said"]);
        assert_eq!(state["thing"], "Buy rope");
        assert!(state.get("there_already").is_none() && state.get("reply").is_none());
    }

    #[test]
    fn times_kinds_and_a_task_that_is_there_bring_their_questions() {
        let option = |k: &str| HelpOption {
            key: k.into(),
            means: format!("means {k}"),
        };
        let (state, ids) = asked(HelpInput {
            message: "I need to buy rope.".into(),
            thing: "Buy rope".into(),
            date: Some("Fri 25 Dec".into()),
            remind_at: Some("Thu 24 Dec, 18:00".into()),
            there: Some("Rope for the mooring".into()),
            times: vec![option("this_evening")],
            kinds: vec![option("k1")],
            ..HelpInput::default()
        });
        assert_eq!(
            ids,
            ["dated", "fits", "his", "kind", "reminded", "said", "same", "when"]
        );
        assert_eq!(state["there_already"], "Rope for the mooring");
    }
}
