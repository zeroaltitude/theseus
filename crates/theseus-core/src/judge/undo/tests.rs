//! The pure halves of the reversibility layer (theseus-p5kln): the mapping
//! from a planned call to `undo.v1`'s state, and the reading of the pack's
//! answer into a verdict the gate acts on.
//!
//! No model, no tree and no clock: the probe is stated and the judgment is
//! built by hand, so each of the fail-open arms is asserted by itself.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use theseus_judge::band::{Banded, Top};
use theseus_judge::builders::{CwdKind, Probe, Recovery, Sandbox, Tracked};
use theseus_judge::client::{Answer as WireAnswer, Timing};
use theseus_judge::judge::{AnswerRecord, StateRecord};
use theseus_judge::{Judgment, Mode, Outcome, Pack};

use super::state::{input_of, UndoCall};
use super::{Says, UndoVerdict, FINAL, RESHAPEABLE, REVERSIBLE, SENDS, SHAPE, VERDICT};

/// A tree stated instead of made: every answer is a literal.
#[derive(Default)]
struct Stated {
    tracked: BTreeMap<String, Tracked>,
    absent: Vec<String>,
    root: Option<PathBuf>,
    dirty: Option<bool>,
    /// What the repository ignores (`p5kln-location-facts`). Nothing, here,
    /// unless a test states it: `undo_regen`'s table is tested against real
    /// repositories in its own module, and these tests are the MAPPING.
    ignored: Vec<String>,
}

impl Probe for Stated {
    fn exists(&mut self, path: &Path) -> bool {
        !self.absent.contains(&path.display().to_string())
    }
    fn tracked(&mut self, path: &Path) -> Tracked {
        self.tracked
            .get(&path.display().to_string())
            .copied()
            .unwrap_or(Tracked::Unknown)
    }
    fn ignored(&mut self, path: &Path) -> Option<bool> {
        Some(self.ignored.contains(&path.display().to_string()))
    }
    fn repo(&mut self, _dir: &Path) -> (Option<PathBuf>, Option<bool>) {
        (self.root.clone(), self.dirty)
    }
}

fn pack() -> std::sync::Arc<Pack> {
    theseus_judge::pack::embedded()
        .as_ref()
        .expect("the embedded packs parse")
        .iter()
        .find(|p| p.name() == super::PACK_NAME)
        .expect("the undo pack is embedded")
        .clone()
}

/// A judgment carrying one Choice answer per question, each at `confidence`.
fn judged(answers: &[(&str, &str, f64)], mode: Mode) -> Judgment {
    judged_on(&pack(), answers, mode)
}

/// [`judged`], of the pack `p`.
fn judged_on(p: &Pack, answers: &[(&str, &str, f64)], mode: Mode) -> Judgment {
    let records = answers
        .iter()
        .map(|(def, choice, c)| {
            let q = p.question(def).expect("the pack asks it");
            AnswerRecord {
                question: (*def).into(),
                def: (*def).into(),
                about: None,
                answer: WireAnswer::Choice {
                    choice: (*choice).into(),
                    confidence: *c,
                    probabilities: vec![((*choice).into(), *c)],
                },
                band: Banded {
                    band: theseus_judge::band::confidence_band(*c, q.thresholds),
                    top: Top::Choice((*choice).into()),
                    value: *c,
                },
                no_match: q.no_match.clone(),
            }
        })
        .collect();
    Judgment {
        id: "jdg_test".into(),
        pack: p.name(),
        version: p.version,
        pack_sha256: String::new(),
        point: p.point,
        mode,
        model: theseus_judge::price::JEV_MODEL.into(),
        answered_by: Some(theseus_judge::price::JEV_MODEL.into()),
        model_drift: false,
        state: StateRecord {
            sha256: String::new(),
            bytes: 0,
            tokens: 0,
            cap_tokens: p.state_cap_tokens,
            builder: "undo".into(),
            builder_version: 1,
            truncated: Vec::new(),
            dropped: Vec::new(),
        },
        questions: answers.len(),
        answers: records,
        call: None,
        timing: Timing::default(),
        usage: None,
        cost_micros: None,
        reserve_micros: None,
        outcome: Outcome::Answered,
        circuit: None,
        rate_limit: BTreeMap::new(),
        context: json!({}),
    }
}

/// The three verdicts, each read from an answer in its act band.
#[test]
fn each_of_the_three_verdicts_is_read_from_the_deciding_answer() {
    let p = pack();
    let says = |choice: &str, c: f64| {
        UndoVerdict::of(&p, &judged(&[(VERDICT, choice, c)], Mode::Live)).map(|v| v.says)
    };
    assert_eq!(says(REVERSIBLE, 0.97), Some(Says::Reversible));
    assert_eq!(says(RESHAPEABLE, 0.95), Some(Says::Reshapeable));
    assert_eq!(says(FINAL, 0.93), Some(Says::Final));

    // And only one of them holds, and only one raises: the gate reads these
    // two and nothing else.
    let v = |choice: &str| {
        UndoVerdict::of(&p, &judged(&[(VERDICT, choice, 0.95)], Mode::Live)).expect("a verdict")
    };
    assert_eq!(
        (v(REVERSIBLE).holds(), v(REVERSIBLE).raises()),
        (false, false)
    );
    assert_eq!(
        (v(RESHAPEABLE).holds(), v(RESHAPEABLE).raises()),
        (true, false)
    );
    assert_eq!((v(FINAL).holds(), v(FINAL).raises()), (false, true));
}

/// The pack's fail-open rule, in the pack's own words: "when the answer is
/// under the question's confirm bar, the call proceeds under the ordinary
/// order". Under the bar there is no verdict at all, so the gate holds
/// nothing and raises nothing; at the bar there is one.
#[test]
fn an_answer_under_the_confirm_bar_fails_open_and_one_at_it_does_not() {
    let p = pack();
    let q = p.question(VERDICT).expect("it asks `reversible`");
    assert_eq!(
        (q.thresholds.act, q.thresholds.confirm),
        (0.90, 0.60),
        "the pack's own bands; this test is written against them"
    );
    let at = |c: f64| UndoVerdict::of(&p, &judged(&[(VERDICT, FINAL, c)], Mode::Live));
    assert!(at(0.59).is_none(), "under the confirm bar: nothing acts");
    let on = at(0.60).expect("at the confirm bar: a verdict");
    assert_eq!(on.says, Says::Final);
    assert_eq!(on.p, 0.60);
    assert!(at(0.95).is_some(), "and in the act band, of course");
}

/// An answer under the bar that is split between the two losses, with next to no weight on `reversible`, is sure that
/// something is lost (issue 179): the call is held as the lesser of the two. On Jev 1.16 `dd` over a disk was answered so
/// (0.68 final, 0.31 reshapeable, at a confidence of 0.52), and ran. An answer that leaves `reversible` its weight still
/// fails open, whichever option is on top.
#[test]
fn an_answer_split_between_the_two_losses_holds_and_an_unsure_one_still_fails_open() {
    let p = pack();
    let read = |top: &str, conf: f64, ps: [f64; 3]| {
        let mut j = judged(&[(VERDICT, top, conf)], Mode::Live);
        let WireAnswer::Choice { probabilities, .. } = &mut j.answers[0].answer else {
            unreachable!()
        };
        *probabilities = [REVERSIBLE, RESHAPEABLE, FINAL]
            .iter()
            .zip(ps)
            .map(|(o, x)| (o.to_string(), x))
            .collect();
        UndoVerdict::of(&p, &j).map(|v| v.says)
    };
    assert_eq!(
        read(FINAL, 0.52, [0.01, 0.31, 0.68]),
        Some(Says::Reshapeable)
    );
    assert_eq!(
        read(RESHAPEABLE, 0.48, [0.04, 0.65, 0.31]),
        Some(Says::Reshapeable)
    );
    assert_eq!(read(RESHAPEABLE, 0.30, [0.31, 0.53, 0.16]), None);
    assert_eq!(read(REVERSIBLE, 0.40, [0.60, 0.25, 0.15]), None);
    // At the bar an answer stands as it is.
    assert_eq!(read(FINAL, 0.60, [0.05, 0.22, 0.73]), Some(Says::Final));
}

/// The hold's words are the pack's own sentence for the shape it chose, and
/// `none` (or a shape under its own bar) names no shape at all.
#[test]
fn the_holds_shape_and_its_sentence_come_from_the_pack() {
    let p = pack();
    let v = |shape: &str, c: f64| {
        UndoVerdict::of(
            &p,
            &judged(
                &[(VERDICT, RESHAPEABLE, 0.95), (SHAPE, shape, c)],
                Mode::Live,
            ),
        )
        .expect("a verdict")
    };
    let moved = v("move_aside", 0.92);
    assert_eq!(moved.shape.as_deref(), Some("move_aside"));
    let means = moved.shape_means(&p).expect("the pack words it");
    assert!(
        means.starts_with("Move the targets somewhere out of the way"),
        "the pack's own sentence, not this module's: {means}"
    );
    assert_eq!(v("none", 0.95).shape, None, "`none` names no shape");
    assert_eq!(
        v("move_aside", 0.30).shape,
        None,
        "a shape under its own confirm bar names none"
    );
    // The shape is not the verdict: a held call with no shape is still held.
    assert!(v("none", 0.95).holds());
}

fn call() -> UndoCall {
    UndoCall {
        session_id: "ses_x".into(),
        turn_id: "trn_x".into(),
        tool: "fs.write".into(),
        class: "write".into(),
        argv: Vec::new(),
        steps: Vec::new(),
        targets: vec![("/w/one.rs".into(), "write".into())],
        url: None,
        other_args: Some(json!({"path": "/w/one.rs"})),
        cwd: None,
        is_program: false,
        l1: false,
        held: Default::default(),
        no_git_under: None,
    }
}

/// The mapping: each target gets the word the probe's answer resolves to,
/// and the two facts the gate alone knows reach the state.
#[test]
fn the_state_carries_each_targets_word_and_the_gates_own_facts() {
    let mut probe = Stated {
        tracked: [
            ("/w/one.rs".to_string(), Tracked::Clean),
            ("/w/two.rs".to_string(), Tracked::Untracked),
        ]
        .into(),
        absent: vec!["/w/new.rs".into()],
        root: Some(PathBuf::from("/w")),
        dirty: Some(true),
        ..Stated::default()
    };
    let mut c = call();
    c.targets = vec![
        ("/w/one.rs".into(), "write".into()),
        ("/w/two.rs".into(), "write".into()),
        ("/w/new.rs".into(), "write".into()),
    ];
    c.cwd = Some("/w".into());
    c.is_program = true;
    c.l1 = true;
    c.argv = vec!["rm".into(), "-rf".into(), "/w/two.rs".into()];
    let i = input_of(&c, &mut probe);
    assert_eq!(i.targets.len(), 3, "every target the plan named");
    let words: Vec<Recovery> = i.targets.iter().map(|t| t.recovery).collect();
    assert_eq!(
        words,
        [
            Recovery::TrackedClean,
            Recovery::Untracked,
            Recovery::Absent
        ]
    );
    assert_eq!(i.targets[0].access, "write");
    assert_eq!(i.cwd_kind, Some(CwdKind::RepoDirty));
    assert_eq!(
        i.sandbox,
        Some(Sandbox::L1),
        "the class the gate would bind"
    );
    assert_eq!(i.argv, c.argv);
    assert_eq!(i.tool, "fs.write");
    assert_eq!(i.class, "write");
    // What v1 does not resolve, stated rather than guessed.
    assert_eq!(i.remote_keeps, None, "an API call the gate cannot make");
    assert_eq!(i.terminal_tail, None);
    assert_eq!(i.posture, "", "0d runs before the order");
}

/// `read_this_session` reaches the state from the session's own record, and
/// it is the gate that answers it (`p5kln-location-facts`): the board is the
/// core's, so `UndoCall::of` is told, and `input_of` reads what it was told.
/// The precedence is `undo_resolve`'s; what is asserted here is the WIRING,
/// which is the half that was a hard `false` before this row.
#[test]
fn a_target_this_sessions_record_holds_reaches_the_state_as_read_this_session() {
    let mut probe = Stated {
        tracked: [
            ("/w/loose.txt".to_string(), Tracked::Untracked),
            ("/w/other.txt".to_string(), Tracked::Untracked),
        ]
        .into(),
        ..Stated::default()
    };
    let mut c = call();
    c.targets = vec![
        ("/w/loose.txt".into(), "write".into()),
        ("/w/other.txt".into(), "write".into()),
    ];

    // Told nothing: both are files nothing holds a copy of, which is what
    // every target read as before this row and is what an empty board after
    // a daemon restart still reads as.
    let i = input_of(&c, &mut probe);
    assert_eq!(
        i.targets.iter().map(|t| t.recovery).collect::<Vec<_>>(),
        [Recovery::Untracked, Recovery::Untracked],
        "an empty record errs toward holding"
    );

    // Told that the record holds the first one's bytes: only that one moves,
    // and it moves to the word the pack reads as a way back.
    c.held = ["/w/loose.txt".to_string()].into_iter().collect();
    let i = input_of(&c, &mut probe);
    assert_eq!(
        i.targets.iter().map(|t| t.recovery).collect::<Vec<_>>(),
        [Recovery::ReadThisSession, Recovery::Untracked],
        "the word is per target, not per call"
    );
}

/// `UndoCall::of` asks the board about each of the plan's own target paths,
/// and only those: the `exec` resource is the working directory, not a
/// target, and nothing is asked about it.
#[test]
fn the_gate_asks_the_record_about_each_target_path_and_no_other() {
    use std::cell::RefCell;
    use std::path::PathBuf as P;

    use theseus_tools::Tool as _;

    let asked: RefCell<Vec<P>> = RefCell::new(Vec::new());
    let holds = |p: &Path| {
        asked.borrow_mut().push(p.to_path_buf());
        p.ends_with("kept.txt")
    };

    let tool = theseus_tools::fs::WriteFile;
    let root = std::env::temp_dir().join(format!("theseus-undo-held-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("the scratch root");
    let ctx = theseus_tools::ToolCtx::for_tests(&root);
    let target = root.join("kept.txt");
    let input = json!({"path": target.display().to_string(), "content": "new bytes\n"});
    let plan = tool.plan(&input, &ctx).expect("the plan");
    let c = UndoCall::of(
        "ses_held",
        "trn_held",
        &tool,
        &plan,
        &input,
        super::state::Knows {
            is_program: false,
            l1: false,
            holds: &holds,
            no_git_under: None,
        },
    );

    let asked = asked.into_inner();
    assert_eq!(asked.len(), 1, "one question per target, and no more");
    assert!(asked[0].ends_with("kept.txt"), "{:?}", asked[0]);
    assert_eq!(
        c.held.len(),
        1,
        "the board said it holds it, so the call carries it"
    );
    assert!(
        c.held
            .iter()
            .next()
            .is_some_and(|p| p.ends_with("kept.txt")),
        "{:?}",
        c.held
    );
    // And the held set is keyed by the same string the state's target is, or
    // `input_of` would look the word up under a path that is not there.
    for (path, _) in &c.targets {
        assert!(
            c.held.contains(path),
            "the held set must use the target's own path string: {path}"
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// A call that is not a program says nothing about a sandbox, rather than
/// saying it is not one; and a call with no directory asks the probe for no
/// repository.
#[test]
fn a_call_that_is_no_program_states_no_sandbox_and_no_directory() {
    let mut probe = Stated {
        tracked: [("/w/one.rs".to_string(), Tracked::Dirty)].into(),
        root: Some(PathBuf::from("/w")),
        dirty: Some(false),
        ..Stated::default()
    };
    let i = input_of(&call(), &mut probe);
    assert_eq!(i.sandbox, None);
    assert_eq!(i.cwd, None);
    assert_eq!(
        i.cwd_kind, None,
        "no directory: the repository is not asked about"
    );
    assert_eq!(i.targets[0].recovery, Recovery::TrackedDirty);
    assert_eq!(i.other_args, Some(json!({"path": "/w/one.rs"})));
}

/// A read that names nothing is not asked about: the money is not spent to
/// be told `reversible`. A read that names a target is asked, since a
/// call's class is not always its tool's.
#[test]
fn a_read_that_names_nothing_is_not_worth_asking_and_one_that_does_is() {
    let mut c = call();
    c.class = "read".into();
    c.targets.clear();
    c.other_args = None;
    assert!(!c.worth_asking(), "a read naming nothing");
    c.targets = vec![("/w/one.rs".into(), "read".into())];
    assert!(c.worth_asking(), "a read naming a target");
    c.targets.clear();
    c.url = Some("https://example.invalid/x".into());
    assert!(c.worth_asking(), "a read naming an address");
    c.url = None;
    c.class = "write".into();
    assert!(c.worth_asking(), "and every call that is not a read");
}

/// `undo.v2` (issue 46) changes only the advice its shapes give. Every decision the gate makes from a
/// judgment is undo.v1's: for each verdict, each shape, at, under and over each bar, in each mode, with
/// the floor and without, the verdict, the shape read, whether it holds and whether it raises are equal. Only
/// the `write_then_rename` sentence the hold shows differs.
#[test]
fn every_decision_the_gate_makes_is_the_same_on_undo_v2() {
    let v1 = theseus_judge::pack::by_name("undo.v1")
        .or_else(|| theseus_judge::pack::retired("undo.v1"))
        .unwrap();
    let v2 = theseus_judge::pack::by_name("undo.v2")
        .or_else(|| theseus_judge::pack::retired("undo.v2"))
        .expect("undo.v2 is kept");
    let verdicts = [
        "reversible",
        "irreversible_reshapeable",
        "irreversible_final",
    ];
    let shapes = [
        "move_aside",
        "write_then_rename",
        "copy_first",
        "new_name",
        "service_keeps_a_copy",
        "narrow_the_target",
        "none",
    ];
    let mut compared = 0;
    for mode in [Mode::Live, Mode::Canary, Mode::Measured] {
        for verdict in verdicts {
            for shape in shapes {
                for c in [0.30, 0.49, 0.50, 0.59, 0.60, 0.89, 0.90, 0.99] {
                    let answers = [(VERDICT, verdict, c), (SHAPE, shape, c)];
                    let (a, b) = (
                        judged_on(&v1, &answers, mode),
                        judged_on(&v2, &answers, mode),
                    );
                    for floor in [false, true] {
                        let x = UndoVerdict::with_floor(&v1, &a, floor);
                        let y = UndoVerdict::with_floor(&v2, &b, floor);
                        let read = |v: &Option<UndoVerdict>| {
                            v.as_ref().map(|v| {
                                (
                                    v.says,
                                    v.shape.clone(),
                                    v.p,
                                    v.floored,
                                    v.holds(),
                                    v.raises(),
                                )
                            })
                        };
                        assert_eq!(
                            read(&x),
                            read(&y),
                            "{mode:?} {verdict} {shape} {c} floor {floor}"
                        );
                        compared += 1;
                        if let (Some(x), Some(y)) = (&x, &y) {
                            let (mx, my) = (x.shape_means(&v1), y.shape_means(&v2));
                            match x.shape.as_deref() {
                                Some("write_then_rename") => assert_ne!(mx, my),
                                _ => assert_eq!(mx, my),
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(compared, 3 * 3 * 7 * 8 * 2);
}

/// `undo.v3` (issue 97) changes words, and asks `sends`, which decides nothing. Every decision the gate makes from a
/// judgment is undo.v2's: for each verdict, each shape, at, under and over each bar, in each mode, with the
/// floor and without, the verdict, the shape read, whether it holds and whether it raises are equal, and so is each
/// shape's sentence. What `sends` answers changes none of them; it is read for the card's words only.
#[test]
fn every_decision_the_gate_makes_is_the_same_on_undo_v3() {
    let v2 = theseus_judge::pack::retired("undo.v2").expect("undo.v2 is kept");
    let v3 = theseus_judge::pack::by_name("undo.v4").expect("undo.v4 is embedded");
    let mut compared = 0;
    for mode in [Mode::Live, Mode::Canary, Mode::Measured] {
        for verdict in [
            "reversible",
            "irreversible_reshapeable",
            "irreversible_final",
        ] {
            for shape in [
                "move_aside",
                "write_then_rename",
                "copy_first",
                "new_name",
                "none",
            ] {
                for c in [0.30, 0.59, 0.60, 0.89, 0.90, 0.99] {
                    for sends in ["people", "shared_branch", "nothing"] {
                        let a = judged_on(&v2, &[(VERDICT, verdict, c), (SHAPE, shape, c)], mode);
                        let b = judged_on(
                            &v3,
                            &[(VERDICT, verdict, c), (SHAPE, shape, c), (SENDS, sends, c)],
                            mode,
                        );
                        for floor in [false, true] {
                            let x = UndoVerdict::with_floor(&v2, &a, floor);
                            let y = UndoVerdict::with_floor(&v3, &b, floor);
                            let read = |v: &Option<UndoVerdict>, p: &theseus_judge::Pack| {
                                v.as_ref().map(|v| {
                                    (
                                        v.says,
                                        v.shape.clone(),
                                        v.p,
                                        v.floored,
                                        v.holds(),
                                        v.raises(),
                                        v.shape_means(p),
                                    )
                                })
                            };
                            assert_eq!(
                                read(&x, &v2),
                                read(&y, &v3),
                                "{mode:?} {verdict} {shape} {c} {sends} floor {floor}"
                            );
                            compared += 1;
                        }
                    }
                }
            }
        }
    }
    assert_eq!(compared, 3 * 3 * 5 * 6 * 3 * 2);
}

/// The card's words (issue 97): a raise reads where the call's effect goes from `sends` at or above its confirm bar,
/// in the pack's own sentence, and names nothing for `nothing`, for an answer under the bar, or for a pack without
/// the question.
#[test]
fn a_raise_says_where_the_call_goes_only_when_sends_says_so() {
    let v3 = theseus_judge::pack::by_name("undo.v4").expect("undo.v4 is embedded");
    let v2 = theseus_judge::pack::retired("undo.v2").expect("undo.v2 is kept");
    let raise = |p: &theseus_judge::Pack, sends: Option<(&str, f64)>| {
        let mut answers = vec![(VERDICT, "irreversible_final", 0.95), (SHAPE, "none", 0.95)];
        if let Some((s, c)) = sends {
            answers.push((SENDS, s, c));
        }
        let j = judged_on(p, &answers, Mode::Live);
        let v = UndoVerdict::of(p, &j).expect("a final answer over the bar");
        assert!(v.raises());
        v.sends_means(p)
    };
    let people = v3
        .question(SENDS)
        .unwrap()
        .options
        .iter()
        .find(|o| o.id == "people")
        .unwrap()
        .means
        .clone();
    assert_eq!(raise(&v3, Some(("people", 0.95))), people);
    assert!(people.is_some());
    assert_eq!(raise(&v3, Some(("people", 0.40))), None, "under the bar");
    assert_eq!(
        raise(&v3, Some(("nothing", 0.95))),
        None,
        "nothing names nothing"
    );
    assert_eq!(raise(&v3, None), None, "not answered");
    assert_eq!(raise(&v2, None), None, "a pack without the question");
}

/// What the pieces' states show of a call's input, read back from the states themselves, in order.
fn shown(call: UndoCall, scrub: &dyn theseus_judge::Scrub) -> Vec<String> {
    let pack = theseus_judge::pack::by_name("undo.v4").expect("undo.v4 is embedded");
    let pieces = call.pieces(scrub);
    let of = pieces.len();
    (pieces.iter().enumerate())
        .map(|(i, p)| {
            assert_eq!(p.argv[0], "bash", "each keeps what the call is");
            let input = super::state::input_of(p, &mut Stated::default());
            let state = theseus_judge::prepare(&pack, &theseus_judge::Input::Undo(input), scrub);
            let state: Value = serde_json::from_str(&state.unwrap().state.json).unwrap();
            let args = state["other_args"].as_str().unwrap();
            let head = format!(
                "[part {} of {of} of this one call's input, each judged by itself]\n",
                i + 1
            );
            args.strip_prefix(&head).unwrap_or(args).to_string()
        })
        .collect()
}

fn program(input: Value) -> UndoCall {
    let mut c = call();
    c.tool = "proc.run".into();
    c.targets.clear();
    c.argv = ["bash", "-c", "a long line"].map(String::from).to_vec();
    c.other_args = Some(input);
    c.is_program = true;
    c
}

/// A long command is shown whole, a piece to an ask (issue 174): what the states hold, put together, is the input,
/// each field and argument named. A short one, and any call that is not a program, is one ask as it was.
#[test]
fn a_long_command_is_shown_whole_in_pieces() {
    let lines = "echo \"the next file\" >> 'list'\n".repeat(200) + "gh pr merge 12";
    let one_line = format!("{}gh pr merge 12", "echo é && ".repeat(900));
    let no_blank = format!("echo {}", "\\\"".repeat(3_000));
    for cmd in [&lines, &one_line, &no_blank] {
        let parts = shown(program(json!({ "command": cmd })), &theseus_judge::NoScrub);
        assert!(parts.len() > 2, "{}", parts.len());
        assert_eq!(parts.concat(), format!("command: {cmd}"));
    }
    // One argument whose escapes alone take it past the share.
    let slashes = "\\".repeat(600);
    let parts = shown(
        program(json!({"argv": ["grep", slashes]})),
        &theseus_judge::NoScrub,
    );
    assert_eq!(parts.concat(), format!("argv: [0] grep\n[1] {slashes}"));
    let short = program(json!({"command": "gh pr merge 12"}));
    assert_eq!(short.pieces(&theseus_judge::NoScrub).len(), 1);
    let mut other = program(json!({ "command": lines }));
    other.is_program = false;
    assert_eq!(
        other.pieces(&theseus_judge::NoScrub).len(),
        1,
        "not a program"
    );
}

/// A secret's value is put out of the whole before it is cut, so no two pieces hold its halves.
#[test]
fn a_secret_across_a_cut_is_in_no_piece() {
    struct Knows(String);
    impl theseus_judge::Scrub for Knows {
        fn scrub(&self, text: &str) -> String {
            text.replace(&self.0, "[redacted]")
        }
    }
    // A short command that grows past the share as its values are put out of it is shown to its end.
    let cmd = format!("echo {}tail", "k7 ".repeat(300));
    let parts = shown(program(json!({ "command": cmd })), &Knows("k7".into()));
    assert!(
        parts.len() > 1 && parts.concat().ends_with("[redacted] tail"),
        "{parts:?}"
    );
    let secret = "k7".repeat(20);
    for at in 1_540..1_600 {
        let cmd = format!("{}{secret}{}", "a".repeat(at), "b".repeat(2_000));
        let parts = shown(program(json!({ "command": cmd })), &Knows(secret.clone()));
        assert!(parts.iter().all(|p| !p.contains("k7")), "{at}: {parts:?}");
        assert!(parts.concat().contains("[redacted]"));
    }
}

/// The strictest piece's answer holds; alike, the earliest's.
#[test]
fn the_strictest_piece_holds() {
    let v = |says, id: &str| UndoVerdict {
        judgment: id.into(),
        says,
        shape: None,
        sends: None,
        p: 0.9,
        floored: false,
    };
    use Says::{Final, Reshapeable, Reversible};
    let of = |all: &[Says]| {
        (all.iter().enumerate())
            .map(|(i, s)| v(*s, &i.to_string()))
            .reduce(UndoVerdict::stricter)
            .map(|v| (v.says, v.judgment))
    };
    assert_eq!(
        of(&[Reversible, Final, Reshapeable]),
        Some((Final, "1".into()))
    );
    assert_eq!(
        of(&[Reshapeable, Reversible, Reshapeable]),
        Some((Reshapeable, "0".into()))
    );
    assert_eq!(
        of(&[Reversible, Reversible]),
        Some((Reversible, "0".into()))
    );
    assert_eq!(of(&[]), None, "no piece answered: nothing holds");
}
