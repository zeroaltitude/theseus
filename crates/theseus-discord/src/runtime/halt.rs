//! "halt self" (theseus-pw1q.2): a message whose first two words are `halt
//! self` (any case; the rest is why) throws self-improvement's kill switch,
//! through `self.halt` as its author with the message's ids, wherever the
//! binding reads it: a halt is anyone's. "resume self" releases it through
//! `self.resume`, the same way, and the core counts it only from an author
//! holding one of the owner's handles (`places::owner_anywhere`, the owner's
//! call of 2026-10-10); anyone else's is refused and ledgered there. The CLI's
//! `theseus self resume` and the web UI are the owner's too.

use theseus_protocol::rsi::{SelfHaltParams, SelfResumeParams, SelfSwitchResult};
use theseus_protocol::DiscordOrigin;
use twilight_model::application::command::Command;
use twilight_model::application::interaction::application_command::{
    CommandDataOption, CommandOptionValue,
};
use twilight_util::builder::command::{BooleanBuilder, CommandBuilder, StringBuilder};

use super::{Control, Place};

impl Control {
    /// The control typed words are, as their author's, whose ids only the message has.
    pub(super) fn by(self, origin: DiscordOrigin) -> Self {
        match self {
            Self::Trust(None) => Self::Trust(Some(origin)),
            Self::HaltSelf(why, None) => Self::HaltSelf(why, Some(origin)),
            Self::ResumeSelf(None) => Self::ResumeSelf(Some(origin)),
            cmd => cmd,
        }
    }
}

/// `/pause` and `/resume`: everything, or the task their option names.
pub(super) fn steer_commands() -> [Command; 2] {
    let one = |name: &str, what: &str| {
        CommandBuilder::new(
            name,
            what,
            twilight_model::application::command::CommandType::ChatInput,
        )
        .option(StringBuilder::new(
            "task",
            "One task, by its id or its title; without it, everything",
        ))
        .build()
    };
    [
        one(
            "pause",
            "Hold all of Theseus's work, or one task, until you resume it",
        ),
        one("resume", "Let the work you paused go on, or one task of it"),
    ]
}

/// What `/pause` or `/resume` asks, in the words it stands for.
pub(super) fn steer_control(
    verb: &str,
    options: &[CommandDataOption],
    origin: Option<DiscordOrigin>,
) -> Control {
    let task = options.iter().find_map(|o| match &o.value {
        CommandOptionValue::String(s) if o.name == "task" => Some(s.as_str()),
        _ => None,
    });
    let what = task.unwrap_or(theseus_core::rpc::hold::ALL);
    Control::Steer(format!("{verb} {what}"), origin)
}

/// One slash command of the place's list: `/stop` with its option, any other
/// as named (out of runtime.rs, which is at its line ceiling).
pub(super) fn command(name: &str, description: &str) -> Command {
    match name {
        "stop" => stop_command(),
        "tasks" => super::task_cmds::tasks_command(),
        _ => CommandBuilder::new(
            name,
            description,
            twilight_model::application::command::CommandType::ChatInput,
        )
        .build(),
    }
}

/// `/stop`, and its one option (theseus-cdcwr): `all`, default false, also cancels the conversation's tasks.
pub(super) fn stop_command() -> Command {
    CommandBuilder::new(
        "stop",
        "Stop what Theseus is doing here: its turn, jobs, and queued messages. The conversation goes on",
        twilight_model::application::command::CommandType::ChatInput,
    )
    .option(BooleanBuilder::new(
        "all",
        "Also cancel every task this conversation started (an owner's act); default no",
    ))
    .build()
}

/// The control a `/stop` is: `all:true` stops the tasks too, from the presser's place.
pub(super) fn stop_control(
    options: &[CommandDataOption],
    origin: Option<DiscordOrigin>,
) -> Control {
    let all = options
        .iter()
        .any(|o| o.name == "all" && matches!(o.value, CommandOptionValue::Boolean(true)));
    if all {
        Control::StopAll(origin)
    } else {
        Control::Stop
    }
}

/// `execution.stop`'s params for the control: a plain `/stop` sends what it always sent.
pub(super) fn stop_params(
    execution_id: String,
    by: &str,
    cmd: &Control,
) -> theseus_protocol::ExecutionStopParams {
    let (tasks, discord) = match cmd {
        Control::StopAll(origin) => (true, origin.clone()),
        _ => (false, None),
    };
    theseus_protocol::ExecutionStopParams {
        execution_id,
        author: Some(by.to_string()),
        tasks,
        keep_jobs: false,
        discord,
    }
}

/// What `/stop` answers: the plain answer, the count of tasks a `/stop all:true` cancelled, then what the
/// turn left running (theseus-7kha): the jobs this stop ended, and the ones it kept, naming who approved
/// each. `keep_jobs` is false here, so this is the path that reaches those leftovers; a stop is never
/// silent about them, as the CLI's `stop_line` is not.
pub(super) fn stop_words(r: &theseus_protocol::ExecutionStopResult) -> String {
    let mut out = super::stop_answer(r);
    if !r.cancelled.is_empty() {
        out.push_str(&format!(
            " {} task(s) cancelled with it.",
            r.cancelled.len()
        ));
    }
    if !r.left_ended.is_empty() {
        let ended: Vec<String> = r.left_ended.iter().map(|j| format!("`{j}`")).collect();
        out.push_str(&format!(
            " {} job(s) that had left something running were ended: {}.",
            r.left_ended.len(),
            ended.join(" ")
        ));
    }
    for k in &r.left_kept {
        out.push_str(&format!(
            " Job `{}` was kept running: `{}` approved it.",
            k.job, k.approved_by
        ));
    }
    out
}

/// The words a halt is: `Some(why)` when `text` begins `halt self`.
pub(super) fn words(text: &str) -> Option<Option<String>> {
    let mut w = text.split_whitespace();
    let (a, b) = (w.next()?, w.next()?);
    if !(a.eq_ignore_ascii_case("halt") && b.eq_ignore_ascii_case("self")) {
        return None;
    }
    let why = w.collect::<Vec<_>>().join(" ");
    Some((!why.is_empty()).then_some(why))
}

/// Whether `text` is the resume: its first two words `resume self`, any case.
pub(super) fn resume_words(text: &str) -> bool {
    let mut w = text.split_whitespace();
    matches!((w.next(), w.next()), (Some(a), Some(b))
        if a.eq_ignore_ascii_case("resume") && b.eq_ignore_ascii_case("self"))
}

impl Place {
    /// `text` as one of his commands over the work: the daemon's own answer, or none where it is none of them.
    pub(super) async fn steer_work(
        &self,
        text: &str,
        discord: Option<DiscordOrigin>,
        by: &str,
    ) -> Option<String> {
        let who = theseus_core::approval::Answerer {
            label: by.to_string(),
            surface: theseus_core::approval::Surface::Discord,
            discord,
            agent: None,
        };
        self.shared.core.steer_words(text, &who).await
    }

    /// Halt self-improvement as `by`, from where the message came.
    pub(super) async fn halt_self(
        &self,
        why: Option<String>,
        origin: Option<DiscordOrigin>,
        by: &str,
    ) -> String {
        let r = self
            .shared
            .rpc
            .call::<_, SelfSwitchResult>(
                theseus_protocol::method::SELF_HALT,
                SelfHaltParams {
                    why,
                    author: Some(by.to_string()),
                    discord: origin,
                },
            )
            .await;
        match r {
            Ok(r) if r.changed => "🛑 Self-improvement halted: nothing self-directed runs until \
                                   the owner resumes it (`theseus self resume`, or \"resume self\" \
                                   from the owner's own account)."
                .into(),
            Ok(_) => "🛑 Self-improvement was already halted.".into(),
            Err(e) => format!("⚠️ Could not halt self-improvement: {e}."),
        }
    }

    /// Ask the core to release the switch as `by`; it counts only the
    /// owner's.
    pub(super) async fn resume_self(&self, origin: Option<DiscordOrigin>, by: &str) -> String {
        self.shared.resume_self_words(origin, by).await
    }
}

impl super::Shared {
    /// The one resume, the typed words' and the halt note's button's (theseus-6s7ll).
    pub(super) async fn resume_self_words(
        &self,
        origin: Option<DiscordOrigin>,
        by: &str,
    ) -> String {
        let r = self
            .rpc
            .call::<_, SelfSwitchResult>(
                theseus_protocol::method::SELF_RESUME,
                SelfResumeParams {
                    author: Some(by.to_string()),
                    discord: origin,
                    from_job: None,
                },
            )
            .await;
        match r {
            Ok(r) if r.changed => "▶️ Self-improvement resumed.".into(),
            Ok(_) => "▶️ Self-improvement was not halted.".into(),
            Err(e) => format!("🛑 {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{resume_words, stop_command, stop_control, stop_params, stop_words, words};
    use crate::runtime::Control;
    use theseus_protocol::DiscordOrigin;
    use twilight_model::application::interaction::application_command::{
        CommandDataOption, CommandOptionValue,
    };

    fn all(v: bool) -> Vec<CommandDataOption> {
        vec![CommandDataOption {
            name: "all".into(),
            value: CommandOptionValue::Boolean(v),
        }]
    }

    /// `/stop` has one optional boolean, `all`; only `all:true` reaches the tasks, and says where it was said
    /// (theseus-cdcwr). The plain `/stop` sends what it always sent.
    #[test]
    fn stop_all_is_an_added_option_that_defaults_to_no() {
        let cmd = stop_command();
        assert_eq!(cmd.name, "stop");
        assert_eq!(cmd.options.len(), 1);
        assert_eq!(cmd.options[0].name, "all");
        assert_ne!(cmd.options[0].required, Some(true));
        let here = Some(DiscordOrigin {
            user_id: "1".into(),
            channel_id: "2".into(),
            guild_id: None,
        });
        assert_eq!(stop_control(&[], here.clone()), Control::Stop);
        assert_eq!(stop_control(&all(false), here.clone()), Control::Stop);
        assert_eq!(
            stop_control(&all(true), here.clone()),
            Control::StopAll(here.clone())
        );
        let plain = stop_params("exe_1".into(), "discord:u", &Control::Stop);
        assert!(!plain.tasks && plain.discord.is_none());
        let bare = serde_json::to_value(&plain).unwrap();
        assert_eq!(
            bare,
            serde_json::json!({"execution_id": "exe_1", "author": "discord:u"})
        );
        let more = stop_params("exe_1".into(), "discord:u", &Control::StopAll(here.clone()));
        assert!(more.tasks);
        assert_eq!(more.discord, here);
    }

    fn bare_result() -> theseus_protocol::ExecutionStopResult {
        theseus_protocol::ExecutionStopResult {
            execution: serde_json::from_value(serde_json::json!({
                "execution_id": "exe_1", "session_id": "ses_1", "kind": "conversation",
                "state": "waiting", "turns": 1, "interrupted": 0, "outstanding": 0,
                "queued_results": 0,
                "budget": {"limit_usd": 1.0, "spent_usd": 0.0, "reserved_usd": 0.0,
                           "held_unknown_usd": 0.0, "available_usd": 1.0},
                "created_at_ms": 0, "updated_at_ms": 0,
            }))
            .unwrap(),
            stopped: true,
            stopped_actions: vec![],
            verdicts: vec![],
            declined: vec![],
            turn_running: false,
            tasks_running: 0,
            wakes_pending: 0,
            agents_running: vec![],
            cancelled: vec![],
            left_ended: vec![],
            left_kept: vec![],
        }
    }

    /// The answer says how many tasks went with the stop; a plain stop's answer is unchanged.
    #[test]
    fn the_stops_answer_counts_the_cancelled_tasks() {
        let mut r = bare_result();
        let plain = stop_words(&r);
        assert_eq!(plain, crate::runtime::stop_answer(&r));
        r.cancelled = vec!["exe_a".into(), "exe_b".into(), "exe_c".into()];
        assert_eq!(
            stop_words(&r),
            format!("{plain} 3 task(s) cancelled with it.")
        );
    }

    /// A stop that leaves an agent working says so, in the answer, and names the task's own cancel; a
    /// stop that leaves none is as it was (issue 28).
    #[test]
    fn the_stops_answer_says_an_agent_it_handed_work_to_still_works() {
        let mut r = bare_result();
        r.tasks_running = 1;
        let plain = stop_words(&r);
        r.agents_running = vec![theseus_protocol::StopAgent {
            profile: "haiku".into(),
            model: "claude-haiku-5-5".into(),
            task: "a1b2c3".into(),
        }];
        let said = stop_words(&r);
        assert_eq!(
            said,
            format!(
                "{plain} The agent haiku, handed work (claude-haiku-5-5), is still working: \
                 `/cancel a1b2c3` stops it."
            )
        );
    }

    fn stopped() -> theseus_protocol::ExecutionStopResult {
        let mut r = bare_result();
        r.stopped_actions = vec!["j1".into()];
        r
    }

    /// A stop that ended a job the turn had left running says so, with the count and each job's id
    /// (theseus-7kha); before this the `/stop` answer was byte-identical to the one without the row.
    #[test]
    fn the_stops_answer_lists_the_leftovers_it_ended() {
        let mut r = stopped();
        let plain = stop_words(&r);
        r.left_ended = vec!["j1".into(), "j2".into()];
        let said = stop_words(&r);
        assert_ne!(said, plain);
        assert_eq!(
            said,
            format!("{plain} 2 job(s) that had left something running were ended: `j1` `j2`.")
        );
        assert!(!said.contains("kept"));
    }

    /// A job the stop spared is named with the operator who approved it at the floor, one sentence each.
    #[test]
    fn the_stops_answer_names_who_approved_each_job_it_kept() {
        let mut r = stopped();
        let plain = stop_words(&r);
        r.left_kept = vec![
            theseus_protocol::JobKept {
                job: "j3".into(),
                approved_by: "discord:operator".into(),
            },
            theseus_protocol::JobKept {
                job: "job_9f".into(),
                approved_by: "cli:ops".into(),
            },
        ];
        assert_eq!(
            stop_words(&r),
            format!(
                "{plain} Job `j3` was kept running: `discord:operator` approved it. \
                 Job `job_9f` was kept running: `cli:ops` approved it."
            )
        );
        assert!(!stop_words(&r).contains("were ended"));
    }

    /// Cancelled tasks, ended leftovers and kept leftovers keep that order, each clause once.
    #[test]
    fn the_stops_answer_orders_tasks_then_ended_then_kept() {
        let mut r = stopped();
        let plain = stop_words(&r);
        r.cancelled = vec!["exe_a".into()];
        r.left_ended = vec!["j1".into()];
        r.left_kept = vec![theseus_protocol::JobKept {
            job: "j2".into(),
            approved_by: "discord:operator".into(),
        }];
        assert_eq!(
            stop_words(&r),
            format!(
                "{plain} 1 task(s) cancelled with it. 1 job(s) that had left something running \
                 were ended: `j1`. Job `j2` was kept running: `discord:operator` approved it."
            )
        );
    }

    #[test]
    fn halt_self_is_the_first_two_words_and_the_rest_is_why() {
        assert_eq!(words("halt self"), Some(None));
        assert_eq!(
            words("Halt SELF it broke the gate"),
            Some(Some("it broke the gate".into()))
        );
        assert_eq!(words("halt"), None);
        assert_eq!(words("please halt self"), None);
        assert_eq!(words("halt selfish"), None);
    }

    #[test]
    fn resume_self_is_the_first_two_words() {
        assert!(resume_words("resume self"));
        assert!(resume_words("Resume SELF now"));
        assert!(!resume_words("resume"));
        assert!(!resume_words("please resume self"));
        assert!(!resume_words("resume selfish"));
        assert!(!resume_words("halt self"));
    }
}
