//! Issue 58: the candidate changes only how kind is described.
use crate::{eval, eval_labelled, pack};

#[test]
fn candidate_changes_only_the_kind_wording() {
    let old = pack::by_name("directive.v2").unwrap();
    let mut candidate = (*eval::pack_of("directive.v3").unwrap()).clone();
    assert_eq!(candidate.version, 3);
    assert_ne!(candidate.sha256, old.sha256);
    candidate.version = old.version;
    candidate.sha256.clone_from(&old.sha256);
    let q = candidate
        .questions
        .iter_mut()
        .find(|q| q.id == "kind")
        .unwrap();
    let prev = old.questions.iter().find(|q| q.id == "kind").unwrap();
    assert_ne!(q.instructions, prev.instructions);
    q.instructions.clone_from(&prev.instructions);
    for id in ["none", "preference"] {
        let opt = q.options.iter_mut().find(|o| o.id == id).unwrap();
        let prior = prev.options.iter().find(|o| o.id == id).unwrap();
        assert_ne!(opt.means, prior.means);
        opt.means.clone_from(&prior.means);
    }
    assert_eq!(candidate, *old);
}

#[test]
fn capture_pairs_plain_questions_with_lasting_preferences() {
    let cases = eval_labelled::set("directive.v3").unwrap();
    for pair in [
        "format",
        "usual",
        "recommend",
        "recall",
        "explain",
        "default",
    ] {
        for want in ["none", "preference"] {
            let name = format!("{want}_{pair}");
            let c = cases.iter().find(|c| c.name == name).unwrap();
            assert_eq!(c.expect["kind"], want, "{name}");
        }
    }
}
