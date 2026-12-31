//! `health` reads the bound places while the binding is still binding them.
//! A read that took their lock twice on one thread stopped for good when a
//! write queued between the two, and every later reader stopped behind it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use crate::places::{BoundPlace, PlaceRule};

fn place(target: &str) -> BoundPlace {
    BoundPlace {
        target: target.into(),
        name: target.into(),
        ..BoundPlace::default()
    }
}

/// Both kinds of place whose class reads the bound places again (a DM, for who
/// the owner is, and a guild channel), with a writer queuing all the while.
/// With the lock taken twice this stops within a few reads; the long wait only
/// turns that stop into a failure, and is no part of a passing run.
#[test]
fn health_answers_while_places_are_being_bound() {
    let rule = Arc::new(PlaceRule::default());
    rule.bind(vec![place("discord:dm:1"), place("discord:channel:2")]);
    let done = Arc::new(AtomicBool::new(false));
    let (running, started) = mpsc::channel();
    let writer = {
        let (rule, done) = (rule.clone(), done.clone());
        std::thread::spawn(move || {
            running.send(()).unwrap();
            while !done.load(Ordering::Relaxed) {
                rule.bind_more(place("discord:channel:3"));
            }
        })
    };
    started.recv().unwrap();
    let (say, answered) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut cfg = crate::Config::example();
        // No named owner: a DM's class then reads the bound places for one.
        cfg.places.owner = None;
        for _ in 0..20_000 {
            // The CLI, the web UI, and at least the two bound first.
            assert!(rule.health(&cfg).places.len() >= 4);
        }
        say.send(()).unwrap();
    });
    let in_time = answered.recv_timeout(Duration::from_secs(60));
    assert!(
        in_time.is_ok(),
        "health stopped while places were being bound"
    );
    done.store(true, Ordering::Relaxed);
    reader.join().unwrap();
    writer.join().unwrap();
}
