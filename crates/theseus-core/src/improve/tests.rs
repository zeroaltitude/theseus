//! A day of his work on himself over a whole core with its driver, on the landing's made-up yard.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;

use super::*;
use crate::approval::Answerer;
use crate::landing::tests::{git, yard_with, Yard, LIMITS};
use crate::ledger::LedgerRow;
use crate::provider::{ProviderRequest, Scripted};
use crate::tests_tasks::{first_user, Model};

/// What his model makes of it: the look names one cause, and its task writes `file` and lands it, or ends without a landing.
fn says(req: &ProviderRequest, at: &str, file: Option<(&str, &str)>) -> Scripted {
    let first = first_user(req);
    if first.contains("the figures of your own last day") {
        assert!(req.tools.is_empty(), "the look has no tool");
        assert!(first.contains("- 1 times action.failed"), "{first}");
        let all = json!([{"key": "slack-sails", "title": "Trim the sails", "what": "They hang."}]);
        return Scripted::text(&format!("Here it is:\n{all}"));
    }
    if !first.contains("Mend this in yourself") {
        return Scripted::text("Fine.");
    }
    let Some((path, text)) = file else {
        return Scripted::text("Nothing came of it.");
    };
    let calls = json!(req.messages).to_string();
    match calls.matches("\"tool_result\"").count() {
        0 => {
            let line = format!("cd {at} && printf '{text}' > {path} && git add -A && git -c user.name=b -c user.email=b@example.com commit -q -m 'trim the sails'");
            let run = json!({"argv": ["sh", "-c", line]});
            Scripted::tools("", &[("c1", "proc_run", run)])
        }
        1 => {
            let land = json!({"title": "Trim the sails", "review": "none: one word", "dir": at});
            Scripted::tools("", &[("c2", "work_land", land)])
        }
        _ => Scripted::text("The sails are trimmed."),
    }
}

/// A yard whose owner lets him improve himself, with one failed call in its records; `edit` before its core is built.
fn day(
    file: Option<(&'static str, &'static str)>,
    edit: impl FnOnce(&mut crate::Config),
) -> (Yard, Arc<Model>) {
    let at = Arc::new(Mutex::new(String::new()));
    let theirs = at.clone();
    let (model, _) = Model::of(move |req| says(req, &theirs.lock().unwrap(), file));
    let told = model.clone();
    let y = yard_with(
        |c| {
            c.landing.improve = true;
            // The DM these helpers bind is his.
            c.places.owner = None;
            edit(c);
        },
        move |p| {
            p.providers.values_mut().for_each(|m| *m = told.clone());
            let why = json!({"failure": "exit", "detail": {"error": "the sheet slipped"}});
            let row = LedgerRow::new(theseus_protocol::LedgerKind::ActionFailed, None, None, why);
            p.store.append_ledger(&row).unwrap();
        },
    );
    y.builds("sails", &[("notes.txt", "begun\n")]);
    *at.lock().unwrap() = y.at.display().to_string();
    (y, model)
}

/// Until the book is as `f` says, with no rest between two steps.
async fn until_book(y: &Yard, what: &str, f: impl Fn(&Book) -> bool) -> Book {
    for _ in 0..3_000 {
        let b = read(&y.core.store).unwrap();
        if f(&b) {
            return b;
        }
        y.core.improve.next_ms.store(0, SeqCst);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("no {what}: {:#?}", read(&y.core.store).unwrap());
}

fn stopped(b: &Book) -> bool {
    (b.causes.first()).is_some_and(|c| matches!(c.state, State::Stopped(_)))
}

/// KEY: his day. He looks at his records, finds a cause, mends it in a task that lands, and says so in one line of the morning note.
/// Nobody is asked anything.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn he_finds_a_cause_mends_it_lands_it_and_tells_it_in_one_line() {
    let (y, _) = day(Some(("sails.txt", "trimmed")), |_| {});
    let (core, main) = (&y.core, y.main());
    let mended = |b: &Book| b.causes.first().is_some_and(|c| c.state == State::Mended);
    let b = until_book(&y, "cause is mended", mended).await;
    assert_eq!((b.causes.len(), b.causes[0].tries, b.runs.len()), (1, 1, 2));
    assert_ne!(y.main(), main);
    assert_eq!(git(&y.upstream, &["show", "main:sails.txt"]), "trimmed");
    assert!(core.kernel.pending_confirms().unwrap().is_empty());
    let on = crate::tests_day_ceiling::posts(core, "notice");
    let on = on.iter().filter(|b| {
        b["text"]
            .as_str()
            .unwrap()
            .starts_with("From now on I look")
    });
    assert_eq!(on.count(), 1, "told once that it is on");
    let line = core.improved_line(core.kernel.now_ms()).unwrap();
    let want = "**My work on myself:** Found: Trim the sails. Mended: Trim the sails. It cost $";
    assert!(line.starts_with(want) && !line.contains('\n'), "{line}");
    let health = core.improves_health().unwrap();
    assert_eq!(health, "improves himself: yes, for at most $30 a day");
}

/// KEY: while the owner holds everything, nothing of it is begun; and it goes on when he lets it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_stands_still_while_he_holds_everything() {
    let (y, model) = day(None, |_| {});
    until_book(&y, "cause", |b| !b.causes.is_empty()).await;
    let him = Answerer::from("the CLI");
    y.core.steer_words("pause everything", &him).await.unwrap();
    let before = (
        read(&y.core.store).unwrap(),
        model.requests.lock().unwrap().len(),
    );
    for _ in 0..50 {
        y.core.improve.next_ms.store(0, SeqCst);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let after = (
        read(&y.core.store).unwrap(),
        model.requests.lock().unwrap().len(),
    );
    // What was begun in the moment of his word is no more than one task, and that stands still too.
    assert!(
        after.0.runs.len() <= 2 && after.1 <= before.1 + 1,
        "{after:?}"
    );
    y.core.steer_words("resume", &him).await.unwrap();
    until_book(&y, "end", stopped).await;
}

/// KEY: two tries that do not mend a cause end it, and the morning note says so; seen again, it is not begun again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_failed_tries_stop_a_cause() {
    let (y, _) = day(None, |_| {});
    let mut b = until_book(&y, "end", stopped).await;
    assert_eq!((b.causes[0].tries, b.runs.len()), (2, 3));
    let line = y.core.improved_line(y.core.kernel.now_ms()).unwrap();
    assert!(
        line.contains("Given up: Trim the sails (Nothing came of it.)."),
        "{line}"
    );
    let again = || Found {
        key: "slack-sails".into(),
        title: "Trim the sails".into(),
        what: "Still.".into(),
    };
    b.takes(vec![again()], b.causes[0].last_ms + 5 * DAY_MS);
    assert_eq!(
        (b.causes.len(), b.causes[0].seen, stopped(&b)),
        (1, 2, true)
    );
}

/// KEY: what is guarded does not land on his standing wish: the cause ends, and main is as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guarded_change_of_his_own_waits_for_the_owner() {
    let (y, _) = day(Some(LIMITS), |_| {});
    let main = y.main();
    let b = until_book(&y, "end", stopped).await;
    let State::Stopped(why) = &b.causes[0].state else {
        unreachable!()
    };
    assert!(
        why.contains("it changes guarded files (scripts/long-files.txt)"),
        "{why}"
    );
    assert_eq!((b.causes[0].tries, y.main()), (1, main));
}

/// KEY: where the clone cannot be pushed to it is off, calls no model, and says what would turn it on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_clone_that_cannot_be_pushed_to_is_off() {
    let (y, model) = day(None, |c| {
        let clone = std::path::PathBuf::from(c.landing.repo.as_ref().unwrap());
        git(
            &clone,
            &["remote", "set-url", "--push", "origin", "/nowhere/else.git"],
        );
    });
    let no = || {
        y.core
            .improves_health()
            .is_some_and(|h| h.contains("cannot be pushed to"))
    };
    crate::test_support::until_within("word of it", 30, no).await;
    for _ in 0..20 {
        y.core.improve.next_ms.store(0, SeqCst);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let health = y.core.improves_health().unwrap();
    assert!(health.contains("your own fork"), "{health}");
    assert_eq!(read(&y.core.store).unwrap(), Book::default());
    assert!(model.requests.lock().unwrap().is_empty());
}
