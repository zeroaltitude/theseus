//! `fs.grep` answers within its time limit, with what it found by then: a call
//! the runtime abandons at its own deadline returns nothing at all.

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use crate::fs::Grep;
use crate::{Cores, Tool, ToolCtx};

/// Cores that are slow to answer and lend nothing: a search that outlasts its
/// limit once it is past the files it searches on its own thread.
#[derive(Debug)]
struct Slow;

impl Cores for Slow {
    fn try_spawn(&self, _job: Box<dyn FnOnce() + Send>) -> bool {
        std::thread::sleep(Duration::from_millis(1500));
        false
    }
}

#[test]
fn a_search_out_of_time_returns_what_it_found_and_says_it_stopped() {
    let d = tempfile::tempdir().unwrap();
    for i in 0..600 {
        std::fs::write(d.path().join(format!("f{i:03}.txt")), "needle\n").unwrap();
    }
    let mut c = ToolCtx::for_tests(d.path());
    c.cores = Some(Arc::new(Slow));
    let input = json!({"pattern": "needle", "output_mode": "count", "max_results": 2000, "timeout_secs": 1});
    let out = Grep.run(&input, &c).map_err(|e| e.message).unwrap();
    let found = out.meta["files_with_matches"].as_u64().unwrap();
    assert!((1..600).contains(&found), "{found}");
    assert_eq!(out.meta["timed_out"], json!(true));
    assert!(
        out.text.contains("stopped at the search's time limit"),
        "{}",
        out.text
    );
}
