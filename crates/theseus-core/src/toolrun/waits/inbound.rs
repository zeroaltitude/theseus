//! Another participant's input that has reached the daemon and is not in the
//! conversation's record yet (issue 93, line 1): a guest's or a bot's message
//! waiting in its connection's lane, offered to a running turn and not taken
//! (an untaken steer), or waiting for its own admission. Each is in memory
//! only, so the record the run-time recheck of an approved `proc.sudo` reads
//! (`TurnCtx::others_since`) did not hold it, and an approved sudo could start
//! although such a message arrived after the owner's press.
//!
//! The provenance is one count per session. A `turn.submit` that names its
//! session and is not the owner's own input enters it when its line reaches
//! the daemon, before it waits in its lane ([`Inbound::enter`]), and leaves it
//! when the request is answered, so through the steer and the admission
//! handoff, and past the frame that writes its node: whatever turn the
//! message opens or joins is another participant's from then on, and the wall
//! refuses there on its own. The owner's input is never counted.
//!
//! The launch of an approved `proc.sudo` holds the session's door
//! ([`Inbound::held`]) across its last check and the spawn:
//! an input entering then waits for the spawn, so it is after the launch, and
//! one that entered before is either counted or already in the record (its
//! count is left only after its node is written). Nothing awaits inside the
//! hold. An input is counted as the connection's reader reads its line, before
//! the request's own task exists, so no scheduling gap precedes the count.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

type Doors = Arc<Mutex<HashMap<String, Arc<Door>>>>;

/// The inputs of another participant in flight, by session.
#[derive(Default)]
pub struct Inbound {
    doors: Doors,
}

/// One session's count, and the lock its launch holds.
#[derive(Default)]
struct Door {
    others: Mutex<usize>,
}

/// An input counted until it is dropped.
pub struct Entered {
    doors: Doors,
    session: String,
    door: Option<Arc<Door>>,
}

impl Inbound {
    /// Count one input of another participant's for `session`, until the
    /// guard drops. Waits while a launch holds the session's door.
    pub fn enter(&self, session: &str) -> Entered {
        let door = self.door(session);
        *door.others.lock().unwrap() += 1;
        Entered {
            doors: self.doors.clone(),
            session: session.to_string(),
            door: Some(door),
        }
    }

    /// `session`'s door, made when it has none.
    fn door(&self, session: &str) -> Arc<Door> {
        self.doors
            .lock()
            .unwrap()
            .entry(session.to_string())
            .or_default()
            .clone()
    }

    /// Run `f` with `session`'s door held, given the inputs of another's in
    /// flight: an input arriving meanwhile enters once `f` has returned.
    /// `f` must not await or enter an input of its own.
    pub fn held<R>(&self, session: &str, f: impl FnOnce(usize) -> R) -> R {
        let door = self.door(session);
        let out = {
            let n: MutexGuard<'_, usize> = door.others.lock().unwrap();
            f(*n)
        };
        release(&self.doors, session, door);
        out
    }

    /// The inputs of another's in flight for `session` now: a look that holds
    /// nothing, for a check that is made again under the door.
    pub fn others(&self, session: &str) -> usize {
        // Read under the map's lock, with no handle of its own to release.
        let doors = self.doors.lock().unwrap();
        doors.get(session).map_or(0, |d| *d.others.lock().unwrap())
    }

    /// Sessions with a door: none is kept once its last input is answered.
    #[cfg(test)]
    pub fn doors(&self) -> usize {
        self.doors.lock().unwrap().len()
    }
}

/// Let go of a handle on `session`'s door, and forget the door once no one holds it. Every handle is made and
/// let go of under the map's lock, so the map's own is the last one exactly when none is left, and then no input
/// of another's is counted on it.
fn release(doors: &Doors, session: &str, door: Arc<Door>) {
    let mut doors = doors.lock().unwrap();
    drop(door);
    if doors
        .get(session)
        .is_some_and(|d| Arc::strong_count(d) == 1)
    {
        doors.remove(session);
    }
}

impl Drop for Entered {
    fn drop(&mut self) {
        if let Some(door) = self.door.take() {
            *door.others.lock().unwrap() -= 1;
            release(&self.doors, &self.session, door);
        }
    }
}

/// A test's seams: the next approved `proc.sudo` of a session pauses just before its launch's look
/// (`at_launch`), and the next `turn.submit` to a session pauses in its task before its lane
/// (`at_request`), so a test can hold another's input, or the launch, where it wants.
#[cfg(test)]
pub(crate) mod seam {
    use std::sync::Mutex;
    use tokio::sync::oneshot;

    type Pause = (
        &'static str,
        String,
        oneshot::Sender<()>,
        oneshot::Receiver<()>,
    );
    static PAUSES: Mutex<Vec<Pause>> = Mutex::new(Vec::new());

    fn pause_at(at: &'static str, session: &str) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (reached_tx, reached) = oneshot::channel();
        let (go, go_rx) = oneshot::channel();
        PAUSES
            .lock()
            .unwrap()
            .push((at, session.to_string(), reached_tx, go_rx));
        (reached, go)
    }

    async fn paused(at: &'static str, session: &str) {
        let pause = {
            let mut p = PAUSES.lock().unwrap();
            p.iter()
                .position(|(a, s, ..)| *a == at && s == session)
                .map(|i| p.remove(i))
        };
        if let Some((_, _, reached, go)) = pause {
            let _ = reached.send(());
            let _ = go.await;
        }
    }

    /// Pause `session`'s next launch: the receiver says it reached the launch, the sender lets it go on.
    pub(crate) fn pause(session: &str) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        pause_at("launch", session)
    }

    /// Pause the next `turn.submit` to `session` in its task, before its lane.
    pub(crate) fn pause_request(session: &str) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        pause_at("request", session)
    }

    /// Where the launch pauses, when a test asked.
    pub(crate) async fn at_launch(session: &str) {
        paused("launch", session).await;
    }

    /// Where a request's task pauses, when a test asked.
    pub(crate) async fn at_request(session: &str) {
        paused("request", session).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// A count per session, left as each input is answered, and no door kept
    /// once none is in flight.
    #[test]
    fn each_session_counts_its_own_and_forgets_an_empty_door() {
        let inbound = Inbound::default();
        let a = inbound.enter("ses_a");
        let b = inbound.enter("ses_a");
        let c = inbound.enter("ses_b");
        assert_eq!((inbound.others("ses_a"), inbound.others("ses_b")), (2, 1));
        assert_eq!(inbound.others("ses_c"), 0);
        drop(a);
        assert_eq!(inbound.others("ses_a"), 1);
        drop((b, c));
        assert_eq!(inbound.others("ses_a") + inbound.others("ses_b"), 0);
        assert_eq!(inbound.doors(), 0, "no door is kept");
    }

    /// Readers, launches and inputs on one session from many threads leave no door behind once all
    /// are done: every handle is let go of under the map's lock.
    #[test]
    fn no_door_outlives_its_last_holder() {
        let inbound = Arc::new(Inbound::default());
        let threads: Vec<_> = (0..8)
            .map(|i| {
                let inbound = inbound.clone();
                std::thread::spawn(move || {
                    for _ in 0..200 {
                        match i % 3 {
                            0 => drop(inbound.enter("ses_a")),
                            1 => {
                                let _ = inbound.others("ses_a");
                            }
                            _ => inbound.held("ses_a", |_| ()),
                        }
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        assert_eq!(inbound.others("ses_a"), 0);
        assert_eq!(inbound.doors(), 0, "no door is kept");
    }

    /// An input that arrives while a launch holds the door enters only after
    /// the hold drops: the launch's look and its spawn come before it.
    #[test]
    fn an_input_waits_for_a_held_door() {
        let inbound = Arc::new(Inbound::default());
        let (tx, rx) = std::sync::mpsc::channel();
        let entering = inbound.held("ses_a", |others| {
            assert_eq!(others, 0);
            let inbound = inbound.clone();
            let entering = std::thread::spawn(move || {
                let e = inbound.enter("ses_a");
                tx.send(()).unwrap();
                e
            });
            assert!(
                rx.recv_timeout(Duration::from_millis(200)).is_err(),
                "it entered while the door was held"
            );
            entering
        });
        rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let e = entering.join().unwrap();
        assert_eq!(inbound.held("ses_a", |n| n), 1, "counted once it entered");
        drop(e);
        assert_eq!(inbound.others("ses_a"), 0);
        assert_eq!(inbound.doors(), 0, "a launch keeps no door either");
    }
}
