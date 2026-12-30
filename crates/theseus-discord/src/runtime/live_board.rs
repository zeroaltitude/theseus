//! The live board and the cards' buttons in a place (theseus-2j2ka). A child
//! of `runtime`, apart from it for the shape budget's file ceiling.
//!
//! - **The board.** A place whose tasks changed (`PlaceMsg::Tasks`, from
//!   `tasks.rs`) draws its three parts (`Tasks::project`) as one V2 message and
//!   hands it to its lane under `render::BOARD_KEY` (`Buttons::V2`). The lane
//!   edits it, at most once in two seconds (`courier/v2.rs`). A place with
//!   nothing to show sends the empty board as an *idle* one: written only
//!   where a board is pinned already, so a restart cannot leave a stale
//!   "3 running" behind and no place gets a board for nothing.
//! - **The buttons.** `tb:` is the board's (Clear done, Quiet 1 h, the select,
//!   Answer ↗, and the Stop in a task's view), `wa:` a card's or a view's
//!   answer. Each press is the place's to handle (`PlaceMsg::Press`): an
//!   answer is `work.answer` as the presser, so the core judges it as it
//!   judges the CLI's; a refusal is told to the presser alone and the card
//!   keeps its buttons; a counted one is settled by the outbox's settle post
//!   on every surface that shows the card.
//! - **A task's view** is ephemeral: the presser's alone.

use serde_json::{json, Value};
use theseus_protocol::answer::{WorkAnswerParams, WorkAnswerResult};
use theseus_protocol::work::{answer_options, WorkKind};
use theseus_protocol::LedgerKind;
use tokio::sync::mpsc;
use twilight_http::request::Request;
use twilight_http::routing::Route as HttpRoute;
use twilight_model::application::interaction::{Interaction, InteractionData};
use twilight_model::channel::message::MessageFlags;
use twilight_model::http::interaction::InteractionResponseType;

use super::{Place, PlaceMsg, Shared};
use crate::courier::LaneMsg;
use crate::render::board_v2::{self, Parts};
use crate::render::{card_v2, panel_card, task_view, v2, Buttons, Op, BOARD_KEY};

/// A press on a board or a card, handed to the place it happened in.
pub(crate) struct TaskPress {
    pub(super) i: Interaction,
    pub(super) who: String,
    pub(super) custom_id: String,
    pub(super) values: Vec<String>,
}

impl Shared {
    /// Whether the board and the needs-you cards are Components V2: the
    /// config says so and this bot has not been refused one.
    pub(crate) fn v2_cards(&self) -> bool {
        self.core.cfg.discord.live_board && !self.tasks.v2_refused()
    }

    /// The bot cannot send V2: each place draws its text board instead.
    pub(crate) fn wake_places_for_board(&self) {
        self.broadcast(|| PlaceMsg::Board);
    }

    /// Answer an interaction with a V2 message: `kind` is 4 (a new message)
    /// or 7 (the pressed message, updated).
    pub(super) async fn respond_v2(
        &self,
        i: &Interaction,
        kind: u8,
        comps: &[Value],
        ephemeral: bool,
    ) {
        let mut flags = v2::IS_COMPONENTS_V2;
        if ephemeral && kind == 4 {
            flags |= MessageFlags::EPHEMERAL.bits();
        }
        let mut body = json!({"type": kind, "data": {"flags": flags, "components": comps,
                          "allowed_mentions": {"parse": []}}});
        let req = Request::builder(&HttpRoute::InteractionCallback {
            interaction_id: i.id.get(),
            interaction_token: &i.token,
            with_response: false,
        })
        .use_authorization_token(false)
        .json(&{
            crate::render::leaving::json(&self.core.exits, &mut body);
            body
        })
        .build();
        match req {
            Ok(req) => {
                if let Err(e) = self.interact.request::<Value>(req).await {
                    self.board.error("interaction response", None, e);
                }
            }
            Err(e) => self.board.error("interaction response", None, e),
        }
    }

    /// The pressed message, edited (after a deferred update).
    pub(super) async fn edit_original_v2(&self, i: &Interaction, comps: &[Value]) {
        let mut body = json!({"flags": v2::IS_COMPONENTS_V2, "components": comps,
                          "allowed_mentions": {"parse": []}});
        let req = Request::builder(&HttpRoute::UpdateInteractionOriginal {
            application_id: i.application_id.get(),
            interaction_token: &i.token,
        })
        .use_authorization_token(false)
        .json(&{
            crate::render::leaving::json(&self.core.exits, &mut body);
            body
        })
        .build();
        match req {
            Ok(req) => {
                if let Err(e) = self.interact.request::<Value>(req).await {
                    self.board.error("interaction edit", None, e);
                }
            }
            Err(e) => self.board.error("interaction edit", None, e),
        }
    }
}

/// A press on a board or a card: whether it was one, handed on to its place.
pub(super) fn work_interaction(
    i: &Interaction,
    place: &mpsc::UnboundedSender<PlaceMsg>,
    who: &str,
) -> bool {
    let Some(InteractionData::MessageComponent(c)) = &i.data else {
        return false;
    };
    if !c.custom_id.starts_with(board_v2::PREFIX)
        && !c.custom_id.starts_with(card_v2::PREFIX)
        && !crate::render::answer_v2::is_control(&c.custom_id)
    {
        return false;
    }
    let _ = place.send(PlaceMsg::Press(Box::new(TaskPress {
        i: i.clone(),
        who: who.to_string(),
        custom_id: c.custom_id.clone(),
        values: c.values.clone(),
    })));
    true
}

const GONE_PANEL: &str = "That panel is not on the board any more.";

impl Place {
    /// The boards' messages: a task record changed (the text board), the work
    /// engine's tasks changed (the live one), or a button was pressed.
    pub(super) async fn task_msg(&mut self, m: PlaceMsg) {
        match m {
            PlaceMsg::Press(p) => self.task_press(*p).await,
            PlaceMsg::Cmd(c) => self.task_cmd(*c).await,
            PlaceMsg::Board => self.board(),
            _ => {
                self.live_board();
                self.sync_task_threads();
                self.sync_task_posts();
            }
        }
    }

    /// Draw this place's tasks as the live board (`PlaceMsg::Tasks`).
    pub(super) fn live_board(&mut self) {
        // Drawn before the tasks are known it would say there are none, and before the routines and reminders are it
        // would take them off: the pinned one stands until both have been read, and is drawn then.
        let s = &self.shared;
        if !(s.v2_cards() && s.tasks_known() && s.tasks.future.read()) {
            return;
        }
        let Some(lane) = self.board_lane() else {
            return;
        };
        let also = self.shared.board_sessions(&self.target);
        let mut p = self.shared.tasks.project_with(&self.session_id, &also);
        let exits = &self.shared.core.exits;
        p.needs = crate::render::leaving::copy(exits, &p.needs).unwrap_or_default();
        p.working = crate::render::leaving::copy(exits, &p.working).unwrap_or_default();
        p.done = crate::render::leaving::copy(exits, &p.done).unwrap_or_default();
        p.panels = crate::render::leaving::copy(exits, &p.panels).unwrap_or_default();
        let quiet = self.shared.tasks.quiet_until(&self.target);
        // The task channel owns its scheduled items when there is one.
        let future = super::horizon::parts_for(&self.shared, &self.target, &self.session_id)
            .map(|p| crate::render::leaving::future(exits, p));
        let links = self.shared.task_links(&p);
        // Asked of the place it is drawn in: the board of his direct messages may lie in another channel.
        let drawn_in = self.board_target();
        let places = (self.shared).task_places(p.views(), &drawn_in);
        let comps = board_v2::render(&Parts {
            needs: &p.needs,
            working: &p.working,
            done: &p.done,
            panels: &p.panels,
            quiet_until_ms: quiet,
            future: future.as_ref(),
            now_ms: theseus_protocol::now_unix_ms(),
            links: &links,
            places: &places,
        });
        let content = serde_json::to_string(&comps).unwrap_or_default();
        let _ = lane.send(if p.is_empty() && future.is_none() {
            LaneMsg::BoardIdle(content)
        } else {
            LaneMsg::Live(Op::Upsert {
                key: BOARD_KEY.into(),
                content,
                buttons: Buttons::V2,
            })
        });
    }

    /// Clear done is the owner's one mark of having reviewed (`list.clear`, issue 156), so the terminal's list and the web
    /// UI leave the same tasks out. The daemon refuses what still asks for him, and that stays on every board: the
    /// tasks it did clear come back, and when it could clear none the presser is told.
    async fn clear_everywhere(&self, i: &Interaction, executions: Vec<String>) -> Vec<String> {
        if executions.is_empty() {
            return executions;
        }
        let params = theseus_protocol::list_clear::ListClearParams {
            executions,
            discord: super::origin_of(
                i.author().map(|u| u.id.get()),
                i.channel.as_ref().map(|c| c.id.get()),
                i.guild_id,
            ),
            ..Default::default()
        };
        let done: Result<theseus_protocol::list_clear::ListClearResult, _> = (self.shared.rpc)
            .call(theseus_protocol::method::LIST_CLEAR, params)
            .await;
        match done {
            Ok(r) => r.cleared.into_iter().map(|c| c.execution_id).collect(),
            Err(e) => {
                tracing::warn!(error = %e, "discord: Clear done cleared nothing");
                let page =
                    "Nothing was cleared: the daemon could not do it. Press Clear done again.";
                self.shared.follow_up(i, "clear done", page, &[]).await;
                Vec::new()
            }
        }
    }

    /// A press on the board or on a card (`PlaceMsg::Press`).
    pub(super) async fn task_press(&mut self, p: TaskPress) {
        let id = p.custom_id.clone();
        if let Some((q, option)) = card_v2::parse(&id) {
            if option == crate::render::answer_v2::OTHER {
                return self.shared.open_answer_modal(&p.i, q, option).await;
            }
            return self.answer_press(&p, q, option).await;
        }
        if self.more_press(&p, &id).await {
            return;
        }
        let s = self.shared.clone();
        match id.as_str() {
            board_v2::CLEAR | board_v2::QUIET => {
                s.respond(
                    &p.i,
                    InteractionResponseType::DeferredUpdateMessage,
                    None,
                    false,
                )
                .await;
                if id == board_v2::CLEAR {
                    let also = s.board_sessions(&self.target);
                    let ended = s.tasks.clear_done(&self.session_id, &also);
                    let seen = self.clear_everywhere(&p.i, ended).await;
                    s.task_posts.seen(&seen, &s.core.store);
                    s.task_posts.seen_items(&s.core.store);
                } else {
                    s.tasks.toggle_quiet(&self.target);
                }
                self.live_board();
            }
            board_v2::PICK | panel_card::PICK_EARLIER => match p.values.first() {
                Some(id) if panel_card::is_panel(id) => self.open_panel(&p, id).await,
                Some(task) => self.open_task(&p, task).await,
                None => {}
            },
            _ => self.one_press(&p, &id).await,
        }
    }

    /// A press that names one task or one panel.
    async fn one_press(&mut self, p: &TaskPress, id: &str) {
        let s = self.shared.clone();
        if let Some(panel) = id.strip_prefix(panel_card::DISMISS) {
            self.dismiss_panel(p, panel).await;
        } else if let Some(panel) = id.strip_prefix(panel_card::CLEAR) {
            self.clear_panel(p, panel).await;
        } else if let Some(task) = id.strip_prefix(board_v2::OPEN) {
            self.open_task(p, task).await;
        } else if let Some(task) = id.strip_prefix(task_view::STOP) {
            // Stop asks once more.
            let v = s.tasks.view(task);
            if let Some(v) = v.and_then(|v| crate::render::leaving::copy(&s.core.exits, &v)) {
                let ask = task_view::confirm_stop(&v);
                s.respond_v2(&p.i, 7, &ask, true).await;
            }
        } else if let Some(task) = id.strip_prefix(task_view::STOP_YES) {
            self.stop_task(p, task).await;
        } else if let Some(task) = id.strip_prefix(task_view::STOP_NO) {
            self.open_task_in_place(p, task).await;
        }
    }

    /// The views the panel `id` is drawn from, as they may leave.
    fn panel_views(&self, id: &str) -> Vec<theseus_protocol::work::WorkView> {
        let also = self.shared.board_sessions(&self.target);
        let views = self.shared.tasks.panel(&self.session_id, &also, id);
        crate::render::leaving::copy(&self.shared.core.exits, &views).unwrap_or_default()
    }

    /// A panel's card, to the presser alone.
    async fn open_panel(&self, p: &TaskPress, id: &str) {
        let s = &self.shared;
        match panel_card::card(&self.panel_views(id), id, s.core.kernel.now_ms()) {
            Some(c) => s.respond_v2(&p.i, 4, &c, true).await,
            None => s.tell(&p.i, GONE_PANEL.into()).await,
        }
    }

    /// Dismiss a panel's failures as one, as the presser; the core judges it.
    async fn dismiss_panel(&self, p: &TaskPress, id: &str) {
        let line = match self.panel_views(id).is_empty() {
            true => GONE_PANEL.to_string(),
            false => self.dismiss(&p.i, id).await,
        };
        self.shared.tell(&p.i, line).await;
    }

    /// Clear one ended panel: the same mark as Clear done, on its tasks alone.
    async fn clear_panel(&mut self, p: &TaskPress, id: &str) {
        let s = self.shared.clone();
        let views = self.panel_views(id);
        let g = theseus_protocol::work::panel::groups(&views);
        let tasks: Vec<String> = (g.iter().filter(|g| g.id == id && g.folds()))
            .flat_map(|g| g.tasks().map(|v| v.id.clone()))
            .collect();
        if tasks.is_empty() {
            let why = "It was not cleared: something in it still works or waits for you.";
            return s.tell(&p.i, why.into()).await;
        }
        s.respond(
            &p.i,
            InteractionResponseType::DeferredUpdateMessage,
            None,
            false,
        )
        .await;
        let seen = self.clear_everywhere(&p.i, tasks).await;
        s.task_posts.seen(&seen, &s.core.store);
        if !seen.is_empty() {
            let line = "✓ Cleared: it leaves your lists, and its record stays.";
            s.edit_original_v2(&p.i, &card_v2::closed(line)).await;
        }
        self.live_board();
    }

    /// A task's view, to the presser alone.
    async fn open_task(&self, p: &TaskPress, task: &str) {
        let s = &self.shared;
        let Some(v) = s.tasks.view(task) else {
            s.respond(
                &p.i,
                InteractionResponseType::ChannelMessageWithSource,
                Some("That task is not on the board any more.".into()),
                true,
            )
            .await;
            return;
        };
        s.respond_v2(&p.i, 4, &self.detail_of(&v), true).await;
    }

    /// The same view, in the message the presser's press came from.
    async fn open_task_in_place(&self, p: &TaskPress, task: &str) {
        if let Some(v) = self.shared.tasks.view(task) {
            self.shared
                .respond_v2(&p.i, 7, &self.detail_of(&v), true)
                .await;
        }
    }

    pub(super) fn detail_of(&self, v: &theseus_protocol::work::WorkView) -> Vec<Value> {
        let tasks = &self.shared.tasks;
        let exits = &self.shared.core.exits;
        let Some(v) = crate::render::leaving::copy(exits, v) else {
            return vec![];
        };
        let calls: Vec<String> = tasks
            .children_of(&v.id, WorkKind::Job)
            .into_iter()
            .map(|j| exits.text(&j.title).0.into_owned())
            .collect();
        let q = tasks
            .question_of(&v.id)
            .and_then(|q| crate::render::leaving::copy(exits, &q));
        let options = q.as_ref().map(answer_options);
        let place = self.shared.task_places([&v], &self.target);
        task_view::detail(
            &v,
            place.get(&v.id).map(String::as_str),
            &calls,
            q.as_ref().zip(options.as_deref()),
            &crate::render::leaving::copy(exits, &self.shared.comments_of(&v.id))
                .unwrap_or_default(),
            self.shared.core.kernel.now_ms(),
        )
    }

    /// Stop, sure: the same `task.cancel` as `/cancel`.
    async fn stop_task(&self, p: &TaskPress, task: &str) {
        let s = &self.shared;
        let target = s
            .tasks
            .view(task)
            .and_then(|v| v.session_id)
            .unwrap_or_else(|| task.to_string());
        let words = self
            .cancel_task(target, &p.who, "no wake of that name either")
            .await;
        s.respond_v2(&p.i, 7, &card_v2::closed(&words), true).await;
    }

    /// An answer pressed: `work.answer` as the presser.
    pub(super) async fn answer_press(&self, p: &TaskPress, question: &str, option: &str) {
        let s = &self.shared;
        // A keep card's form (issue 29): not an answer, the daemon is asked when it is submitted.
        if option == super::keep_form::OPTION {
            let discord = super::origin_of(
                p.i.author().map(|u| u.id.get()),
                p.i.channel.as_ref().map(|c| c.id.get()),
                p.i.guild_id,
            );
            return s.keep_form_open(&p.i, question, discord).await;
        }
        // An approval that needs the owner's second proof opens its form first.
        if theseus_protocol::answer::approves(option) {
            let discord = super::origin_of(
                p.i.author().map(|u| u.id.get()),
                p.i.channel.as_ref().map(|c| c.id.get()),
                p.i.guild_id,
            );
            if s.proof_form(&p.i, question, discord).await {
                return;
            }
        }
        s.respond(
            &p.i,
            InteractionResponseType::DeferredUpdateMessage,
            None,
            false,
        )
        .await;
        let discord = super::origin_of(
            p.i.author().map(|u| u.id.get()),
            p.i.channel.as_ref().map(|c| c.id.get()),
            p.i.guild_id,
        );
        let r = s
            .rpc
            .call::<_, WorkAnswerResult>(
                theseus_protocol::method::WORK_ANSWER,
                WorkAnswerParams {
                    question_id: question.to_string(),
                    option: option.to_string(),
                    author: Some(p.who.clone()),
                    discord,
                    ..Default::default()
                },
            )
            .await;
        let approve = theseus_protocol::answer::approves(option);
        s.core.binding_ledger(
            LedgerKind::DiscordConfirm,
            None,
            json!({"correlation_id": question, "approve": approve, "option": option, "by": p.who,
                   "ok": r.is_ok(), "error": r.as_ref().err().map(|e| e.message.clone())}),
        );
        match r {
            Err(e) if e.code == theseus_protocol::error_code::REFUSED => {
                // The answer did not count: the card keeps its buttons, and
                // only the presser is told why.
                let user = p.i.author().map(|u| u.id.get());
                let words = s.not_counted(&e, question, user);
                s.followup(&p.i, &words).await;
            }
            Err(e) => s.followup(&p.i, &format!("⚠️ Could not answer: {e}")).await,
            Ok(done) => {
                // An outbox card is settled by its settle post, on every
                // surface that shows it; any other message (a task's view)
                // is settled here.
                let ephemeral =
                    p.i.message.as_ref().is_some_and(|m| {
                        m.flags.is_some_and(|f| f.contains(MessageFlags::EPHEMERAL))
                    });
                if ephemeral || !s.core.outbox.has_card(&done.question_id) {
                    let word = if option.starts_with("choice:") {
                        // An ask's choice answers it: it neither approves nor declines.
                        "✅ **Answered**"
                    } else if approve {
                        "✅ **Approved**"
                    } else {
                        "❎ **Declined**"
                    };
                    let line = format!(
                        "{word} by {} · `…{}`",
                        p.who,
                        board_v2::short(&done.question_id)
                    );
                    s.edit_original_v2(&p.i, &card_v2::closed(&line)).await;
                }
            }
        }
    }
}

#[cfg(test)]
mod exit_tests {
    use super::*;

    #[tokio::test]
    async fn v2_create_and_edit_mask_known_values() {
        let d = tempfile::tempdir().unwrap();
        let fake = theseus_sim::fake_discord::FakeDiscord::start();
        let core = crate::runtime::tests::core_with(
            d.path(),
            theseus_core::secrets::SecretBoard::empty(),
            |c| c.discord.rest_proxy = Some(fake.addr.clone()),
        );
        let value = "vault-card-4c8e1f7a92b3";
        core.secrets.hold(
            "card_token",
            theseus_core::secrets::Secret::new(value.into()),
        );
        let (place, _) = crate::runtime::tests::place_for_tests(&core, "ses_exit");
        let i = crate::runtime::tests::slash(None, 42, 42, "task");
        let mut view = crate::render::task_view::tests::task();
        view.title = value.into();
        place
            .shared
            .respond_v2(&i, 4, &place.detail_of(&view), true)
            .await;
        let comps = vec![v2::container(None, vec![v2::text(value)])];
        place.shared.edit_original_v2(&i, &comps).await;
        let replies = fake.replies();
        assert_eq!(replies.len(), 2);
        for r in replies {
            let said = r.content.unwrap();
            assert!(!said.contains(value), "{said}");
            assert!(said.contains("[redacted:card_token]"), "{said}");
        }
    }
}
