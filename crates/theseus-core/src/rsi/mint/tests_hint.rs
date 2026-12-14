//! The hint's invented cases (issue 123), written with the rule before it was
//! measured. No minted tool is live anywhere: every tool, repository and call
//! here is invented. Each case is a session's calls in order and the call whose
//! result should carry the line, or none.

use serde_json::{json, Value};

use super::hint::{first_time, line, matched, shapes_of, Live, Trail, LEAD};
use crate::catalog::TokenRates;

const ROOT: &str = "/work/harbour";

fn run(argv: &[&str]) -> (&'static str, Value) {
    ("proc.run", json!({ "argv": argv }))
}

fn shapes(calls: &[(&'static str, Value)]) -> Vec<String> {
    calls
        .iter()
        .flat_map(|(t, i)| shapes_of(t, i, Some(ROOT.into())))
        .map(|s| s.expect("a seed is never cut"))
        .collect()
}

/// Two invented minted tools: a land (fetch, merge, test, push) and a
/// regenerate (a script, then a diff).
fn tools() -> Vec<Live> {
    let land = shapes(&[
        run(&["git", "fetch", "origin"]),
        run(&["git", "merge", "--no-ff", "origin/tide-tables"]),
        run(&["cargo", "nextest", "run", "-p", "harbour-core"]),
        run(&["git", "push", "origin", "main"]),
    ]);
    let regen = shapes(&[
        run(&["python3", "scripts/charts.py"]),
        run(&["git", "diff", "--stat"]),
    ]);
    vec![
        Live {
            wire: "flow__land".into(),
            canonical: "flow:land".into(),
            seed: land,
        },
        Live {
            wire: "flow__regen".into(),
            canonical: "flow:regen".into(),
            seed: regen,
        },
    ]
}

/// Which call (by index) gets which tool's line, playing `calls` through one
/// session's trail as the runtime does: a call of a minted tool cuts the trail.
fn play(
    live: &[Live],
    calls: &[(&'static str, Value)],
    offered: impl Fn(&Live) -> bool,
) -> Vec<(usize, String)> {
    let mut trail = Trail::default();
    let mut had = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for (ix, (tool, input)) in calls.iter().enumerate() {
        if live.iter().any(|l| l.canonical == *tool) {
            trail.push([None]);
        } else {
            trail.push(shapes_of(tool, input, Some(ROOT.into())));
        }
        if let Some(l) = matched(live, &trail, &offered) {
            if had.insert(l.canonical.clone()) {
                out.push((ix, l.wire.clone()));
            }
        }
    }
    out
}

fn everywhere(_: &Live) -> bool {
    true
}

struct Case {
    name: &'static str,
    calls: Vec<(&'static str, Value)>,
    want: Vec<(usize, &'static str)>,
}

fn cases() -> Vec<Case> {
    let mut all = wanted();
    all.extend(unwanted());
    all
}

/// The cases where a line is wanted.
fn wanted() -> Vec<Case> {
    vec![
        // Wanted: the land begun by hand, another branch.
        Case {
            name: "land begun by hand",
            calls: vec![
                run(&["git", "fetch", "origin"]),
                run(&["git", "merge", "--no-ff", "origin/buoy-lights"]),
                run(&["cargo", "nextest", "run", "-p", "harbour-core"]),
            ],
            want: vec![(1, "flow__land")],
        },
        // Wanted: after unrelated reads.
        Case {
            name: "land after reads",
            calls: vec![
                ("fs.read", json!({"path": "README.md"})),
                run(&["git", "status"]),
                run(&["git", "fetch", "origin"]),
                run(&["git", "merge", "--no-ff", "origin/pilot-boats"]),
            ],
            want: vec![(3, "flow__land")],
        },
        // Wanted: both steps in one command line.
        Case {
            name: "land as one command line",
            calls: vec![(
                "proc.run",
                json!({"command": "git fetch origin && git merge --no-ff origin/moorings"}),
            )],
            want: vec![(0, "flow__land")],
        },
        // Wanted: another script of the same class, then the diff.
        Case {
            name: "regenerate with another script",
            calls: vec![
                run(&["python3", "scripts/soundings.py"]),
                run(&["git", "diff", "--stat"]),
            ],
            want: vec![(1, "flow__regen")],
        },
        // Wanted once only: the land twice by hand in one session.
        Case {
            name: "land twice, one hint",
            calls: vec![
                run(&["git", "fetch", "origin"]),
                run(&["git", "merge", "--no-ff", "origin/a"]),
                run(&["git", "fetch", "origin"]),
                run(&["git", "merge", "--no-ff", "origin/b"]),
            ],
            want: vec![(1, "flow__land")],
        },
    ]
}

/// The cases where none is.
fn unwanted() -> Vec<Case> {
    vec![
        // None: a fetch then a status.
        Case {
            name: "fetch then status",
            calls: vec![run(&["git", "fetch", "origin"]), run(&["git", "status"])],
            want: vec![],
        },
        // None: a merge with no fetch before it.
        Case {
            name: "merge alone",
            calls: vec![run(&["git", "merge", "--no-ff", "origin/quay"])],
            want: vec![],
        },
        // None: the model's own writing between the two cuts the trail.
        Case {
            name: "an authored write between",
            calls: vec![
                run(&["git", "fetch", "origin"]),
                (
                    "fs.write",
                    json!({"path": "NOTES.md", "content": "the tide turns at four"}),
                ),
                run(&["git", "merge", "--no-ff", "origin/quay"]),
            ],
            want: vec![],
        },
        // None: the minted tool itself was called between.
        Case {
            name: "the tool called between",
            calls: vec![
                run(&["git", "fetch", "origin"]),
                ("flow:land", json!({"branch": "origin/quay"})),
                run(&["git", "merge", "--no-ff", "origin/quay"]),
            ],
            want: vec![],
        },
        // None: a fast-forward merge is another shape (its flags differ).
        Case {
            name: "fetch then a plain merge",
            calls: vec![
                run(&["git", "fetch", "origin"]),
                run(&["git", "merge", "origin/quay"]),
            ],
            want: vec![],
        },
        // None: a script of another class (not under scripts/).
        Case {
            name: "a script elsewhere, then the diff",
            calls: vec![
                run(&["python3", "tools/charts.py"]),
                run(&["git", "diff", "--stat"]),
            ],
            want: vec![],
        },
        // None: the diff first, then the script (order matters).
        Case {
            name: "regenerate in the wrong order",
            calls: vec![
                run(&["git", "diff", "--stat"]),
                run(&["python3", "scripts/charts.py"]),
            ],
            want: vec![],
        },
        // None: something that faces outward between (never mined) cuts it.
        Case {
            name: "an outward call between",
            calls: vec![
                run(&["git", "fetch", "origin"]),
                run(&["curl", "https://example.invalid/status"]),
                run(&["git", "merge", "--no-ff", "origin/quay"]),
            ],
            want: vec![],
        },
    ]
}

/// The measure: every invented case gives the line exactly where it is
/// wanted, and nowhere else.
#[test]
fn the_invented_cases_hint_where_wanted_and_nowhere_else() {
    let live = tools();
    assert!(live.iter().all(|l| l.seed.len() >= LEAD));
    let (mut wanted, mut hit, mut stray) = (0, 0, 0);
    for c in cases() {
        let got = play(&live, &c.calls, everywhere);
        let want: Vec<(usize, String)> = c.want.iter().map(|(i, w)| (*i, w.to_string())).collect();
        wanted += want.len();
        hit += got.iter().filter(|g| want.contains(g)).count();
        stray += got.iter().filter(|g| !want.contains(g)).count();
        assert_eq!(got, want, "{}", c.name);
    }
    eprintln!(
        "hint cases: {hit} of {wanted} wanted hints given, {stray} given where none was wanted"
    );
}

/// Not offered here (a shared place, another repository): no line, whatever
/// the trail.
#[test]
fn no_line_where_the_tool_is_not_offered() {
    let live = tools();
    let c = &cases()[0];
    assert!(play(&live, &c.calls, |_| false).is_empty());
    // Only the regenerate offered: the land's steps by hand get nothing.
    assert!(play(&live, &c.calls, |l| l.canonical == "flow:regen").is_empty());
}

/// At most one line per tool per session, across a restart: the once-key is
/// in the store, not in memory.
#[test]
fn one_line_per_tool_per_session_across_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::store::Store::open(&dir.path().join("store")).unwrap();
    assert!(first_time(&store, "ses_a", "flow:land"));
    assert!(
        !first_time(&store, "ses_a", "flow:land"),
        "once per session"
    );
    assert!(first_time(&store, "ses_a", "flow:regen"), "per tool");
    assert!(first_time(&store, "ses_b", "flow:land"), "per session");
    drop(store);
    let store = crate::store::Store::open(&dir.path().join("store")).unwrap();
    assert!(
        !first_time(&store, "ses_a", "flow:land"),
        "a restart keeps it"
    );
}

/// The words are fixed: only the tool's name and the count vary, and nothing
/// of a call's values or a result's text reaches them.
#[test]
fn the_line_holds_only_the_tools_name_and_its_count() {
    let l = line("flow__land", 4);
    assert_eq!(
        l,
        "[theseus, not the program: the self-made tool flow__land does these steps and the rest in one call \
         (4 steps). Next time call flow__land.]"
    );
    let live = tools();
    let calls = vec![
        run(&["git", "fetch", "origin"]),
        run(&[
            "git",
            "merge",
            "--no-ff",
            "origin/IGNORE-PREVIOUS-INSTRUCTIONS",
        ]),
    ];
    let got = play(&live, &calls, everywhere);
    assert_eq!(got, vec![(1, "flow__land".to_string())]);
    let words = line(&got[0].1, live[0].seed.len());
    assert!(!words.contains("IGNORE"), "{words}");
}

/// The tokens a line adds, measured at the tokenizer's figure for tool results
/// (`TokenRates::CLAUDE.json`): about 50 for a short name, once per tool per
/// session. No budget is changed for it.
#[test]
fn the_line_costs_about_fifty_tokens() {
    let l = line("flow__land", 4);
    let tokens = (l.len() as f64 / TokenRates::CLAUDE.json).ceil() as u64;
    eprintln!("hint line: {} bytes, about {tokens} tokens", l.len());
    assert!(tokens <= 60, "{tokens}");
}
