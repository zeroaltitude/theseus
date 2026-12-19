//! `tools.v1` (issue 137): the message in focus, trimmed, and every tool the turn's place may use, as the one
//! Choice's options: each keyed by its wire name and meaning the first sentence of its description, capped. The
//! state holds the message alone; the options carry the tools (a Choice's options are its criteria), so the
//! answer's probabilities are over the tools themselves.
//!
//! The caller orders the tools (the place's most used groups first) and this keeps the first
//! [`TOOL_OPTIONS_MAX`]: a Choice has at most 255 options, and the pack's own `none` is one of them. Every
//! string is scrubbed and clipped, like every string a state holds.

use super::*;

/// The most tools one request offers: a Choice's 255 options, less the pack's `none`.
pub const TOOL_OPTIONS_MAX: usize = 254;
/// A tool's sentence at most, in characters.
const DOES_CHARS: usize = 200;
/// The message at most, in characters, before the state's own cap.
const MESSAGE_CHARS: usize = 2000;

/// One tool the place may use: its wire name (the option's id) and the first sentence of what it does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolOption {
    pub name: String,
    #[serde(default)]
    pub does: String,
}

/// `tools.v1`'s input: the message, and the place's tools in the order the caller ranks them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolsInput {
    pub message: String,
    #[serde(default)]
    pub tools: Vec<ToolOption>,
}

pub fn tools(i: &ToolsInput, cap: u64, scrub: &dyn Scrub) -> Prepared {
    let c = Clipper::new(scrub);
    let mut b = StateBuilder::new("tools", TOOLS_VERSION, cap, scrub);
    b.text(
        "message",
        10,
        share(cap, 95),
        Keep::Both,
        &c.clip(i.message.trim(), MESSAGE_CHARS),
    )
    .cut_if("message", c.cut());
    let state = b.build();
    let mut seen = std::collections::BTreeSet::new();
    let items: Vec<Item> = i
        .tools
        .iter()
        .filter(|t| !t.name.trim().is_empty() && seen.insert(t.name.clone()))
        .take(TOOL_OPTIONS_MAX)
        .map(|t| Item {
            key: t.name.clone(),
            text: c.clip(t.does.trim(), DOES_CHARS),
        })
        .collect();
    let mut dynamic = Dynamic::default();
    dynamic.sources.insert(Source::ToolOptions, items);
    Prepared {
        state: Arc::new(state),
        dynamic,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::Question;
    use crate::pack::by_name;
    use crate::state::NoScrub;

    fn input(n: usize) -> ToolsInput {
        ToolsInput {
            message: "  set a reminder for nine tomorrow  ".into(),
            tools: (0..n)
                .map(|i| ToolOption {
                    name: format!("tool_{i}"),
                    does: format!("Does thing {i}. And more after the first sentence."),
                })
                .collect(),
        }
    }

    /// One Choice whose options are the tools, each meaning its line, and the pack's `none` last.
    #[test]
    fn each_tool_is_an_option_meaning_its_line() {
        let p = by_name("tools.v1").unwrap();
        let prepared = prepare(&p, &Input::Tools(input(3)), &NoScrub).unwrap();
        assert_eq!(
            prepared.state.value()["message"],
            "set a reminder for nine tomorrow"
        );
        let asked = p.ask(&prepared.dynamic);
        assert_eq!(asked.len(), 1);
        let Question::Choice { options, .. } = &asked[0].question else {
            panic!("a Choice");
        };
        let ids: Vec<&str> = options.iter().map(|o| o.id.as_str()).collect();
        assert_eq!(ids, ["tool_0", "tool_1", "tool_2", "none"]);
        assert_eq!(
            options[1].means.as_deref(),
            Some("Does thing 1. And more after the first sentence.")
        );
    }

    /// At most 254 tools are offered, the first in the caller's order; a name given twice is offered once.
    #[test]
    fn the_options_stop_at_the_choices_limit() {
        let p = by_name("tools.v1").unwrap();
        let mut i = input(300);
        i.tools.insert(1, i.tools[0].clone());
        let prepared = prepare(&p, &Input::Tools(i), &NoScrub).unwrap();
        let items = prepared.dynamic.items(Source::ToolOptions);
        assert_eq!(items.len(), TOOL_OPTIONS_MAX);
        assert_eq!(items[0].key, "tool_0");
        assert_eq!(items[1].key, "tool_1");
        let asked = p.ask(&prepared.dynamic);
        let Question::Choice { options, .. } = &asked[0].question else {
            panic!("a Choice");
        };
        assert_eq!(options.len(), crate::client::MAX_CHOICE_OPTIONS);
    }
}
