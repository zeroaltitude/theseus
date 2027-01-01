//! What he asked for, landed (build 325): `work.land`. His request is the authority for the work it leads to, so nothing here asks
//! him anything: the turn that calls it is shown to be that work's (`wall::his`), and the commit goes from there to the running
//! program. It takes the join's own steps ([`super::land`]): main merged, the whole suite once on the merge, the privacy check,
//! the door, the push, the install with its health check.
//!
//! - Who thought of the work makes no difference: what he did not ask for needs his yes before it is begun, and is his request from
//!   then on. A pass of its own carries it ([`Core::land_pass`]), which no review of the loop's holds up,
//!   and neither the loop's mode, its halt nor its budget stops it.
//! - It is over when the new program serves, and he is told then, in one line. What stops it goes to the task that called
//!   it, as a wake: set with the call, so that the task is still there when the word comes.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use theseus_kernel::{wake_id, ExecState, NewWake};
use theseus_protocol::handed::SelfHandInParams;
use theseus_tools::{
    AsyncMediaRun, Backend, Plan, Retry, Tool, ToolClass, ToolCtx, ToolFailure, ToolOutput,
};

use super::{Book, Handed, Offered, Step};
use crate::exchange::cause::{self, Cause};
use crate::rpc::Core;
use crate::rsi::join::contribute::ours::Installs;
use crate::rsi::join::words::Contained;
use crate::rsi::join::{blocking, git, keel, seen_in, short, Pass, Run, Seams};
use crate::rsi::pipeline::installing::InstallState;
use crate::rsi::tree::Place;
use crate::toolrun::TurnCtx;

pub const LAND: &str = "work.land";
/// Who hands it in, in the book.
const HIS: &str = "the owner's request";

/// Who called for it, and who hears how it went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asker {
    pub session: String,
    pub execution: String,
    /// The call, whose wake brings the word.
    pub call: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    title: String,
    #[serde(default)]
    dir: Option<String>,
}

/// Registered where this Theseus has its project's clone and merges into its main.
pub fn register(cfg: &crate::Config, r: &mut theseus_tools::Registry) {
    if cfg.self_improve.repo.is_some() && cfg.contribute.joins_the_root() {
        r.register(Arc::new(Land));
    }
}

pub struct Land;

impl Tool for Land {
    fn name(&self) -> &str {
        LAND
    }

    fn description(&self) -> &str {
        "Land finished work on Theseus himself: the commit checked out in `dir` is merged with main, the whole suite runs once, main is \
         pushed, the new build is installed, its health is checked, and it goes back by itself when it is not healthy. The owner's \
         request covers all of it: nobody is asked, and he is told in one line once it serves. Land each piece as soon as it is \
         right, never kept for others, but not while he said to wait. Commit first; test only what you changed. What stops it comes \
         back to you to mend; wake_cancel on its wake calls it off until the push. Never push main, install or restart by hand."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "title": {"type": "string", "description": "The change in one plain line, 120 characters at most. It is public."},
                "dir": {"type": "string", "description": "The worktree whose checked-out commit lands. Default: the working directory."}
            },
            "required": ["title"],
            "additionalProperties": false
        })
    }

    fn class(&self) -> ToolClass {
        ToolClass::Run
    }

    fn backend(&self) -> Backend {
        Backend::Async
    }

    fn retry(&self) -> Retry {
        Retry::NonRepeatable
    }

    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let a: Args = theseus_tools::parse(input)?;
        Ok(Plan {
            summary: format!("land: {}", a.title.trim()),
            ..Default::default()
        })
    }
}

/// The call: looked at now, and carried on behind it.
pub(crate) fn run(
    core: Option<Arc<Core>>,
    tc: &TurnCtx<'_>,
    id: &str,
    input: &Value,
    ctx: &ToolCtx,
) -> AsyncMediaRun {
    let refused = |why: String| ToolFailure::refusal(format!("Not landed: {why}"));
    let (core, by, a) = match begun(core, tc, id, input) {
        Ok(b) => b,
        Err(why) => return Box::pin(std::future::ready(Err(refused(why)))),
    };
    let dir = (a.dir).map_or_else(|| ctx.cwd.clone(), |d| ctx.resolve(&d));
    Box::pin(async move {
        let landing = core.land(by.clone(), &a.title, dir).await;
        let text = landing.map_err(|e| {
            let _ = (core.kernel).cancel_wake(&by.execution, &wake_id(&by.call), LAND);
            refused(format!("{e:#}"))
        })?;
        core.land_goes_on(Seams::default());
        let meta = json!({});
        Ok((ToolOutput { text, meta }, None, None))
    })
}

/// Who calls, once it is shown to be his work, with the wake that will bring the word of how it went.
fn begun(
    core: Option<Arc<Core>>,
    tc: &TurnCtx<'_>,
    id: &str,
    input: &Value,
) -> Result<(Arc<Core>, Asker, Args), String> {
    let core = core.ok_or("the daemon is not ready")?;
    let a: Args = theseus_tools::parse(input)?;
    if !crate::config_change::wall::his(tc) {
        return Err("this turn is not shown to be work that the owner asked for. Say what is ready, and he has it landed".into());
    }
    let title = a.title.trim();
    let wake = NewWake {
        due_at_ms: tc.kernel.now_ms() + 12 * 3_600_000,
        note: format!("nothing was heard yet of landing \"{title}\": `theseus self handed` says how it stands"),
        ..NewWake::default()
    };
    cause::set_wake(tc, id, wake, Cause::Call(id.into()))
        .map_err(|e| format!("the word of how it goes could not be provided for: {e:#}"))?;
    let by = Asker {
        session: tc.session_id.into(),
        execution: tc.execution_id.into(),
        call: id.into(),
    };
    Ok((core, by, a))
}

impl Offered {
    /// What the merge says, as main will have it.
    pub(super) fn message(&self) -> String {
        super::land::message(&self.name, &self.title, self.by_his_request.is_some())
    }
}

impl Core {
    /// Look at the commit checked out in `dir`, and take it in.
    pub(super) async fn land(
        self: &Arc<Self>,
        by: Asker,
        title: &str,
        dir: PathBuf,
    ) -> Result<String> {
        // His worktree may be of another clone than the loop's.
        let mut place = self.land_place();
        place.repo.clone_from(&dir);
        let d = dir.clone();
        let commit = blocking(move || {
            let changed = ["status", "--porcelain", "--untracked-files=no"];
            anyhow::ensure!(
                place.git_ok(&d, &changed)?.is_empty(),
                "{} holds changes that are not committed",
                d.display()
            );
            place.git_ok(&d, &["rev-parse", "HEAD"])
        })
        .await?;
        let p = SelfHandInParams {
            name: format!("asked-{}", short(&commit)),
            commit,
            title: super::intake::title(title)?,
            ..SelfHandInParams::default()
        };
        let (o, ..) = (self.handed_in(p, None, HIS.into(), Some((by, dir)))).await?;
        Ok(format!(
            "Landing \"{}\" ({}): merge, whole suite, push, install, health. He is told in one line when it serves, and its end \
             comes to you by itself: end your turn, or go on with other work.",
            o.title,
            short(&o.commit)
        ))
    }

    fn land_place(&self) -> Place {
        let repo = self.cfg.self_improve.repo.clone().unwrap_or_default();
        self.tools.self_pr.place(&repo)
    }

    /// Carry on with what he asked to have landed, until nothing of it is left: begun by a call, and by a start.
    pub(crate) fn land_goes_on(self: &Arc<Self>, seams: Seams) {
        /// One at a time.
        static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        const EVERY: Duration = Duration::from_secs(20);
        let core = Arc::downgrade(self);
        tokio::spawn(async move {
            let _one = ONE.lock().await;
            let mut quiet = 0;
            while let Some(c) = core.upgrade() {
                let left = c.land_pass(&seams, &mut quiet).await;
                if let Err(e) = &left {
                    tracing::warn!(error = %format!("{e:#}"), "what he asked for did not go on landing; tried again");
                }
                if left.is_ok_and(|n| n == 0) {
                    return;
                }
                drop(c);
                tokio::time::sleep(EVERY).await;
            }
        });
    }

    /// Each landing of his, as far as it goes now: how many are still under way. `quiet`: the passes in a row that found no
    /// install at work.
    pub(crate) async fn land_pass(
        self: &Arc<Self>,
        seams: &Seams,
        quiet: &mut u32,
    ) -> Result<usize> {
        let his = |h: &Handed| h.offered.by_his_request.is_some() && h.under_way();
        let open = |c: &Self| -> Result<Vec<Handed>> {
            let mut all = Book::read(&c.store)?.handed;
            all.retain(his);
            Ok(all)
        };
        if open(self)?.is_empty() {
            return Ok(0);
        }
        let store = self.store.clone();
        let Some(seen) = blocking(move || seen_in(&store)).await? else {
            return Ok(1);
        };
        let place = self.land_place();
        let mut pass = Pass::default();
        let idle = self.self_install_state() == InstallState::Quiet;
        *quiet = u32::from(idle) * (*quiet + 1);
        for h in open(self)? {
            let b = super::land::built(&h);
            let mut run = Run::of(self, seams, &place, &b, &seen, &mut pass);
            run.his = true;
            match &h.step {
                Step::Agreed if self.land_called_off(&h.offered)? => {
                    self.handed_refused(&h, "it was called off")?;
                }
                Step::Merged(m) if h.installs => run.handed_installs(&h, m).await?,
                Step::Merged(m) => self.land_ends(&h, m, *quiet)?,
                _ => {
                    let on = h.merge.as_ref().map(|t| t.commit.as_str());
                    let told = seen.merges.iter().any(|m| on == Some(&m.merge));
                    run.handed(&h, told).await?;
                }
            }
        }
        Ok(open(self)?.len())
    }

    /// Main holds `h` as `merge`: once the running program does too, he is told; and where no install is at work any more and
    /// it does not, that is said instead.
    fn land_ends(&self, h: &Handed, merge: &str, quiet: u32) -> Result<()> {
        /// Passes without an install at work, after which none is to come.
        const NONE_COMES: u32 = 15;
        let o = &h.offered;
        let serves = self.running_contains(merge, self.runs_commit().as_deref());
        let (mark, then) = match (serves, o.installs) {
            (Contained::Yes(_), _) => ("✅ Live", ""),
            (_, Installs::No) => ("On main, not live", " Installing is off in the settings."),
            (_, _) if quiet < NONE_COMES || self.helper_asks(merge)? => return Ok(()),
            _ => (
                "⚠️ On main, not live",
                " It is not in the program that serves, which is the old one.",
            ),
        };
        let guarded = match h.protected.trim() {
            "" => String::new(),
            g => format!(" Guarded: {}.", g.replace('\n', "; ")),
        };
        let line = format!("{mark}: {} ({}).{then}{guarded}", o.title, short(merge));
        let session = o.by_his_request.as_ref().map(|a| a.session.as_str());
        self.outbox
            .to_operator(session, json!({"kind": "self_join", "text": line}))?;
        self.handed_kept(o, vec![], |h| h.live = true)?;
        self.land_heard(o, &format!("{line} He has been told."));
        Ok(())
    }

    /// Whether the landing of `o` was called off: whoever called for it was cancelled or stopped, or goes on without the wake that
    /// the call set. Asked before each try, and right before the push.
    pub(super) fn land_called_off(&self, o: &Offered) -> Result<bool> {
        let Some(by) = &o.by_his_request else {
            return Ok(false);
        };
        let e = self.kernel.execution(&by.execution)?;
        Ok(e.is_none_or(|e| {
            let waits = e.wakes.iter().any(|w| w.id == wake_id(&by.call));
            e.state == ExecState::Cancelled
                || !e.state.is_terminal() && (!waits || e.stopped.is_some())
        }))
    }

    /// Bring `words` to whoever called for `o`. False when nobody is there to hear them any more.
    pub(super) fn land_heard(&self, o: &Offered, words: &str) -> bool {
        o.by_his_request.as_ref().is_some_and(|by| {
            let wake = wake_id(&by.call);
            let heard = (self.kernel).word_wake(&by.execution, &wake, words, LAND);
            heard.unwrap_or(false)
        })
    }
}

impl Handed {
    /// Something of it is still to do.
    fn under_way(&self) -> bool {
        match self.step {
            Step::Merged(_) => self.installs || !self.live,
            _ => !self.step.over(),
        }
    }
}

/// Main of now merged into `commit` where the two fit together, though both changed a guarded file or a test: as a commit that holds
/// them both, for the gate to test and for a card to name. None where nothing of that kind stands between them, or where they conflict.
pub(super) fn with_main(p: &Place, main: &str, o: &Offered) -> Result<Option<String>> {
    if keel::fits(p, main, &o.commit)?.is_ok() {
        return Ok(None);
    }
    let both = ["merge-tree", "--write-tree", &o.commit, main];
    let (Ok(tree), Some(key)) = (p.git_ok(&p.repo, &both), git::signing_key(p)) else {
        return Ok(None);
    };
    let (ident, c) = (p.ident_args(), &o.commit);
    let line = format!("commit-tree {} -p {c} -p {main} -S{key} -m", tree.trim());
    let message = format!("Merge main into {}", o.name);
    let words = line.split(' ').chain([message.as_str()]);
    let args: Vec<&str> = ident.iter().map(String::as_str).chain(words).collect();
    let made = p.git_ok(&p.repo, &args)?;
    let kept = super::intake::kept_ref(&made);
    p.git_ok(&p.repo, &["update-ref", &kept, &made])?;
    Ok(Some(made))
}
