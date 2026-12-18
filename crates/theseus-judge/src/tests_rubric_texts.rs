//! The rubrics' texts and stages (issue 118, `docs/design/judge-rubrics.md`): every retired version's text is carried
//! to be recorded, name for name with `RETIRED`; every pack has a stage; and a retired text is read only under its own
//! digest.

use crate::pack::*;

#[test]
fn every_retired_version_carries_its_text_and_no_other() {
    let texts: Vec<&str> = RETIRED_TEXTS.iter().map(|(n, _)| *n).collect();
    let mut want: Vec<&str> = RETIRED.to_vec();
    let mut got = texts.clone();
    want.sort_unstable();
    got.sort_unstable();
    assert_eq!(
        got, want,
        "RETIRED_TEXTS and RETIRED name the same versions"
    );
    for (name, text) in RETIRED_TEXTS {
        let p = Pack::parse(text).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(
            p.name(),
            *name,
            "a retired text is the version it is listed as"
        );
        assert!(
            by_name(name).is_none(),
            "{name} is retired, so the daemon does not run it"
        );
    }
}

#[test]
fn every_pack_has_a_stage_of_the_loop() {
    let embedded = embedded()
        .as_ref()
        .expect("the embedded packs load")
        .clone();
    for p in embedded.iter() {
        assert!(
            STAGES.contains(&p.point.stage()),
            "{}: {}",
            p.name(),
            p.point.stage()
        );
    }
    let route = by_name("route.v23").expect("route.v23");
    assert_eq!(route.point.stage(), "after_user_message");
    let gate = by_name("security.v6").expect("security.v6");
    assert_eq!(gate.point.stage(), "before_tool_call");
    let stop = by_name("loop.v2").expect("loop.v2");
    assert_eq!(stop.point.stage(), "after_model_answer");
}

#[test]
fn a_retired_text_is_read_only_under_its_own_digest() {
    let (_, text) = RETIRED_TEXTS
        .iter()
        .find(|(n, _)| *n == "route.v14")
        .expect("route.v14 is retired");
    let p = Pack::parse(text).expect("route.v14 parses");
    let (got, read) = retired_text("route.v14", &p.sha256).expect("its own digest reads it");
    assert_eq!(got, *text);
    assert_eq!(read.name(), "route.v14");
    assert!(
        retired_text("route.v14", &"0".repeat(64)).is_none(),
        "another digest reads nothing"
    );
    assert!(
        retired_text("route.v23", &p.sha256).is_none(),
        "a version this build runs is not retired"
    );
    // security.v1's one archived pair counts as one text (`SAME_TEXT`).
    let (name, archived, original) = SAME_TEXT[0];
    assert_eq!(name, "security.v1");
    assert!(retired_text(name, archived).is_some() && retired_text(name, original).is_some());
}
