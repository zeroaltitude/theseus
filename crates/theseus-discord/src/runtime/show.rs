//! What a place shows (theseus-l1y1): its tool lines and its thinking, each
//! unless its binding says otherwise (`show_tools`, `show_thinking` on a
//! `[[channel]]` or a `[[dm]]`, both on by default). The owner wants a lively
//! chat, replete with both; a place for someone who does not can hide
//! either. Both live in a loop's process message (`render/process.rs`), its
//! thinking at the top: off hides that half in that place alone, and a
//! message with neither half is never made. The turn runs as ever, its cards
//! and reply still post, and every other place is as it was.
//!
//! A third word, `steps` (issue 56), says how those process messages show:
//! `folded`, the default, as one line for the turn that a button opens
//! (`render/fold.rs`), or `open`, a message for each loop, as before. A turn's
//! planning (issue 153) follows the same word: folded beside the steps, or left
//! where it was written.

use theseus_protocol::Event;

use crate::bindings::{ChannelBinding, DmBinding, Steps};
use crate::render::fold::{self, At, Folds, Head, Part};
use crate::render::process::{Process, Shown};
use crate::render::{Buttons, Op, Renderer};

/// A place's three words, its loops' process messages, and its folds.
#[derive(Default)]
pub(crate) struct View {
    tools: bool,
    thinking: bool,
    steps: Steps,
    process: Process,
    folds: Folds,
    /// The owner's DM: a turn that nobody's message began streams no words here (`out`).
    dm: bool,
    /// Such turns, the newest last, and the words each holds back, a message each.
    woken: Vec<(String, Vec<Op>)>,
}

/// How many of them are kept: more than run at once.
const WOKEN_KEPT: usize = 16;

/// Why a press on a fold shows nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unshown {
    /// The place shows neither its tool lines nor its thinking now, and its
    /// steps were asked for.
    Hidden,
    /// The turn cannot be read back.
    TooOld,
}

/// A place's words, as its binding gives them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Show {
    pub tools: bool,
    pub thinking: bool,
    pub steps: Steps,
}

impl Show {
    pub(crate) fn of_channel(c: &ChannelBinding) -> Self {
        Self {
            tools: c.show_tools,
            thinking: c.show_thinking,
            steps: c.steps,
        }
    }

    pub(crate) fn of_dm(d: &DmBinding) -> Self {
        Self {
            tools: d.show_tools,
            thinking: d.show_thinking,
            steps: d.steps,
        }
    }
}

impl Default for Show {
    fn default() -> Self {
        Self {
            tools: true,
            thinking: true,
            steps: Steps::default(),
        }
    }
}

impl View {
    pub(crate) fn with_exits(mut self, exits: std::sync::Arc<theseus_core::exits::Exits>) -> Self {
        self.process = self.process.with_exits(exits);
        self
    }

    /// The words this place shows now (a task's thread shows its parent's).
    pub(crate) fn show(&self) -> Show {
        Show {
            tools: self.tools,
            thinking: self.thinking,
            steps: self.steps,
        }
    }

    pub(crate) fn new(s: Show) -> Self {
        Self {
            tools: s.tools,
            thinking: s.thinking,
            steps: s.steps,
            process: Process::default(),
            folds: Folds::default(),
            ..Self::default()
        }
    }

    pub(crate) fn in_dm(mut self, dm: bool) -> Self {
        self.dm = dm;
        self
    }

    /// The bindings file changed the place's words (theseus-ocwt). When
    /// what it shows changed, each fold it holds is made again from both
    /// halves under the new words, and what changed of it is returned to be
    /// written: a fold never shows what its place is set not to show now,
    /// open or closed, though it was made when the place showed it (issue
    /// 56). A fold made under `steps = "folded"` stays a fold for its message
    /// when the place says `open`; nothing new is folded then (`out`).
    pub(crate) fn set(&mut self, s: Show, r: &Renderer) -> Vec<Op> {
        let changed = (s.tools, s.thinking) != (self.tools, self.thinking);
        self.tools = s.tools;
        self.thinking = s.thinking;
        self.steps = s.steps;
        if !changed {
            return Vec::new();
        }
        let mut out = Vec::new();
        for turn in self.folds.turns() {
            let loops = self.folds.loops(&turn);
            let ops = self.messages(&turn, &loops, r);
            let head = self.head(&turn, r);
            out.extend(self.folds.remake(&turn, ops, &head, false));
        }
        out
    }

    /// Each fold this place holds, as it shows now, written again whether or
    /// not Discord was last sent it: the place's lane is back from an outage
    /// that may have dropped its updates (issue 56). At most the renderer's
    /// held turns: a fold leaves with its turn (`hold`).
    pub(crate) fn resend(&mut self, r: &Renderer) -> Vec<Op> {
        let mut out = Vec::new();
        for turn in self.folds.turns() {
            let loops = self.folds.loops(&turn);
            let ops = self.messages(&turn, &loops, r);
            let head = self.head(&turn, r);
            out.extend(self.folds.remake(&turn, ops, &head, true));
        }
        out
    }

    /// Turn `turn`'s process messages for `loops`, as the place shows them
    /// now: each loop's thinking (the place's own) over its tool lines (the
    /// renderer's), each half only under its word, and the loop's choices
    /// only with its tools.
    fn messages(&self, turn: &str, loops: &[u32], r: &Renderer) -> Vec<Op> {
        let s = self.shown();
        let mut tools: std::collections::BTreeMap<String, (String, Buttons)> = r
            .tool_messages(turn)
            .into_iter()
            .filter_map(|op| match op {
                Op::Upsert {
                    key,
                    content,
                    buttons,
                } => Some((key, (content, buttons))),
                _ => None,
            })
            .collect();
        loops
            .iter()
            .map(|li| {
                let key = format!("{turn}:L{li}:tools");
                let (raw, menu) = tools.remove(&key).unwrap_or((String::new(), Buttons::Keep));
                Op::Upsert {
                    content: self.process.compose(turn, *li, &raw, s),
                    buttons: if s.tools { menu } else { Buttons::Keep },
                    key,
                }
            })
            .collect()
    }

    /// Turn `turn`'s closed line, as the place shows it now, and its planning.
    fn head(&self, turn: &str, r: &Renderer) -> Head {
        head_of(&self.process, turn, r, self.shown())
    }

    fn shown(&self) -> Shown {
        Shown {
            tools: self.tools,
            thinking: self.thinking,
        }
    }

    /// What one event's thinking shows (its first text, its fold). The
    /// turns are followed either way, so a place shown thinking again holds
    /// the renderer's turns.
    pub(crate) fn on_event(&mut self, e: &Event) -> Vec<Op> {
        let mut said = Vec::new();
        match e {
            Event::TurnStarted(t) if self.dm && t.continuation => {
                self.woken.push((t.turn_id.clone(), Vec::new()));
                let over = self.woken.len().saturating_sub(WOKEN_KEPT);
                self.woken.drain(..over);
            }
            Event::TurnFailed(_) | Event::TurnEnded(_) => {
                let at = (self.woken.iter()).position(|(t, _)| Some(t.as_str()) == e.turn_id());
                let held = at.map(|i| self.woken.remove(i).1);
                // It failed, or he stopped it: no reply's post comes, and what it wrote is shown after all.
                let posted = matches!(e, Event::TurnEnded(r) if r.stop_reason != "stopped");
                said.extend(held.into_iter().flatten().filter(|_| !posted));
            }
            _ => {}
        }
        let s = self.shown();
        said.extend(self.process.on_event(e, tokio::time::Instant::now(), s));
        said
    }

    /// The turns the renderer holds now: the thinking and the folds of the
    /// rest go.
    pub(crate) fn hold(&mut self, held: &[String]) {
        self.process.hold(held);
        self.folds.hold(held);
    }

    /// The thinking that grew since the last tick.
    pub(crate) fn tick(&mut self) -> Vec<Op> {
        let s = self.shown();
        self.process.tick(s)
    }

    /// The renderer's ops as the place shows them: a loop's tool lines under
    /// its thinking, each half only under its word, a call's notice embed
    /// only under `show_tools`, everything else always.
    pub(crate) fn fold(&mut self, ops: Vec<Op>) -> Vec<Op> {
        let s = self.shown();
        self.process.fold_ops(ops, s)
    }

    /// What the place writes, last (`Place::apply`): as it was in a place
    /// bound `steps = "open"`; in a folded one, each turn's process messages
    /// as its one fold, closed by its line (`render/fold.rs`).
    ///
    /// In his DM a turn that a wake or a report began shows its fold, and says what it has to say once, in its reply's post:
    /// each loop's words used to stream as a message of their own, with a ping, and go again when the post called them
    /// planning (136 of a day's 366 messages, build 325).
    pub(crate) fn out(&mut self, mut ops: Vec<Op>, r: &Renderer) -> Vec<Op> {
        if self.steps == Steps::Open {
            return ops;
        }
        ops.retain(|o| {
            let key = o
                .key()
                .filter(|k| crate::policy::is_text_part(k))
                .unwrap_or("");
            let turn = key.split(':').next().unwrap_or("");
            let Some((_, held)) = self.woken.iter_mut().find(|(t, _)| t == turn) else {
                return true;
            };
            held.retain(|h| h.key() != Some(key));
            held.push(o.clone());
            false
        });
        let s = self.shown();
        let Self { process, folds, .. } = self;
        folds.take(ops, |turn| head_of(process, turn, r, s))
    }

    /// Turn `turn`'s fold with its planning, which the renderer holds now
    /// (issue 153), as its reply's post writes it: written whatever Discord was
    /// last sent. None in a place bound `steps = "open"`, whose planning stays
    /// where it was written, as its steps do.
    pub(crate) fn plan(&mut self, turn: &str, r: &Renderer) -> Option<Op> {
        if self.steps == Steps::Open {
            return None;
        }
        let head = self.head(turn, r);
        let seed = self.seed(turn, r);
        self.folds.take(seed, |_| head.clone());
        self.folds.write_as(turn, &head, true)
    }

    /// Turn `turn`'s process messages, for a fold this place does not hold (a
    /// restart), as it shows them now: none where it shows neither half.
    fn seed(&self, turn: &str, r: &Renderer) -> Vec<Op> {
        if self.folds.holds(turn) || (!self.tools && !self.thinking) {
            return Vec::new();
        }
        let loops: Vec<u32> = r
            .tool_messages(turn)
            .iter()
            .filter_map(|op| op.key().and_then(fold::loop_of).map(|(_, li)| li))
            .collect();
        self.messages(turn, &loops, r)
    }

    /// A press on turn `turn`'s fold: open at a part's page, or closed. Its
    /// lines are the place's own, or, when it holds no fold for the turn (a
    /// restart), the renderer's for it, as the place shows them now. Nothing
    /// changes when the place shows neither half of its steps and they are
    /// asked for, or the renderer holds no such turn.
    pub(crate) fn press(
        &mut self,
        turn: &str,
        at: At,
        r: &Renderer,
    ) -> Result<(String, Buttons), Unshown> {
        let head = self.head(turn, r);
        let steps = match at {
            Some((part, _)) => part == Part::Steps,
            None => head.planning.is_empty(),
        };
        if steps && !self.tools && !self.thinking {
            return Err(Unshown::Hidden);
        }
        if !r.knows(turn) {
            return Err(Unshown::TooOld);
        }
        let seed = self.seed(turn, r);
        self.folds
            .press(turn, at, head, || seed)
            .ok_or(Unshown::TooOld)
    }
}

/// What a place's renderer and thinking say of turn `turn` for its fold.
fn head_of(process: &Process, turn: &str, r: &Renderer, s: Shown) -> Head {
    Head {
        line: fold::line(r.tally(turn).as_ref(), process.thought(turn), s),
        planning: r.planning(turn),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{Buttons, NoticeCard};
    use theseus_protocol::{ModelDelta, TurnStarted};

    fn up(key: &str) -> Op {
        Op::Upsert {
            key: key.into(),
            content: "x".into(),
            buttons: Buttons::Keep,
        }
    }

    fn notice() -> Op {
        Op::Notice {
            key: "turn_a:notice:tu_1".into(),
            card: NoticeCard {
                title: "🔔".into(),
                color: 0,
                description: String::new(),
                fields: vec![],
                ask: None,
            },
        }
    }

    /// Each word hides its own messages and nothing else; both on, the
    /// default, hides nothing.
    #[test]
    fn each_word_hides_only_its_own_messages() {
        let all = || {
            vec![
                up("turn_a:L0:p0"),
                up("turn_a:L0:tools"),
                up("turn_a:footer"),
                notice(),
                Op::Typing,
            ]
        };
        let shown = |s: Show| -> Vec<Option<String>> {
            let ops = View::new(s).fold(all());
            all()
                .iter()
                .map(|o| {
                    ops.iter()
                        .find(|p| p.key() == o.key())
                        .and_then(|p| p.key().map(str::to_string))
                })
                .collect()
        };
        let keys = |ks: &[Option<&str>]| -> Vec<Option<String>> {
            ks.iter().map(|k| k.map(str::to_string)).collect()
        };
        let every = [
            Some("turn_a:L0:p0"),
            Some("turn_a:L0:tools"),
            Some("turn_a:footer"),
            Some("turn_a:notice:tu_1"),
            None,
        ];
        assert_eq!(shown(Show::default()), keys(&every));
        let no_thinking = Show {
            tools: true,
            thinking: false,
            ..Show::default()
        };
        assert_eq!(shown(no_thinking), keys(&every));
        let no_tools = Show {
            tools: false,
            thinking: true,
            ..Show::default()
        };
        assert_eq!(
            shown(no_tools),
            keys(&[
                Some("turn_a:L0:p0"),
                None,
                Some("turn_a:footer"),
                None,
                None
            ])
        );
        assert!(
            View::new(no_tools).fold(vec![Op::Typing]).len() == 1,
            "typing always"
        );
    }

    /// Thinking off shows none, and on again shows the thinking of the turn
    /// it still follows, at the top of the loop's process message.
    #[test]
    fn thinking_off_makes_none_and_on_again_shows_the_turn() {
        let mut v = View::new(Show {
            tools: true,
            thinking: false,
            ..Show::default()
        });
        let started = Event::TurnStarted(TurnStarted {
            turn_id: "turn_a".into(),
            ..Default::default()
        });
        let think = |t: &str| {
            Event::ModelThinking(ModelDelta {
                turn_id: "turn_a".into(),
                loop_index: 0,
                text: t.into(),
                plans: false,
            })
        };
        assert!(v.on_event(&started).is_empty());
        assert!(v.on_event(&think("Tides.")).is_empty());
        assert!(v.tick().is_empty());
        assert!(v.set(Show::default(), &Renderer::new(false)).is_empty());
        assert!(v.on_event(&think(" Low at six.")).is_empty());
        let ops = v.tick();
        assert_eq!(ops.len(), 1, "{ops:?}");
        assert_eq!(ops[0].key(), Some("turn_a:L0:tools"));
    }

    /// A place bound `steps = "open"` writes what it wrote before, op for
    /// op; a folded one, the default, writes a turn's process messages as
    /// its one fold and every other op as it was (issue 56).
    #[test]
    fn open_writes_as_before_and_folded_folds_only_process_messages() {
        let r = Renderer::new(false);
        let all = || {
            vec![
                up("turn_a:L0:p0"),
                up("turn_a:L0:tools"),
                up("turn_a:L1:tools"),
                up("turn_a:footer"),
                notice(),
                Op::Typing,
            ]
        };
        let mut open = View::new(Show {
            steps: Steps::Open,
            ..Show::default()
        });
        assert_eq!(open.out(all(), &r), all());
        let mut folded = View::new(Show::default());
        let keys: Vec<Option<String>> = folded
            .out(all(), &r)
            .iter()
            .map(|o| o.key().map(str::to_string))
            .collect();
        // One fold, where the turn's first process message was.
        assert_eq!(
            keys,
            [
                Some("turn_a:L0:p0".to_string()),
                Some("turn_a:fold".to_string()),
                Some("turn_a:footer".to_string()),
                Some("turn_a:notice:tu_1".to_string()),
                None
            ]
        );
    }

    /// In his DM a turn that no message of his began streams no words: its reply's post says them, once. His own turn's do,
    /// and so does any turn's elsewhere.
    #[test]
    fn a_woken_turn_streams_no_words_in_his_dm() {
        let r = Renderer::new(false);
        let writes = |dm: bool, woken: bool| {
            let mut v = View::new(Show::default()).in_dm(dm);
            v.on_event(&Event::TurnStarted(TurnStarted {
                turn_id: "turn_a".into(),
                continuation: woken,
                ..Default::default()
            }));
            let ops = v.out(vec![up("turn_a:L0:p0"), up("turn_a:footer")], &r);
            ops.iter().any(|o| o.key() == Some("turn_a:L0:p0"))
        };
        assert!(!writes(true, true));
        assert!(writes(true, false) && writes(false, true));
        // One that fails, or that he stops, has no reply's post: what it wrote is shown after all, once.
        let end = |e: &Event| {
            let mut v = View::new(Show::default()).in_dm(true);
            v.on_event(&Event::TurnStarted(TurnStarted {
                turn_id: "turn_a".into(),
                continuation: true,
                ..Default::default()
            }));
            assert!(v.out(vec![up("turn_a:L0:p0")], &r).is_empty());
            let ops = v.on_event(e);
            v.out(ops, &r).len()
        };
        let ended = |why: &str| {
            Event::TurnEnded(theseus_protocol::TurnSubmitResult {
                turn_id: "turn_a".into(),
                stop_reason: why.into(),
                ..Default::default()
            })
        };
        let failed = Event::TurnFailed(theseus_protocol::TurnFailed {
            turn_id: Some("turn_a".into()),
            ..Default::default()
        });
        assert_eq!(
            (
                end(&failed),
                end(&ended("stopped")),
                end(&ended("end_turn"))
            ),
            (1, 1, 0)
        );
    }
}
