//! A one-run grant (issue 64): `vault.use`'s run form gives one variable to one run of one
//! program, in the turn that asked for it, and nothing stays.
//!
//! - The value is held on the board under its handle (`vault-use:<call>`) from the moment it is
//!   read, so the scrubber and every exit mask it while the daemon runs.
//! - The grant names the program's file, canonical, as the run form resolved it. A run takes it
//!   only when `argv[0]` resolves to that same file: never a shell, an interpreter or a wrapper
//!   that runs it. A run that does not take it leaves it for the next.
//! - It ends at the first run that takes it, and with its turn. A turn here is what one message
//!   began: the owner's, and the continuations his answers to cards begin, which have no message
//!   of their own. So a run his approval let go still takes it, and once a later message (his, a
//!   wake's, a task's report) is in the session, the next call of the session ends it
//!   ([`Broker::once_turn`]); a run of another turn gets nothing.
//! - A run in the background is not given it: its row says why. A run that takes one is given it
//!   only at its spawn, after the caller's last look (`vault_use::once::hand_over`).
//! - A run that takes one is launched as the very path matched here (`ForJob::launch`), so the
//!   kernel does not search the PATH again and pass over a file this process may not execute.
//! - A run form that still reads the vault has its place here from before it began to read
//!   ([`Broker::once_ask`]). What ends a grant ends that place too, under one lock, and a grant is
//!   given only in a place that stands: a read that outlasts its turn gives a later one nothing.
//! - What a run given a value printed is cleaned of it before any of it is kept or read
//!   ([`Broker::lent_to`], `toolrun::loaned`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{json, Value};

use super::{resolve, resolved, Broker, ForJob, Grant};
use crate::policy::Posture;
use crate::scrub::lent::Lent;
use crate::secrets::{Secret, SecretState};

/// The board's name of a run form's value: its call's id after this.
pub const HANDLE: &str = "vault-use:";

/// One run's grant, until a run takes it or its turn ends.
#[derive(Debug, Clone)]
pub struct OnceGrant {
    /// The session, and the id of the message that began the turn it was given in.
    pub session: String,
    pub turn: String,
    /// The program's file, canonical.
    pub file: PathBuf,
    /// The program's name as its rows and lines say it: never with the value in it.
    pub shown: String,
    pub variable: String,
    /// The value's name on the board.
    pub handle: String,
    /// The vault, the item and the field, as its rows say them.
    pub vault: [String; 3],
    /// The reference it was read by, which finds the value again after a restart.
    pub reference: String,
    /// Why it was read, as its rows say it.
    pub reason: String,
}

/// A run form that reads the vault now, for one turn and one program's file.
#[derive(Debug)]
struct Asking {
    id: u64,
    session: String,
    turn: String,
    file: PathBuf,
}

/// The place of a run form that reads the vault ([`Broker::once_ask`]), let go of when dropped.
pub struct OnceAsk<'a> {
    broker: &'a Broker,
    id: u64,
}

impl OnceAsk<'_> {
    /// Whether nothing has ended it: the turn that asked still stands.
    pub fn stands(&self) -> bool {
        self.broker.once.live.lock().unwrap().asks(self.id)
    }

    /// Hold `value` on the board under the grant's handle, and give the grant to the next run of its
    /// program in its turn: when the place still stands, looked at and given under the lock that
    /// every end of it takes. False when it does not, and then nothing is held and nothing given.
    #[must_use]
    pub fn grant(self, g: OnceGrant, value: Secret) -> bool {
        let once = &self.broker.once;
        let mut live = once.live.lock().unwrap();
        if !live.asks(self.id) {
            return false;
        }
        self.broker.board.hold(&g.handle, value);
        let named = Named {
            vault: g.vault.clone(),
            reference: g.reference.clone(),
            reason: g.reason.clone(),
        };
        once.names.lock().unwrap().insert(g.handle.clone(), named);
        live.grants.retain(|o| {
            o.session != g.session
                || (o.turn == g.turn && !(o.file == g.file && o.variable == g.variable))
        });
        live.grants.push(g);
        true
    }
}

impl Drop for OnceAsk<'_> {
    fn drop(&mut self) {
        let mut live = self.broker.once.live.lock().unwrap();
        live.asking.retain(|a| a.id != self.id);
    }
}

/// What is live: the grants no run has taken, and the run forms that still read.
#[derive(Debug, Default)]
struct Live {
    grants: Vec<OnceGrant>,
    asking: Vec<Asking>,
    /// The number of the last run form.
    last: u64,
}

impl Live {
    fn asks(&self, id: u64) -> bool {
        self.asking.iter().any(|a| a.id == id)
    }

    /// End, of `session`, every grant and every run form that `keep` (its turn, its file) says no to.
    fn keep(&mut self, session: &str, keep: impl Fn(&str, &Path) -> bool) {
        self.grants
            .retain(|o| o.session != session || keep(&o.turn, &o.file));
        self.asking
            .retain(|a| a.session != session || keep(&a.turn, &a.file));
    }
}

/// What is known of a handle: the vault, the item and the field, the reference, and why it was read.
#[derive(Debug)]
struct Named {
    vault: [String; 3],
    reference: String,
    reason: String,
}

/// A value a job was given: its variable, the reference it was read by, and the value, when the
/// board still holds it.
pub struct GivenValue {
    pub variable: String,
    pub reference: String,
    pub value: Option<Secret>,
}

impl OnceGrant {
    fn program(&self) -> String {
        self.file
            .file_name()
            .and_then(|f| f.to_str())
            .unwrap_or_default()
            .to_string()
    }

    fn grant(&self) -> Grant {
        Grant {
            to: self.shown.clone(),
            variable: Some(self.variable.clone()),
            secret: self.handle.clone(),
        }
    }
}

/// A job's facts a one-run grant is matched against, as `for_job_of` takes them: its argv, where it runs and on what PATH, the posture it ran at, whether it
/// runs in the background, and its correlation id.
#[derive(Clone, Copy)]
pub struct OnceRun<'a> {
    pub argv: &'a [String],
    pub cwd: &'a Path,
    pub job_path: Option<&'a str>,
    pub ran_at: Posture,
    pub background: bool,
    pub correlation_id: &'a str,
}

/// The one-run grants a run takes, and the path that launches the file they name.
struct Taken {
    grants: Vec<OnceGrant>,
    launch: PathBuf,
}

/// The one-run grants of `live` that a run of `argv` takes, or why one is not taken (None when
/// the run names none of them).
fn matched(
    live: &[&OnceGrant],
    argv: &[String],
    cwd: &Path,
    job_path: Option<&str>,
) -> Result<Taken, Option<String>> {
    let first = argv.first().ok_or(None)?;
    if let Some((launch, file)) = resolved(first, job_path, cwd, false) {
        let grants: Vec<OnceGrant> = live
            .iter()
            .filter(|o| o.file == file)
            .map(|o| (*o).clone())
            .collect();
        if !grants.is_empty() {
            return Ok(Taken { grants, launch });
        }
    }
    // Its program named in another's arguments: a shell's script, an interpreter's, or a wrapper
    // running it.
    let words: Vec<&str> = argv[1..]
        .iter()
        .flat_map(|a| a.split(|c: char| c.is_whitespace() || c == '='))
        .collect();
    Err(live
        .iter()
        .find(|o| {
            words.iter().any(|w| {
                Path::new(w).file_name().and_then(|f| f.to_str()) == Some(o.program().as_str())
            })
        })
        .map(|o| {
            format!(
                "{} got no {}: it is run by `{first}`, not by its own argv, and a program \
                 that runs others would hand the variable to each of them",
                o.shown, o.variable
            )
        }))
}

/// The broker's one-run grants: the live ones, what each job was given, and each handle's names.
#[derive(Debug, Default)]
pub(super) struct Table {
    live: Mutex<Live>,
    /// Each job given a value, by its correlation id: the variable and its handle.
    given: Mutex<BTreeMap<String, Vec<(String, String)>>>,
    names: Mutex<BTreeMap<String, Named>>,
}

impl Broker {
    /// A run form of `turn` of `session` begins to read the vault for the program `file`: its place,
    /// which whatever ends that turn's grants ends too.
    pub fn once_ask(&self, session: &str, turn: &str, file: &Path) -> OnceAsk<'_> {
        let mut live = self.once.live.lock().unwrap();
        live.last += 1;
        let id = live.last;
        live.asking.push(Asking {
            id,
            session: session.into(),
            turn: turn.into(),
            file: file.into(),
        });
        OnceAsk { broker: self, id }
    }

    /// A grant with no read before it.
    #[cfg(test)]
    pub fn grant_once(&self, g: OnceGrant, value: Secret) {
        assert!(self.once_ask(&g.session, &g.turn, &g.file).grant(g, value));
    }

    /// Hold `value` on the board under `handle`, as a run form's is: from now every exit masks it
    /// (`http.request`, issue 65).
    pub fn hold(&self, handle: &str, value: Secret) {
        self.board.hold(handle, value);
    }

    /// The file a run form's `program` names: a bare name on the daemon's PATH, as a configured
    /// grant's is; a path with a `/` relative to `cwd`. Canonical, and an executable file.
    pub fn resolve_once(&self, program: &str, cwd: &Path) -> Option<PathBuf> {
        resolve(program, self.path.as_deref(), cwd, true)
    }

    /// Whether `session` has a live one-run grant, or a run form that still reads.
    pub fn has_once(&self, session: &str) -> bool {
        let live = self.once.live.lock().unwrap();
        live.grants.iter().any(|o| o.session == session)
            || live.asking.iter().any(|a| a.session == session)
    }

    /// End every one-run grant of `session`.
    pub fn once_end(&self, session: &str) {
        self.once.live.lock().unwrap().keep(session, |_, _| false);
    }

    /// Keep only the one-run grants of `session` whose program's file is one of `files`: the runs
    /// that wait on the owner's answer as its turn ends.
    pub fn once_keep_only(&self, session: &str, files: &[PathBuf]) {
        let mut live = self.once.live.lock().unwrap();
        live.keep(session, |_, file| files.iter().any(|f| f == file));
    }

    /// The file a run of `program` in `cwd` with the job's PATH `job_path` runs, as the spawn's
    /// match finds it (canonical).
    pub fn once_file_of(
        &self,
        program: &str,
        cwd: &Path,
        job_path: Option<&str>,
    ) -> Option<PathBuf> {
        resolve(program, job_path, cwd, false)
    }

    /// A turn of `session`, begun by the message `turn`, calls: the grants another turn left end.
    pub fn once_turn(&self, session: &str, turn: &str) {
        self.once
            .live
            .lock()
            .unwrap()
            .keep(session, |t, _| t == turn);
    }

    /// The live grants of `turn` of `session` that a run of `argv` takes, taken: found and removed
    /// under one lock, so no two runs take one. Or why one is not taken.
    fn once_take(
        &self,
        (session, turn): (&str, &str),
        argv: &[String],
        cwd: &Path,
        job_path: Option<&str>,
    ) -> Result<Taken, Option<String>> {
        let mut live = self.once.live.lock().unwrap();
        let mine: Vec<&OnceGrant> = live
            .grants
            .iter()
            .filter(|o| o.session == session && o.turn == turn)
            .collect();
        let taken = matched(&mine, argv, cwd, job_path)?;
        live.grants.retain(|o| {
            !taken
                .grants
                .iter()
                .any(|t| t.handle == o.handle && t.variable == o.variable)
        });
        Ok(taken)
    }

    /// The session's live one-run grants that a run of `argv` would take, for the gate: they are
    /// its current turn's ([`Broker::once_turn`]).
    pub fn once_waiting(
        &self,
        session: &str,
        argv: Option<&[String]>,
        cwd: &Path,
        job_path: Option<&str>,
    ) -> Vec<OnceGrant> {
        let live = self.once.live.lock().unwrap();
        let mine: Vec<&OnceGrant> = (live.grants.iter())
            .filter(|o| o.session == session)
            .collect();
        if mine.is_empty() {
            return Vec::new();
        }
        argv.and_then(|a| matched(&mine, a, cwd, job_path).ok())
            .map(|t| t.grants)
            .unwrap_or_default()
    }

    /// What a run of `argv` in `session` would be given by a one-run grant, for the gate.
    pub fn once_at_gate(
        &self,
        session: &str,
        argv: Option<&[String]>,
        cwd: &Path,
        job_path: Option<&str>,
    ) -> Vec<Grant> {
        self.once_waiting(session, argv, cwd, job_path)
            .iter()
            .map(OnceGrant::grant)
            .collect()
    }

    /// Take the one-run grants of `turn` that the job `run` takes, into `out`: what its spawn
    /// will give it ([`ForJob::lay`]), or not. A run in the background, or at a looser posture
    /// than the grant's, is not given it, and the row says why.
    pub fn once_for_job(&self, turn: (&str, &str), run: &OnceRun<'_>, out: &mut ForJob) {
        let OnceRun {
            argv,
            cwd,
            job_path,
            ran_at,
            background,
            correlation_id,
        } = *run;
        let taken = match self.once_take(turn, argv, cwd, job_path) {
            Ok(t) => t,
            Err(note) => {
                if out.indirect.is_none() {
                    out.indirect = note;
                }
                return;
            }
        };
        for o in taken.grants {
            let grant = o.grant();
            let (posture, _) = self.posture_of(&o.handle);
            let withheld = if background {
                Some(
                    "it runs in the background, past the turn the key was given for; run it \
                     without `background` to give it the key"
                        .to_string(),
                )
            } else if posture > ran_at {
                Some(format!(
                    "its posture is {}, and this call ran at {}",
                    posture.as_str(),
                    ran_at.as_str()
                ))
            } else {
                match self.board.get(&o.handle) {
                    Some(v) => {
                        out.env.push((o.variable.clone(), v));
                        None
                    }
                    None => Some("its value is no longer held".to_string()),
                }
            };
            match withheld {
                Some(why) => out.withheld.push((grant, why)),
                None => {
                    self.once
                        .given
                        .lock()
                        .unwrap()
                        .entry(correlation_id.to_string())
                        .or_default()
                        .push((o.variable.clone(), o.handle.clone()));
                    // A path in `argv[0]` is one file already.
                    if argv.first().is_some_and(|a| !a.contains('/')) {
                        out.launch = Some(taken.launch.clone());
                    }
                    out.git_pinned |= matches!(o.program().as_str(), "git" | "gh");
                    out.granted.push(grant);
                }
            }
        }
    }

    /// The row's additive keys for a one-run grant: that it was one run's, and the vault, item
    /// and field it was read from. None for any other grant.
    pub fn once_row(&self, g: &Grant) -> Option<Value> {
        let names = self.once.names.lock().unwrap();
        let [vault, item, field] = &names.get(&g.secret)?.vault;
        Some(json!({"once": true, "vault": {"vault": vault, "item": item, "field": field}}))
    }

    /// Why the one-run value under `handle` was read, as its call said it.
    pub fn once_reason(&self, handle: &str) -> Option<String> {
        Some(self.once.names.lock().unwrap().get(handle)?.reason.clone())
    }

    /// Count what a spawn gave from one-run grants.
    pub fn once_counted(&self, given: &[Grant]) {
        for g in given {
            self.count(g);
        }
    }

    /// The values one-run grants gave the job `correlation_id` in this process, in the order given;
    /// none for a job that took none, or that an earlier process started.
    pub fn lent_to(&self, correlation_id: &str) -> Vec<GivenValue> {
        let given = self.once.given.lock().unwrap();
        let given = given.get(correlation_id).cloned().unwrap_or_default();
        let names = self.once.names.lock().unwrap();
        given
            .into_iter()
            .map(|(variable, handle)| GivenValue {
                variable,
                reference: names
                    .get(&handle)
                    .map_or(String::new(), |n| n.reference.clone()),
                value: self.board.get(&handle),
            })
            .collect()
    }

    /// Every value the vault gave one run or one request that the board holds, to keep it out of the
    /// words of a record; none when it holds none.
    pub fn lent(&self) -> Option<Lent> {
        let states = self.board.states();
        let values: Vec<(String, String)> = states
            .iter()
            .filter(|(name, _)| crate::config_change::vault_use::lent_name(name))
            .filter_map(|(name, s)| match s {
                SecretState::Ready(v) => Some((v.expose().to_string(), name.clone())),
                _ => None,
            })
            .collect();
        drop(states);
        (!values.is_empty()).then(|| Lent::new(values))
    }

    /// The value on the board under `name`, a remembered item's.
    pub(crate) fn held(&self, name: &str) -> Option<Secret> {
        self.board.get(name)
    }
}

impl ForJob {
    /// Give nothing of what was taken: each thing is withheld, for `why`.
    pub fn withhold_all(&mut self, why: &str) {
        self.env.clear();
        self.launch = None;
        self.git_pinned = false;
        let taken = std::mem::take(&mut self.granted);
        self.withheld
            .extend(taken.into_iter().map(|g| (g, why.to_string())));
    }

    /// Put what was taken into the job's arguments, at its spawn: its variables, over any of
    /// their names, and the very file the grant was matched to.
    pub fn lay(&self, args: &mut theseus_kernel::job::WrapperArgs) {
        for (k, v) in &self.env {
            args.env.retain(|(ek, _)| ek != k);
            args.env.push((k.clone(), v.expose().to_string()));
        }
        self.pin(&mut args.env);
        if let (Some(first), Some(path)) = (
            args.argv.first_mut(),
            self.launch.as_deref().and_then(Path::to_str),
        ) {
            *first = path.to_string();
        }
        args.redact.extend(
            self.granted
                .iter()
                .filter_map(|g| Some((g.variable.clone()?, g.secret.clone()))),
        );
    }

    /// Join what a one-run grant came to, for the job's rows and its note.
    pub fn join(&mut self, once: ForJob) {
        self.env.extend(once.env);
        self.granted.extend(once.granted);
        self.withheld.extend(once.withheld);
        self.indirect = self.indirect.take().or(once.indirect);
        self.git_pinned |= once.git_pinned;
    }
}
