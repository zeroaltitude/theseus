//! A turn's folded steps, pressed (issue 56): **Show steps** opens the fold
//! (`render/fold.rs`), the page buttons move through a long one, and **Hide
//! steps** closes it. **Show planning** and **Hide planning** (issue 153) do
//! the same for what the turn wrote before it called its tools, on the same
//! message. The press's id carries all it needs, the part, the page and the
//! turn, `fold:o:<page>:<turn>` (steps), `fold:p:<page>:<turn>` (planning) or
//! `fold:c:<turn>`: nothing is kept for it.
//!
//! The place's lane is the one writer of a fold's message (`courier/press.rs`).
//! A press is acknowledged at once; then the place asks its lane, which
//! honours it only on the message it wrote that turn's fold to, and not while
//! it waits out Discord. Only then does the place make the fold's new state,
//! from its own renderer (reading the turn back from the session's nodes when
//! it has not seen it since it started: a restart), and send it to the lane
//! as any live state, after whatever the lane holds of that fold. So a fold
//! made before a restart opens after it, and a press and the turn's own
//! updates are written in the place's order, running or finished. A turn older
//! than those the renderer holds is read back by itself for its press
//! (`one_turn`), so the words a fold hides can always be shown again. What
//! refuses a press is said, in one line, to the presser alone. A press not
//! taken within `WAIT` is cancelled: it can never apply after, and the
//! presser is told nothing changed.
//!
//! A fold update the lane could not write in an outage is dropped, as live
//! progress always was; once the lane is back and every post that waited has
//! gone, the place writes each fold it still holds once more, as it shows now
//! (`Place::lane_back`).
//!
//! A folded FYI note (`courier/fold_note.rs`) is pressed the same way, by
//! `fold:no:<post>` and `fold:nc:<post>`: its place's lane writes it, only
//! when the post's own record says it was written folded to exactly the
//! pressed channel and message, under the same wait and cancel.
//!
//! A press only shows again what the place showed openly before, under what
//! it shows now: it changes nothing else and asks the core nothing. So anyone
//! the place answers may press it, as anyone who can see the conversation
//! could read the lines before (the brief's B3); no act gate is read or
//! touched.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};
use twilight_model::application::interaction::{Interaction, InteractionData};
use twilight_model::channel::message::component::{ActionRow, Button, ButtonStyle};
use twilight_model::channel::message::Component;
use twilight_model::http::interaction::InteractionResponseType;

use super::show::{Unshown, View};
use super::{LaneMsg, Place, PlaceMsg, Shared};
use crate::bindings::Steps;
use crate::courier::{NoteAsk, NotePress, Press, Told};
use crate::render::fold::{At, FoldButtons, Part, SUFFIX};
use crate::render::Op;

/// A fold's press ids begin with this.
const PREFIX: &str = "fold:";

/// What the presser is told when the turn cannot be read back.
pub(crate) const TOO_OLD: &str =
    "These steps are too old to show again: the web UI has the whole turn.";

/// What the presser is told when the press was not taken in time.
pub(crate) const CANCELLED: &str =
    "That press waited too long for Discord and was dropped: nothing changed.";

/// What the presser is told while the place's lane waits out Discord.
pub(crate) const AWAY: &str =
    "Discord is not taking this conversation's messages just now: press it again in a moment.";

/// What the presser is told when the pressed message is not the turn's fold.
pub(crate) const NOT_HERE: &str = "This button is not this message's: nothing was changed.";

/// What the presser is told when a note's post cannot be read back.
pub(crate) const NOTE_GONE: &str = "This note is too old to show again.";

/// What the presser is told when the place shows no steps now.
pub(crate) const HIDDEN: &str = "This place shows no steps now.";

/// How long a press waits to be taken: past it, it is cancelled.
const WAIT: Duration = Duration::from_secs(10);

/// How long a reply's post waits for its place to fold the turn's planning:
/// past it, the reply goes with the planning in sight.
const PLAN_WAIT: Duration = Duration::from_secs(5);

/// A press's state, shared by its presser's task and its place: the first to
/// move it from `WAITING` wins, so a press is either applied or cancelled,
/// never both.
const WAITING: u8 = 0;
const TAKEN: u8 = 1;
const DROPPED: u8 = 2;

/// A press on a fold, for its place: the turn, the part and page to open it
/// at (None closes it), where it was pressed, whether it is still wanted, and where
/// its presser is answered.
pub(crate) struct Ask {
    turn: String,
    open: At,
    at: (u64, u64),
    state: Arc<AtomicU8>,
    reply: oneshot::Sender<Told>,
}

/// What the presser is told of `t`, if anything.
fn said(t: Told) -> Option<&'static str> {
    match t {
        Told::Shown => None,
        Told::Away => Some(AWAY),
        Told::NotHere => Some(NOT_HERE),
        Told::TooOld => Some(TOO_OLD),
        Told::Hidden => Some(HIDDEN),
        Told::Cancelled => Some(CANCELLED),
        Told::NoteGone => Some(NOTE_GONE),
    }
}

/// The id of a press that opens `turn`'s fold at a part's page, or closes it.
fn id(turn: &str, open: At) -> String {
    match open {
        Some((Part::Steps, p)) => format!("{PREFIX}o:{p}:{turn}"),
        Some((Part::Planning, p)) => format!("{PREFIX}p:{p}:{turn}"),
        None => format!("{PREFIX}c:{turn}"),
    }
}

/// A fold's press id as its turn and where it opens it (None: close).
pub(crate) fn parse(custom_id: &str) -> Option<(String, At)> {
    let rest = custom_id.strip_prefix(PREFIX)?;
    let (turn, open) = match rest.split_once(':')? {
        ("c", turn) => (turn, None),
        (part @ ("o" | "p"), rest) => {
            let (page, turn) = rest.split_once(':')?;
            let part = if part == "o" {
                Part::Steps
            } else {
                Part::Planning
            };
            (turn, Some((part, page.parse().ok()?)))
        }
        _ => return None,
    };
    (!turn.is_empty()).then(|| (turn.to_string(), open))
}

/// A folded note's press id as its post and whether it opens it.
pub(crate) fn parse_note(custom_id: &str) -> Option<(String, bool)> {
    let rest = custom_id.strip_prefix(PREFIX)?;
    let (open, post) = match rest.split_once(':')? {
        ("no", post) => (true, post),
        ("nc", post) => (false, post),
        _ => return None,
    };
    (!post.is_empty()).then(|| (post.to_string(), open))
}

/// A folded note's button: Show note, or, open, Hide note.
pub(crate) fn note_buttons(post: &str, open: bool) -> Vec<Component> {
    let b = if open {
        button("Hide note", format!("{PREFIX}nc:{post}"))
    } else {
        button("Show note", format!("{PREFIX}no:{post}"))
    };
    vec![Component::ActionRow(ActionRow {
        id: None,
        components: vec![b],
    })]
}

/// Whether `i` is a press on a fold or a folded note.
pub(super) fn is_press(i: &Interaction) -> bool {
    matches!(&i.data, Some(InteractionData::MessageComponent(c))
        if parse(&c.custom_id).is_some() || parse_note(&c.custom_id).is_some())
}

fn button(label: &str, custom_id: String) -> Component {
    Component::Button(Button {
        id: None,
        custom_id: Some(custom_id),
        disabled: false,
        emoji: None,
        label: Some(label.to_string()),
        style: ButtonStyle::Secondary,
        url: None,
        sku_id: None,
    })
}

/// A fold's components: its turn's "Should I have asked?" choices, as on a
/// process message, and a row with a button for each part it has: Show it,
/// or, open, its pages' buttons and Hide it.
pub(crate) fn buttons(f: &FoldButtons) -> Vec<Component> {
    let mut rows = super::asked::asked_controls(&f.menu);
    let mut row = Vec::new();
    for (part, has, show, hide) in [
        (Part::Steps, f.steps, "Show steps", "Hide steps"),
        (Part::Planning, f.planning, "Show planning", "Hide planning"),
    ] {
        if !has {
            continue;
        }
        let at = |p| id(&f.turn, Some((part, p)));
        let Some((_, p)) = f.at.filter(|(open, _)| *open == part) else {
            row.push(button(show, at(0)));
            continue;
        };
        if p > 0 {
            row.push(button("◀ Earlier", at(p - 1)));
        }
        if p + 1 < f.pages {
            row.push(button("Later ▶", at(p + 1)));
        }
        row.push(button(hide, id(&f.turn, None)));
    }
    // A select needs its own row. Otherwise fill the tool buttons' row
    // before starting another, keeping the same order and interaction ids.
    if let Some(Component::ActionRow(last)) = rows.last_mut() {
        if last
            .components
            .iter()
            .all(|c| matches!(c, Component::Button(_)))
        {
            let room = super::asked::MAX_BUTTONS.saturating_sub(last.components.len());
            last.components.extend(row.drain(..room.min(row.len())));
        }
    }
    if !row.is_empty() {
        rows.push(Component::ActionRow(ActionRow {
            id: None,
            components: row,
        }));
    }
    rows
}

/// A press on a fold, in the place `place`: sent to the place at once, so
/// presses reach it in the order they came, then acknowledged, and its
/// presser answered, in a task of its own, so the gateway's handler never
/// waits on the place. A press not taken within `WAIT` is cancelled. False
/// when the press is no fold's.
pub(super) fn pressed(
    shared: &Arc<Shared>,
    i: &Interaction,
    place: &mpsc::UnboundedSender<PlaceMsg>,
) -> bool {
    let Some(InteractionData::MessageComponent(c)) = &i.data else {
        return false;
    };
    let (fold, note) = (parse(&c.custom_id), parse_note(&c.custom_id));
    if fold.is_none() && note.is_none() {
        return false;
    }
    let Some(at) = i
        .channel
        .as_ref()
        .zip(i.message.as_ref())
        .map(|(ch, m)| (ch.id.get(), m.id.get()))
    else {
        // A fold's press on no message: nothing to show it on.
        return true;
    };
    let (reply, answer) = oneshot::channel();
    let state = Arc::new(AtomicU8::new(WAITING));
    let msg = match (fold, note) {
        (Some((turn, open)), _) => PlaceMsg::Fold(Box::new(Ask {
            turn,
            open,
            at,
            state: state.clone(),
            reply,
        })),
        (None, Some((post, open))) => PlaceMsg::Note(Box::new(note_press(
            NoteAsk { post, open, at },
            state.clone(),
            reply,
        ))),
        (None, None) => return false,
    };
    let sent = place.send(msg).is_ok();
    let (shared, i) = (shared.clone(), i.clone());
    tokio::spawn(async move {
        shared
            .respond(
                &i,
                InteractionResponseType::DeferredUpdateMessage,
                None,
                false,
            )
            .await;
        if !sent {
            return;
        }
        let told = answer_of(&state, answer, WAIT).await;
        if let Some(line) = said(told) {
            shared.followup(&i, line).await;
        }
    });
    true
}

/// What a press's presser is told: its place's answer, or, when none came
/// within `wait`, that it was dropped, unless its place took it first, whose
/// answer then follows.
async fn answer_of(state: &AtomicU8, mut answer: oneshot::Receiver<Told>, wait: Duration) -> Told {
    match tokio::time::timeout(wait, &mut answer).await {
        Ok(Ok(t)) => t,
        _ if dropped(state) => Told::Cancelled,
        _ => answer.await.unwrap_or(Told::Cancelled),
    }
}

/// A folded note's press, for its place's lane: taken just before its edit,
/// unless its presser stopped waiting; its presser answered once.
fn note_press(ask: NoteAsk, state: Arc<AtomicU8>, reply: oneshot::Sender<Told>) -> NotePress {
    NotePress {
        ask,
        take: Box::new(move || taken(&state)),
        then: Box::new(move |r| {
            let _ = reply.send(r.err().unwrap_or(Told::Shown));
        }),
    }
}

/// Take a press still waiting; false when its presser stopped waiting first.
fn taken(state: &AtomicU8) -> bool {
    state
        .compare_exchange(WAITING, TAKEN, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
}

/// Cancel a press still waiting; false when its place took it first.
fn dropped(state: &AtomicU8) -> bool {
    state
        .compare_exchange(WAITING, DROPPED, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
}

/// A turn's planning, for its place to fold (issue 153): which place and turn,
/// each loop's words, and where the fold goes back.
pub(crate) struct Planning {
    target: String,
    turn: String,
    words: Vec<String>,
    reply: oneshot::Sender<Option<Op>>,
}

impl Shared {
    /// The fold of `turn` with its planning, `words`, from the place at
    /// `target` that speaks for `session`: None when that place does not fold,
    /// cannot read the turn, or did not answer in time. A place never waits on
    /// its lane, so its lane may wait here. With no place for the session (a
    /// start, whose lanes send what waited before any place stands; a
    /// conversation the place has moved on from), it is made from the
    /// session's nodes alone, in the place's words.
    pub(crate) async fn fold_planning(
        &self,
        session: &str,
        target: &str,
        turn: &str,
        words: Vec<String>,
    ) -> Option<Op> {
        let place = self.routes.lock().unwrap().by_session.get(session).cloned();
        let Some(place) = place.or_else(|| self.task_threads.place_of(session)) else {
            let show = self.place_bits.get(target.strip_prefix("discord:")?).show;
            let mut r = self.renderer();
            r.read_turns(vec![turn], &self.nodes(session));
            return match r.plan(turn, words) {
                true => View::new(show).plan(turn, &r),
                false => None,
            };
        };
        let (reply, answer) = oneshot::channel();
        let ask = Planning {
            target: target.to_string(),
            turn: turn.to_string(),
            words,
            reply,
        };
        place.send(PlaceMsg::Planning(Box::new(ask))).ok()?;
        tokio::time::timeout(PLAN_WAIT, answer).await.ok()?.ok()?
    }

    /// How the place whose channel is `channel` shows its steps and notes: a
    /// bound channel's word, or a DM's by its user. A channel bound nowhere
    /// is folded, as a place that says nothing is.
    pub(crate) fn steps_in(&self, channel: u64) -> Steps {
        let user = {
            let r = self.routes.lock().unwrap();
            r.dm_channel
                .iter()
                .find(|(_, c)| **c == channel)
                .map(|(u, _)| *u)
        };
        let key = user.map_or_else(|| format!("channel:{channel}"), |u| format!("dm:{u}"));
        self.place_bits.get(&key).steps
    }

    /// The lane `target` is back from an outage and every post that waited
    /// has gone: its place writes its folds once more (`Place::lane_back`).
    pub(crate) fn lane_back(&self, target: &str) {
        let r = self.routes.lock().unwrap();
        let id = |p: &str| target.strip_prefix(p).and_then(|x| x.parse::<u64>().ok());
        let place = match (id("discord:channel:"), id("discord:dm:")) {
            (Some(c), _) => r.by_channel.get(&c),
            (_, Some(u)) => r.by_dm_user.get(&u),
            _ => None,
        };
        if let Some(tx) = place {
            let _ = tx.send(PlaceMsg::LaneBack);
        }
    }
}

impl Place {
    /// A press on one of this place's folds: its lane checks it first, and
    /// only when the lane will write the fold does the place show it
    /// (`fold_show`), in this actor's order with every other update of it.
    pub(super) fn fold_asked(&mut self, ask: Ask) {
        let tx = self.tx.clone();
        let press = Press {
            key: format!("{}{SUFFIX}", ask.turn),
            at: ask.at,
            then: Box::new(move |checked| match checked {
                Ok(()) => {
                    let _ = tx.send(PlaceMsg::FoldShow(Box::new(ask)));
                }
                Err(why) => {
                    let _ = ask.reply.send(why);
                }
            }),
        };
        let _ = self.lane.send(LaneMsg::Press(Box::new(press)));
    }

    /// A press its lane will write: the fold as it shows now, from the
    /// renderer, which reads the session's turns back once when it does not
    /// hold the turn, else from that turn read back alone (`one_turn`), sent
    /// to the lane as the fold's latest state. A press
    /// its presser has stopped waiting for changes nothing.
    pub(super) async fn fold_show(&mut self, ask: Ask) {
        if !taken(&ask.state) {
            return;
        }
        if !self.renderer.knows(&ask.turn) && !self.renderer.was_rebuilt() {
            self.read_back();
        }
        let old = match self.renderer.knows(&ask.turn) {
            true => None,
            false => Some(self.one_turn(&ask.turn).await),
        };
        let r = old.as_ref().unwrap_or(&self.renderer);
        let told = match self.view.press(&ask.turn, ask.open, r) {
            Ok((content, buttons)) => {
                let _ = self.lane.send(LaneMsg::Live(Op::Upsert {
                    key: format!("{}{SUFFIX}", ask.turn),
                    content,
                    buttons,
                }));
                Told::Shown
            }
            Err(Unshown::Hidden) => Told::Hidden,
            Err(Unshown::TooOld) => Told::TooOld,
        };
        // A turn read back for this press alone is not held: the place could
        // not make its fold again (a rebind, an outage's end), and would write
        // it without what it holds. Its next press reads it back again.
        if old.is_some() {
            self.view.forget(&ask.turn);
        }
        let _ = ask.reply.send(told);
    }

    /// A reply's post folds its turn's planning away (issue 153,
    /// `courier/planning.rs`): the turn's fold with it, which goes to the lane
    /// as live progress first, after any older state of the fold on its way
    /// there, then back to the post, which writes it.
    pub(super) fn plan_asked(&mut self, ask: Planning) {
        let fold = self.plan(&ask.target, &ask.turn, ask.words);
        if let Some(op) = &fold {
            let _ = self.lane.send(LaneMsg::Live(op.clone()));
        }
        let _ = ask.reply.send(fold);
    }

    fn plan(&mut self, target: &str, turn: &str, words: Vec<String>) -> Option<Op> {
        if target != self.target || self.view.show().steps == Steps::Open {
            return None;
        }
        if !self.renderer.knows(turn) && !self.renderer.was_rebuilt() {
            self.read_back();
        }
        if !self.renderer.plan(turn, words) {
            return None;
        }
        self.view.plan(turn, &self.renderer)
    }

    /// A press on a folded note: its lane checks and writes it.
    pub(super) fn note_asked(&self, n: Box<NotePress>) {
        let _ = self.lane.send(LaneMsg::NotePress(n));
    }

    /// Its lane is back from an outage, every post that waited gone: each
    /// fold the place still holds is written once more, as it shows now. An
    /// update the outage dropped is not lost, and nothing was kept meanwhile.
    pub(super) fn lane_back(&mut self) {
        for op in self.view.resend(&self.renderer) {
            let _ = self.lane.send(LaneMsg::Live(op));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A note's press id says its post and whether it opens; a turn's id is
    /// no note's, and a note's no turn's.
    #[test]
    fn a_note_press_id_carries_its_post() {
        assert_eq!(parse_note("fold:no:act_1"), Some(("act_1".into(), true)));
        assert_eq!(parse_note("fold:nc:act_1"), Some(("act_1".into(), false)));
        for bad in ["fold:no:", "fold:o:0:turn_a", "fold:c:turn_a", "src:no:x"] {
            assert_eq!(parse_note(bad), None, "{bad}");
        }
        assert_eq!(parse("fold:no:act_1"), None);
    }

    /// The press's wait, on a clock the test drives (tokio's paused time):
    /// no answer within it, and the press is dropped and told so, and its
    /// place can no longer take it; an answer within it is told as it is;
    /// a press its place took just before the wait ended is told its own
    /// answer when it comes, never "dropped".
    #[tokio::test(start_paused = true)]
    async fn a_press_not_taken_within_its_wait_is_dropped_and_never_taken() {
        let state = Arc::new(AtomicU8::new(WAITING));
        let (reply, answer) = oneshot::channel::<Told>();
        let told = tokio::spawn({
            let state = state.clone();
            async move { answer_of(&state, answer, WAIT).await }
        });
        tokio::time::advance(WAIT + Duration::from_millis(1)).await;
        assert_eq!(told.await.unwrap(), Told::Cancelled);
        assert_eq!(state.load(Ordering::Acquire), DROPPED);
        let taken = state.compare_exchange(WAITING, TAKEN, Ordering::AcqRel, Ordering::Acquire);
        assert!(taken.is_err(), "its place can no longer take it");
        drop(reply);

        let state = Arc::new(AtomicU8::new(WAITING));
        let (reply, answer) = oneshot::channel::<Told>();
        let told = tokio::spawn({
            let state = state.clone();
            async move { answer_of(&state, answer, WAIT).await }
        });
        tokio::time::advance(WAIT / 2).await;
        reply.send(Told::Shown).unwrap();
        assert_eq!(told.await.unwrap(), Told::Shown);

        let state = Arc::new(AtomicU8::new(WAITING));
        let (reply, answer) = oneshot::channel::<Told>();
        let told = tokio::spawn({
            let state = state.clone();
            async move { answer_of(&state, answer, WAIT).await }
        });
        assert!(state
            .compare_exchange(WAITING, TAKEN, Ordering::AcqRel, Ordering::Acquire)
            .is_ok());
        tokio::time::advance(WAIT * 2).await;
        reply.send(Told::Hidden).unwrap();
        assert_eq!(told.await.unwrap(), Told::Hidden, "its own answer");
    }

    /// At its place: a press its presser dropped changes nothing (nothing
    /// for the lane, no answer); a press still waiting is taken, and told.
    #[tokio::test]
    async fn a_dropped_press_changes_nothing_at_its_place() {
        use theseus_core::secrets::SecretBoard;
        use theseus_core::session::SessionRecord;
        use theseus_protocol::SessionKind;
        let d = tempfile::tempdir().unwrap();
        let core = super::super::tests::core_with(d.path(), SecretBoard::empty(), |_| {});
        let rec = SessionRecord::new(SessionKind::Conversation, None);
        let sid = rec.session_id.clone();
        core.store.put_session(&sid, &rec).unwrap();
        let (mut place, _mailbox) = super::super::tests::place_for_tests(&core, &sid);
        let (lane_tx, mut lane) = mpsc::unbounded_channel();
        place.lane = lane_tx;
        let ask = |state: &Arc<AtomicU8>| {
            let (reply, answer) = oneshot::channel();
            let a = Ask {
                turn: "turn_gone".into(),
                open: Some((Part::Steps, 0)),
                at: (1, 2),
                state: state.clone(),
                reply,
            };
            (a, answer)
        };
        let state = Arc::new(AtomicU8::new(WAITING));
        assert!(dropped(&state));
        let (a, mut answer) = ask(&state);
        place.fold_show(a).await;
        assert!(lane.try_recv().is_err(), "nothing for the lane");
        assert!(answer.try_recv().is_err(), "no answer");
        assert_eq!(state.load(Ordering::Acquire), DROPPED);

        let state = Arc::new(AtomicU8::new(WAITING));
        let (a, mut answer) = ask(&state);
        place.fold_show(a).await;
        assert_eq!(state.load(Ordering::Acquire), TAKEN);
        assert_eq!(answer.try_recv(), Ok(Told::TooOld));
        assert!(!dropped(&state), "taken: no longer cancellable");
    }

    /// A press id says its turn and page, and nothing else reads as one.
    #[test]
    fn a_press_id_carries_the_turn_and_the_page() {
        let t = "turn_01JABCDEF";
        for part in [Part::Steps, Part::Planning] {
            let at = Some((part, 3));
            assert_eq!(parse(&id(t, at)), Some((t.to_string(), at)));
        }
        assert_eq!(parse(&id(t, None)), Some((t.to_string(), None)));
        for bad in [
            "fold:o:x:turn_a",
            "fold:p:x:turn_a",
            "fold:c:",
            "fold:z:turn_a",
            "src:a:b",
            "fold:o:1",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        assert!(
            id(&"t".repeat(80), Some((Part::Planning, 99))).len() <= 100,
            "Discord's 100"
        );
    }

    #[test]
    fn fold_buttons_fill_tool_rows_but_never_share_a_select_row() {
        for (tools, page, expected) in [
            (1, None, vec![2]),
            (4, None, vec![5]),
            (4, Some(1), vec![5, 2]),
            (5, None, vec![5, 1]),
            (6, None, vec![1, 1]),
        ] {
            let f = FoldButtons {
                turn: "turn_a".into(),
                pages: 3,
                at: page.map(|p| (Part::Steps, p)),
                steps: true,
                planning: false,
                menu: (0..tools)
                    .map(|n| crate::render::Asked {
                        undo: false,
                        tool: format!("tool{n}"),
                        correlation_id: None,
                    })
                    .collect(),
            };
            let rows = buttons(&f);
            let sizes: Vec<_> = rows
                .iter()
                .map(|c| match c {
                    Component::ActionRow(r) => r.components.len(),
                    _ => panic!("expected an action row"),
                })
                .collect();
            assert_eq!(sizes, expected);
        }
    }

    /// Closed: Show steps alone. Open: the pages' buttons where there is a
    /// page that way, and Hide steps.
    #[test]
    fn the_buttons_open_page_and_close() {
        let labels = |f: &FoldButtons| -> Vec<String> {
            buttons(f)
                .into_iter()
                .flat_map(|r| match r {
                    Component::ActionRow(r) => r.components,
                    c => vec![c],
                })
                .filter_map(|c| match c {
                    Component::Button(b) => b.label,
                    _ => None,
                })
                .collect()
        };
        let f = |page: Option<usize>, pages| FoldButtons {
            turn: "turn_a".into(),
            at: page.map(|p| (Part::Steps, p)),
            pages,
            steps: true,
            ..Default::default()
        };
        assert_eq!(labels(&f(None, 1)), ["Show steps"]);
        assert_eq!(labels(&f(Some(0), 1)), ["Hide steps"]);
        assert_eq!(labels(&f(Some(0), 3)), ["Later ▶", "Hide steps"]);
        assert_eq!(
            labels(&f(Some(1), 3)),
            ["◀ Earlier", "Later ▶", "Hide steps"]
        );
        assert_eq!(labels(&f(Some(2), 3)), ["◀ Earlier", "Hide steps"]);
        // With planning (issue 153): two buttons a reader can tell apart, one
        // part open at a time, and never two of one id on a message.
        let both = |at, pages| FoldButtons {
            planning: true,
            at,
            ..f(None, pages)
        };
        let planning = |p| Some((Part::Planning, p));
        assert_eq!(labels(&both(None, 1)), ["Show steps", "Show planning"]);
        assert_eq!(
            labels(&both(Some((Part::Steps, 1)), 3)),
            ["◀ Earlier", "Later ▶", "Hide steps", "Show planning"]
        );
        assert_eq!(
            labels(&both(planning(1), 3)),
            ["Show steps", "◀ Earlier", "Later ▶", "Hide planning"]
        );
        let alone = FoldButtons {
            steps: false,
            ..both(planning(0), 1)
        };
        assert_eq!(labels(&alone), ["Hide planning"]);
        for at in [None, Some((Part::Steps, 1)), planning(1)] {
            let ids: Vec<String> = buttons(&both(at, 3))
                .into_iter()
                .flat_map(|r| match r {
                    Component::ActionRow(r) => r.components,
                    c => vec![c],
                })
                .filter_map(|c| match c {
                    Component::Button(b) => b.custom_id,
                    _ => None,
                })
                .collect();
            let once: std::collections::BTreeSet<&String> = ids.iter().collect();
            assert_eq!(once.len(), ids.len(), "{ids:?}");
        }
    }
}
