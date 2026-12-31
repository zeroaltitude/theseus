//! A key lent to one run (`vault.use`'s run form) in a turn no one wrote in: lent with a note when the
//! owner's own turn led to it, whoever wrote last. In his conversation any other is asked, with nothing
//! read; in a task it is refused.

use super::*;
use crate::secrets::look::tests::{logged, stub};

/// A scene whose last turn asks for a key and runs its program, with a stand-in vault.
struct Lending {
    s: Scene,
    vault: tempfile::TempDir,
}

fn lending(script: Vec<Scripted>) -> Lending {
    use std::os::unix::fs::PermissionsExt;
    let form = json!({"vault": "Harbor", "item": "Lantern key", "field": "credential",
        "run": {"program": "./lantern.sh", "variable": "LANTERN_TOKEN"},
        "reason": "light the lamp"});
    let s = scene_ending(
        script,
        vec![
            Scripted::tools("", &[("v", "vault_use", form)]),
            Scripted::tools("", &[("p", "proc_run", json!({"argv": ["./lantern.sh"]}))]),
        ],
    );
    let program = s.r.dir.path().join("work/lantern.sh");
    std::fs::write(&program, "#!/bin/sh\ntrue\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let vault = tempfile::tempdir().unwrap();
    let reader = Arc::new(stub(vault.path(), "ok"));
    s.r.core.tools.look.set_vault(reader);
    Lending { s, vault }
}

impl Lending {
    /// How many times the vault gave a value.
    fn reads(&self) -> usize {
        let all = logged(self.vault.path());
        all.iter().filter(|l| l.starts_with("read")).count()
    }

    /// The runs a key was handed to.
    fn handed(&self) -> usize {
        let rows = self.s.r.rows("vault.lent");
        rows.iter().filter(|r| r["state"] == "handed").count()
    }

    /// The key was lent to the run, with no card.
    async fn lent(&self) {
        until_within("a job or a card", 30, || {
            !self.s.r.jobs().is_empty() || self.s.asked().is_some()
        })
        .await;
        assert_eq!(self.s.asked(), None);
        assert_eq!((self.handed(), self.s.r.jobs().len()), (1, 1));
    }

    /// The form waits for the owner, saying why; nothing was read.
    async fn asked(&self) {
        until_within("a job or a card", 30, || {
            !self.s.r.jobs().is_empty() || self.s.asked().is_some()
        })
        .await;
        let why = self.s.asked().expect("a card");
        let words = crate::config_change::vault_use::once::NOT_LED_TO;
        assert!(why.contains(words), "{why}");
        assert_eq!((self.reads(), self.handed()), (0, 0));
        assert!(self.s.r.jobs().is_empty());
    }

    /// The form was refused with no card, nothing was read, and the program ran with no key.
    async fn refused(&self) {
        until_within("a job or a card", 30, || {
            !self.s.r.jobs().is_empty() || self.s.asked().is_some()
        })
        .await;
        let cards = self.s.r.core.kernel.pending_confirms().unwrap();
        assert!(cards.is_empty(), "{cards:?}");
        assert_eq!((self.reads(), self.handed()), (0, 0));
        assert_eq!(self.s.r.jobs().len(), 1);
    }
}

/// A guest's message has the model set a wake, the owner writes about something else, the wake fires: the
/// key waits for his yes, and his yes lends it, once.
#[tokio::test(flavor = "multi_thread")]
async fn a_guests_wake_gets_no_key_from_the_owners_later_message() {
    let l = lending(vec![
        wake("2s"),
        Scripted::text("Set."),
        Scripted::text("Fine."),
    ]);
    l.s.says(false, "look at the lists in a moment").await;
    l.s.says(true, WEATHER).await;
    l.asked().await;
    let q = l.s.r.core.pending_confirms(&l.s.sid).unwrap().remove(0);
    l.s.r
        .core
        .confirm_action(&q.correlation_id, true, None, "test")
        .unwrap();
    until_within("the run", 30, || !l.s.r.jobs().is_empty()).await;
    assert_eq!((l.reads(), l.handed()), (1, 1));
}

/// The owner's own wake is lent it with no question.
#[tokio::test(flavor = "multi_thread")]
async fn the_owners_wake_is_lent_a_key() {
    let l = lending(vec![wake("1s"), Scripted::text("Set.")]);
    l.s.says(true, "look at the lists in a moment").await;
    l.lent().await;
}

/// The turn a task's report starts: the owner's task's is lent it, and the report of one that a guest's
/// wake opened, after an unrelated message of the owner's, is asked.
#[tokio::test(flavor = "multi_thread")]
async fn a_reports_turn_is_lent_a_key_only_when_the_owner_caused_the_task() {
    let l = lending(vec![
        task(),
        Scripted::text("Started."),
        Scripted::text("A day old."),
    ]);
    l.s.says(true, WEATHER).await;
    l.lent().await;

    let l = lending(vec![
        wake("2s"),
        Scripted::text("Set."),
        Scripted::text("Fine."),
        task(),
        Scripted::text("Started."),
        Scripted::text("A day old."),
    ]);
    l.s.says(false, "look at the lists in a moment").await;
    l.s.says(true, WEATHER).await;
    l.asked().await;
}

/// Inside the task itself: the owner's is lent it, and one that a guest's wake opened is refused, though
/// the owner wrote last where it was opened.
#[tokio::test(flavor = "multi_thread")]
async fn a_task_is_lent_a_key_only_when_the_owner_caused_it() {
    let l = lending(vec![task(), Scripted::text("Started.")]);
    l.s.says(true, WEATHER).await;
    l.lent().await;

    let l = lending(vec![
        wake("2s"),
        Scripted::text("Set."),
        Scripted::text("Fine."),
        task(),
        Scripted::text("Started."),
    ]);
    l.s.says(false, "look at the lists in a moment").await;
    l.s.says(true, WEATHER).await;
    l.refused().await;
}
