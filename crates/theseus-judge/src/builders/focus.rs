//! `focus.v1` (issue 107; the owner, 2026-12-11: "we need a judgment as to what the current focus of the
//! conversation is ... maintaining focus ... switching to a new historical topic"). Where a person's new message
//! puts the conversation's focus: still on this place's conversation (`maintain`), back on an earlier topic
//! (`resume`), on something new (`new`), or `unclear`; and, for a resume, which of the recent topics it returns to.
//! Read by the route pack, which marks what is in focus (`docs/design/judge-focus.md`, section 8).
//!
//! The state is the message, HERE and EVERYWHERE as the route slice carries them (the same fields, the same caps
//! and the same trim order: `here`'s module), and `topics`: the recent topics the exchanges in those two blocks were
//! filed under, newest first, each with its id, its name, how long ago it was last touched and whether that was
//! HERE. The current focus counts first: HERE outranks EVERYWHERE and the topics in the trim order, and the words
//! say it.
//!
//! **The `resumed` options are the topics' ids** (Jev answers ids and probabilities, never text), keyed by the
//! category id the ontology gave the topic (`topic:<local>`). An option's text is its number in `topics`, never the
//! topic's name: a judgment's record keeps its dynamic items, and the record holds ids and numbers only. A topic the
//! cap left out of the state is no option, so Jev is never offered a topic it cannot see.

use super::*;

/// The most topics the state lists, and so the most `resumed` options.
pub const FOCUS_TOPICS: usize = 8;
/// A topic's name, at most, in characters.
pub const TOPIC_NAME_CHARS: usize = 80;
/// The topics' share of the state's cap, in percent.
pub const TOPICS_SHARE: u64 = 10;
/// The topics' priority: above EVERYWHERE (2), below HERE (3), so the other places' lines go first and HERE's last.
pub const TOPICS_PRIORITY: u8 = 2;

/// One recent topic: its category id, its name, the minutes since an exchange last touched it, and whether that
/// exchange was in this place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecentTopic {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub minutes_ago: u64,
    #[serde(default)]
    pub here: bool,
}

/// `focus.v1`'s input: the message, this place's conversation, the other places' newest, and the recent topics.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusInput {
    pub message: String,
    #[serde(default)]
    pub place_kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub here: Option<HereInput>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub everywhere: Vec<ElsewhereLine>,
    /// Newest first; the core passes at most [`FOCUS_TOPICS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topics: Vec<RecentTopic>,
}

pub fn focus(i: &FocusInput, cap: u64, scrub: &dyn Scrub) -> Prepared {
    let c = Clipper::new(scrub);
    let topics = &i.topics[..i.topics.len().min(FOCUS_TOPICS)];
    let mut b = StateBuilder::new("focus", FOCUS_VERSION, cap, scrub);
    b.text("message", 10, share(cap, 30), Keep::Both, &i.message)
        .scalar("place_kind", c.clip(&i.place_kind, 40))
        .cut_if("place_kind", c.cut());
    // HERE and EVERYWHERE through the route slice's own field builders: one shape, one cap, one trim order.
    let blocks = InboundInput {
        here: i.here.clone().map(Box::new),
        everywhere: i.everywhere.clone(),
        ..InboundInput::default()
    };
    if i.here.is_some() {
        here::here(&mut b, &c, cap, &blocks, None);
    } else {
        b.scalar("here", HERE_NONE);
    }
    here::everywhere(&mut b, &c, cap, &blocks, None);
    if !topics.is_empty() {
        let items: Vec<Value> = topics
            .iter()
            .enumerate()
            .map(|(n, t)| {
                json!({
                    "topic": n + 1,
                    "id": c.clip(&t.id, 64),
                    "name": c.clip(&t.name, TOPIC_NAME_CHARS),
                    "minutes_ago": t.minutes_ago,
                    "where": if t.here { "here" } else { "elsewhere" },
                })
            })
            .collect();
        b.list_head(
            "topics",
            TOPICS_PRIORITY,
            share(cap, TOPICS_SHARE),
            items,
            left_out(&i.topics, topics.len()),
        )
        .cut_if("topics", c.cut());
    }
    let state = b.build();
    let kept: Vec<usize> = state.value()["topics"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v["topic"].as_u64())
                .map(|n| n as usize)
                .filter(|n| (1..=topics.len()).contains(n))
                .collect()
        })
        .unwrap_or_default();
    let mut dynamic = Dynamic::default();
    dynamic.sources.insert(
        Source::RecentTopics,
        kept.iter()
            .map(|&n| Item {
                key: topics[n - 1].id.clone(),
                text: format!("topic {n} in `topics`"),
            })
            .collect(),
    );
    Prepared {
        state: Arc::new(state),
        dynamic,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::by_name;
    use crate::state::NoScrub;

    fn line(minutes_ago: u64, said: &str) -> HereLine {
        HereLine {
            minutes_ago,
            who: "operator".into(),
            said: said.into(),
            reply: Some("Done.".into()),
        }
    }

    fn input(topics: usize) -> FocusInput {
        FocusInput {
            message: "Back to the harbor schedule: what was the last tide time?".into(),
            place_kind: "cli (private)".into(),
            here: Some(HereInput {
                lines: vec![line(30, "Rename the lantern module."), line(5, "Thanks.")],
                unread: false,
            }),
            everywhere: vec![ElsewhereLine {
                place: "local:/srv/harbor".into(),
                minutes_ago: 2_880,
                who: "operator".into(),
                said: "Draft the harbor tide schedule.".into(),
                did: None,
            }],
            topics: (0..topics)
                .map(|n| RecentTopic {
                    id: format!("topic:t{n}"),
                    name: format!("Topic {n}"),
                    minutes_ago: 10 * n as u64,
                    here: n == 0,
                })
                .collect(),
        }
    }

    /// The state carries the message, HERE, EVERYWHERE and the topics; `resumed`'s options are the topics' ids,
    /// each named by its number and never its name.
    #[test]
    fn the_topics_are_options_by_id_and_their_names_stay_in_the_state() {
        let pack = by_name("focus.v1").unwrap();
        let p = focus(&input(3), pack.state_cap_tokens, &NoScrub);
        let v = p.state.value();
        assert_eq!(v["here"].as_array().map(Vec::len), Some(2));
        assert_eq!(v["everywhere"].as_array().map(Vec::len), Some(1));
        assert_eq!(v["topics"][1]["id"], "topic:t1");
        assert_eq!(v["topics"][0]["where"], "here");
        let items = p.dynamic.items(Source::RecentTopics);
        assert_eq!(
            items.iter().map(|i| i.key.as_str()).collect::<Vec<_>>(),
            ["topic:t0", "topic:t1", "topic:t2"]
        );
        assert!(items.iter().all(|i| !i.text.contains("Topic")), "{items:?}");
        let asked = pack.ask(&p.dynamic);
        let resumed = asked.iter().find(|a| a.id == "resumed").unwrap();
        match &resumed.question {
            crate::client::Question::Choice { options, .. } => {
                let ids: Vec<&str> = options.iter().map(|o| o.id.as_str()).collect();
                assert_eq!(ids, ["topic:t0", "topic:t1", "topic:t2", "none_listed"]);
            }
            other => panic!("{other:?}"),
        }
    }

    /// No topics: `resumed` is not asked, and `focus` still is. A place's first message says `here = none`.
    #[test]
    fn with_no_topics_only_focus_is_asked() {
        let pack = by_name("focus.v1").unwrap();
        let mut i = input(0);
        i.here = None;
        let p = focus(&i, pack.state_cap_tokens, &NoScrub);
        assert_eq!(p.state.value()["here"], HERE_NONE);
        let asked: Vec<String> = pack.ask(&p.dynamic).into_iter().map(|a| a.id).collect();
        assert_eq!(asked, ["focus"]);
    }

    /// Under pressure the other places' lines and the topics go before HERE, and HERE before the message.
    #[test]
    fn everywhere_and_the_topics_shrink_before_here() {
        let mut i = input(8);
        i.everywhere = (0..3)
            .map(|n| ElsewhereLine {
                place: format!("local:/srv/p{n}"),
                minutes_ago: 60 * n,
                who: "operator".into(),
                said: "word ".repeat(60),
                did: Some("did ".repeat(30)),
            })
            .collect();
        i.here = Some(HereInput {
            lines: (0..6).map(|n| line(n, &"long ".repeat(60))).collect(),
            unread: false,
        });
        let p = focus(&i, 600, &NoScrub);
        let v = p.state.value();
        assert!(v.get("message").is_some());
        let here = v["here"].as_array().map_or(0, Vec::len);
        let elsewhere = v["everywhere"].as_array().map_or(0, Vec::len);
        assert!(here >= 1, "{v}");
        assert!(elsewhere < 3, "{v}");
        assert!(p.state.tokens <= 600);
    }
}
