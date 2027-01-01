//! The owner's notices place for the operator lane (theseus-nuqut): the
//! announcement place, `theseus-notify`, bound by `notify = true` in the
//! bindings file or `notify here` said in a private place. It takes the
//! announcements (`theseus_core::outbox::announces`) and every FYI note
//! (`owner_note::Kind::Fyi`) of a kind on [`INFORMING`]; everything that
//! needs the owner keeps his DM. With none bound, every post keeps the DM.
//! The owner's rule (issue 100, 2026-12-11): "async, timed, scheduled" goes
//! here, conversational stays in the DM; a post that says `"announce": false`
//! is conversational and keeps the DM whatever its kind and head say
//! (`docs/design/notify-channel.md`).
//!
//! The DM never waits on the notices place:
//! - an FYI whose write there Discord refuses for good (the channel is gone,
//!   or the bot may not post there) is written to the DM once instead, unless
//!   an earlier send of it may have landed, which is never sent again;
//! - an FYI whose write there meets an absent or busy Discord waits aside
//!   ([`State`]), with the FYIs for that place after it, and the lane goes on
//!   with the posts after them; they are tried again on their own backoff.

use std::time::Duration;

use serde_json::{json, Value};
use theseus_core::outbox::{body_of, kind_of as post_kind};
use theseus_core::owner_note::{kind_of, Kind};
use theseus_kernel::Action;

use super::{Lane, Plan, SendErr, Write, BACKOFF_MAX};
use crate::render::{self, Buttons};

/// The post kinds whose producers write an FYI that answers no conversation:
/// the ontology's mint, Jev's pause, a daemon notice, a restart, the disk
/// coming back, an MCP change, the self notes of a join, a note of an
/// act done unasked with its Undo (issue 57), and the notice an older build
/// staged of a conversation's injection flag (issue 54). A post of any
/// other kind keeps the DM whatever its words say.
pub(super) const INFORMING: &[&str] = &[
    "onto_card",
    "jev_paused",
    "notice",
    "restarted",
    "disk",
    "mcp_changed",
    "mcp_prompt_changed",
    "self_join",
    "told",
    "content_flag",
];

/// Whether a post of `kind` whose finished words are `content` only informs
/// the owner: its kind is on [`INFORMING`] and its head says FYI.
pub(super) fn informs(kind: &str, content: &str) -> bool {
    INFORMING.contains(&kind) && kind_of(content) == Some(Kind::Fyi)
}

/// What the lane keeps about the notices place between posts.
#[derive(Default)]
pub(super) struct State {
    /// Set while a post is planned whose write goes to the notices place as
    /// an FYI: the DM it would have had.
    pub(super) dm: Option<(u64, String)>,
    /// The post the notices place refused last, which went to the DM: tried
    /// again (the DM was away in the middle of it), it goes on there.
    fell: Option<String>,
    /// The FYIs waiting aside, oldest first, by correlation id.
    parked: Vec<String>,
    /// When the waiting FYIs are tried again.
    until: Option<tokio::time::Instant>,
    attempt: u32,
    /// Where the post being written went, when it left its own place (`aside.rs`).
    pub(super) aside: Option<u64>,
}

impl State {
    /// When the lane wakes for the waiting FYIs.
    pub(super) fn wake(&self) -> Option<tokio::time::Instant> {
        self.until.filter(|_| !self.parked.is_empty())
    }

    /// Whether the notices place is waited out now: FYIs for it go aside
    /// untried.
    fn waits(&self) -> bool {
        self.until
            .is_some_and(|at| tokio::time::Instant::now() < at)
    }
}

/// What the record of a post keeps beside its message: the place, and the words it said, unless the post is his alone
/// (the day, from his calendar: issue 167).
pub(super) fn kept(body: &Value, place: impl serde::Serialize, said: &str) -> Value {
    match body[theseus_core::outbox::PRIVATE_KEY].as_bool() {
        Some(true) => json!({"place": place}),
        _ => json!({"place": place, "text": said}),
    }
}

impl Lane {
    /// `plan`, but of what was told again, or taken back, while it waited: that is not sent, and what follows it says it.
    pub(super) async fn planned(&mut self, a: &Action) -> Result<Plan, SendErr> {
        let id = &a.correlation_id;
        let body = body_of(a);
        if post_kind(a) == "plan_told"
            && !theseus_core::project::asked::stands(&self.shared.core, id, body)
        {
            return Ok(Plan::nothing("told again, or taken back, while it waited"));
        }
        let plan = self.plan(a).await?;
        if body[theseus_core::outbox::AGAIN_OF_KEY].is_string() {
            (plan.writes.iter()).for_each(|w| self.write_anew(&w.key, id));
        }
        Ok(plan)
    }

    /// Where post `a` goes ([`Lane::informed`]): the DM, once the notices place
    /// has refused it.
    pub(super) fn placed(
        &mut self,
        a: &Action,
        body: &Value,
        content: &str,
        dm: (u64, String),
    ) -> (u64, String) {
        match self.notices_refused(&a.correlation_id) {
            true => dm,
            false => self.informed(post_kind(a), body, content, dm),
        }
    }

    /// A post's one message `w`, or, for a digest whose words are longer than
    /// Discord takes in one (one of a full hour), as many as they need, cut as
    /// a reply is: Discord refused it whole, and it fell to the owner's DM. The
    /// last is `w` itself, with its key and its ping; those before it are
    /// silent. The vault's values go out of the words before the cut, which
    /// could leave half of one in each part. A digest alone: what writes over
    /// another post later (a notice's label) knows one message of it.
    pub(super) fn in_parts(&self, kind: &str, mut w: Write) -> Vec<Write> {
        if kind != "digest" || render::post::units(&w.content) <= render::DISCORD_LIMIT {
            return vec![w];
        }
        let words = self.shared.core.exits.text(&w.content).0.into_owned();
        let mut parts = render::split_text(&words, render::PART_LIMIT);
        w.content = parts.pop().unwrap_or_default();
        let mut out: Vec<Write> = Vec::with_capacity(parts.len() + 1);
        for (i, content) in parts.into_iter().enumerate() {
            out.push(Write {
                key: format!("{}:part{i}", w.key),
                content,
                buttons: Buttons::Keep,
                ping: false,
                mentions: vec![],
                ..w.clone()
            });
        }
        out.push(w);
        out
    }

    /// The notices place, when one is chosen, else `dm`: the owner's own word
    /// first (`notify here`, while this daemon binds that place), then the
    /// bindings file's `notify = true`, then the channel found or made for
    /// them (issue 122, `Shared::announcement_place`). A `notify off` keeps
    /// `dm`, as does a daemon that has none.
    pub(super) fn notices_place(&self, dm: (u64, String)) -> (u64, String) {
        self.shared.announcement_place().unwrap_or(dm)
    }

    /// Whether the notices place, when one is bound instead of the place `here`, is private by the
    /// rule a press is judged by: there, the owner's press counts. None bound is private enough:
    /// the post stays `here`.
    pub(super) fn notices_private(&self, here: u64, target: &str) -> bool {
        let to = self.notices_place((here, target.to_string()));
        // The place's own target, by its channel: the second half is a label for some sources.
        to.0 == here || self.shared.is_private(&format!("discord:channel:{}", to.0))
    }

    /// Where an operator post whose words are `content` goes: the notices
    /// place for an announcement, as [`Lane::announced`] says, and for an FYI
    /// that [`informs`]; `dm` for everything else. An FYI whose place is not
    /// one this daemon binds goes to `dm`. An FYI sent to the notices place
    /// leaves `dm` with the lane, for [`Lane::refused_to_dm`].
    pub(super) fn informed(
        &mut self,
        kind: &str,
        body: &Value,
        content: &str,
        dm: (u64, String),
    ) -> (u64, String) {
        // Conversational (`"announce": false`, issue 100): the DM, whatever the kind and head say.
        if theseus_core::outbox::conversational(body) {
            return dm;
        }
        if theseus_core::outbox::announces(body) || !informs(kind, content) {
            return self.announced(body, dm);
        }
        let to = self.notices_place(dm.clone());
        if to.0 == dm.0 {
            return to;
        }
        if self.shared.binds(&format!("discord:channel:{}", to.0)) {
            self.notices.dm = Some(dm);
            return to;
        }
        tracing::info!(
            kind,
            place = %to.1,
            "an FYI's notices place is not one this daemon binds: it goes to the owner's DM"
        );
        dm
    }

    /// The next post to deliver: the oldest open one, but past the FYIs
    /// waiting aside until their wait is over.
    pub(super) fn next_post(&mut self) -> Option<Action> {
        let outbox = &self.shared.core.outbox;
        if self.notices.parked.is_empty() {
            return outbox.next_for(&self.target);
        }
        if !self.notices.waits() {
            // Their turn again, in order: the oldest is tried first.
            self.notices.parked.clear();
            return outbox.next_for(&self.target);
        }
        let parked = &self.notices.parked;
        outbox
            .open_for(&self.target)
            .into_iter()
            .find(|a| !parked.contains(&a.correlation_id))
    }

    /// Whether the notices place refused post `corr`, which went back to its place.
    pub(super) fn notices_refused(&self, corr: &str) -> bool {
        self.notices.fell.as_deref() == Some(corr)
    }

    /// Take what planning `a` left: `Some(Some(dm))` when its write goes to
    /// the notices place as an FYI, `Some(None)` for any other post. While
    /// that place is waited out, an FYI for it goes aside untried and `None`
    /// comes back.
    pub(super) fn take_notices_dm(&mut self, a: &Action) -> Option<Option<(u64, String)>> {
        let dm = self.notices.dm.take();
        if dm.is_some() && self.notices.waits() {
            self.notices.parked.push(a.correlation_id.clone());
            return None;
        }
        Some(dm)
    }

    /// What a write `w` of post `a` came to, once the notices place is
    /// counted: `None` when an FYI's write there met an absent or busy
    /// Discord, and it waits aside ([`Lane::park`]); the DM's write when the
    /// place refused a new FYI for good and no earlier send of it may have
    /// landed, or refused a report that left its place (`notices` is then emptied, and `extra` names the DM);
    /// otherwise `wrote` itself.
    pub(super) async fn through_notices(
        &mut self,
        a: &Action,
        w: &Write,
        wrote: Result<Option<(u64, u64)>, SendErr>,
        (notices, maybe_landed, extra): (&mut Option<(u64, String)>, bool, &mut Value),
    ) -> Option<Result<Option<(u64, u64)>, SendErr>> {
        let (Err(e), Some(dm)) = (&wrote, notices.clone()) else {
            return Some(wrote);
        };
        if e.away {
            self.park(a, e);
            return None;
        }
        let create = w.message.is_none() && !self.msgs.contains_key(&w.key);
        if self.is_aside(w.channel) {
            // Never lost: its own place gets a message of its own, whatever stands in the other.
            self.msgs.remove(&w.key);
            self.sent.remove(&w.key);
        } else if !create || maybe_landed {
            return Some(wrote);
        }
        self.notices.fell = Some(a.correlation_id.clone());
        let to_dm = self.refused_to_dm(a, w, &dm, e).await;
        extra["place"] = json!(dm.1);
        extra["notices_refused"] = json!(true);
        *notices = None;
        Some(to_dm)
    }

    /// An FYI's write to the notices place met an absent or busy Discord: it
    /// waits aside, dispatched, and is tried again after a backoff of its own,
    /// while the posts behind it go on.
    pub(super) fn park(&mut self, a: &Action, e: &SendErr) {
        let n = &mut self.notices;
        n.attempt += 1;
        let delay = Duration::from_secs(1 << n.attempt.min(6)).min(BACKOFF_MAX);
        n.until = Some(tokio::time::Instant::now() + delay);
        n.parked.push(a.correlation_id.clone());
        if e.unsure {
            self.unsure.insert(a.correlation_id.clone());
        }
        self.shared.core.outbox.error("discord", e.message.clone());
        if self.notices.attempt == 1 {
            tracing::warn!(
                kind = post_kind(a),
                waiting = self.notices.parked.len(),
                error = %e.message,
                "the notices place did not take an FYI: it waits, and the DM's posts go on"
            );
        }
    }

    /// A post is written; `there`, when its write reached the notices place.
    pub(super) fn notices_ok(&mut self, there: bool) {
        if there {
            (self.notices.attempt, self.notices.until) = (0, None);
        }
    }

    /// The notices place refused a new FYI's write for good: the same write
    /// goes to the owner's DM, once. One log line says so.
    pub(super) async fn refused_to_dm(
        &mut self,
        a: &Action,
        w: &Write,
        dm: &(u64, String),
        e: &SendErr,
    ) -> Result<Option<(u64, u64)>, SendErr> {
        tracing::info!(
            kind = post_kind(a),
            error = %e.message,
            "the notices place refused an FYI: it goes to the owner's DM"
        );
        let mut to_dm = w.clone();
        to_dm.channel = dm.0;
        // Folded in the DM as any DM note is (`fold_note.rs`, issue 56).
        self.note_write(a, &to_dm).await
    }
}

#[cfg(test)]
mod tests {
    use theseus_core::owner_note::{note, Kind};

    use super::{informs, INFORMING};

    #[test]
    fn only_an_fyi_of_an_informing_kind_informs() {
        let fyi = note(Kind::Fyi, "Theseus started keeping track", "a word", "x");
        for k in INFORMING {
            assert!(informs(k, &fyi), "{k}");
        }
        // Never these, whatever their words say: each can ask the owner.
        for k in [
            "standing_card",
            "plan_told",
            "card_question",
            "retraction",
            "persona_soul",
            "hands_alert",
            "spend_ceiling",
            "self_keel",
            "self_narrow",
            "self_narrow_red",
            "self_halt",
            "seal_card",
            "link_card",
            "privacy_warning",
            "home_size",
            "needs_you",
            "jev_notice",
            "",
        ] {
            assert!(!informs(k, &fyi), "{k}");
        }
        for k in [Kind::Action, Kind::Decision, Kind::Alert, Kind::Reminder] {
            assert!(!informs("notice", &note(k, "T", "why", "")), "{k:?}");
        }
        assert!(!informs("notice", "plain words with no head"));
    }

    /// Where a post of each kind goes by its kind alone, with the announcement place bound.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Route {
        /// Always the announcement place (`ANNOUNCEMENT_KINDS`), unless the body says
        /// `"announce": false`.
        Announces,
        /// The announcement place when its head says FYI (`INFORMING`), else the DM.
        Informs,
        /// The DM, unless the body says `"announce": true`.
        Dm,
    }

    /// Every operator kind, classified once by the owner's rule (issue 100, 2026-12-11: "the
    /// distinction should be 'async, timed, scheduled' vs conversational"), with why. A kind whose
    /// sites differ is settled per post by `ANNOUNCE_KEY` (named in its reason).
    const ROUTES: &[(&str, Route, &str)] = &[
        ("notice", Route::Informs, "many producers: an FYI moves; a turn's FYI says announce false; an Alert or a plain line stays"),
        ("hands_alert", Route::Dm, "runaway mode refuses AWS acts; the hourly line's FYI says announce true"),
        ("restarted", Route::Informs, "a restart onto the vault's config, asking nothing"),
        ("disk", Route::Informs, "low or back is an FYI; below the floor stops jobs, an Alert"),
        ("mcp_changed", Route::Informs, "a server's tools changed"),
        ("mcp_prompt_changed", Route::Informs, "a server's prompt changed; the use went ahead"),
        ("needs_you", Route::Dm, "asks"),
        ("jev_notice", Route::Dm, "a flagged call with its label buttons: every one says announce true (build 304), and a shared notify place gets none"),
        ("jev_paused", Route::Informs, "the day's brake on warnings"),
        ("jev_labeled", Route::Dm, "edits the jev_notice in place"),
        ("spend_ceiling", Route::Dm, "a stop that can halt work; a background rule's, the AWS month warning's and Google upkeep's say announce true"),
        ("self_build", Route::Announces, "a self build's news"),
        ("self_build_red", Route::Announces, "a self build's news"),
        ("self_digest", Route::Announces, "the loop's nightly and weekly digests"),
        ("self_halt", Route::Dm, "the loop stopped and needs him"),
        ("self_keel", Route::Dm, "asks for his keel acknowledgement"),
        ("self_join", Route::Informs, "a conflict, an install, a revert are FYIs; a card asks; his veto done says announce false"),
        ("self_narrow", Route::Dm, "asks"),
        ("self_narrow_red", Route::Dm, "suggests he revert"),
        ("retraction", Route::Dm, "asks"),
        ("seal_card", Route::Dm, "a card (no producer)"),
        ("link_card", Route::Dm, "a card (no producer)"),
        ("initiative", Route::Announces, "the morning note"),
        ("standing_card", Route::Dm, "a card (no producer)"),
        ("plan_told", Route::Dm, "names his tasks, which are his alone"),
        ("digest", Route::Announces, "the posted digest"),
        ("privacy_warning", Route::Dm, "no producer"),
        ("onto_card", Route::Informs, "a mint or a link is an FYI with its Undo; an ask stays"),
        ("home_size", Route::Dm, "no producer"),
        ("persona_soul", Route::Dm, "asks"),
        ("card_question", Route::Dm, "asks"),
        ("told", Route::Informs, "an act done in his turn: says announce false"),
        ("mcp_sign_in", Route::Dm, "a button he must press"),
        ("proposal_card", Route::Dm, "asks"),
        ("google_sign_in", Route::Dm, "a button he must press"),
        ("aws_alerts", Route::Dm, "a button he must press"),
        ("defcon", Route::Dm, "a worsening, with Acknowledge: urgency stays in the DM"),
    ];

    /// KEY (issue 100): every operator kind is classified exactly once, the table agrees with
    /// `ANNOUNCEMENT_KINDS` and `INFORMING`, and both stay inside `OPERATOR_KINDS` (the one
    /// informing kind outside it, the content flag, is staged to a place, not the operator).
    #[test]
    fn every_operator_kind_is_classified_once_and_the_lists_agree() {
        use theseus_core::outbox::{announces, ANNOUNCEMENT_KINDS, ANNOUNCE_KEY, OPERATOR_KINDS};
        let mut seen = std::collections::BTreeSet::new();
        for (k, route, why) in ROUTES {
            assert!(seen.insert(*k), "{k} is classified twice");
            assert!(OPERATOR_KINDS.contains(k), "{k} is no operator kind");
            assert!(!why.is_empty(), "{k}");
            assert_eq!(
                *route == Route::Announces,
                ANNOUNCEMENT_KINDS.contains(k),
                "{k}"
            );
            assert_eq!(*route == Route::Informs, INFORMING.contains(k), "{k}");
            assert_eq!(
                announces(&serde_json::json!({"kind": k})),
                *route == Route::Announces,
                "{k}"
            );
            let quiet = serde_json::json!({"kind": k, ANNOUNCE_KEY: false});
            assert!(!announces(&quiet), "{k}: announce false keeps the DM");
        }
        for k in OPERATOR_KINDS {
            assert!(seen.contains(k), "{k} is not classified");
        }
        for k in INFORMING {
            assert!(
                // An older build's, staged to a place, not the operator.
                OPERATOR_KINDS.contains(k) || *k == "content_flag",
                "{k}"
            );
        }
    }
}
