//! The trusted record and the once-only claim (issue 59): every step after the first needs the
//! record, its user and its stage, before its deadline; an interaction is acted on once; nothing
//! shown is cut.

use super::*;

const OWNER: u64 = 100_000_000_000_000_042;
const SECOND: u64 = 100_000_000_000_000_043;

fn dm(user: u64) -> DiscordOrigin {
    DiscordOrigin {
        user_id: user.to_string(),
        channel_id: "500".into(),
        guild_id: None,
    }
}

fn begun(rs: &Records, kind: &'static str, id: &str, needs_agree: bool) {
    let r = Record {
        target: "docs".into(),
        needs_agree,
        deadline: rs.now() + Duration::from_secs(600),
        url: "https://auth.example.invalid/authorize".into(),
        ..rs.fresh(kind, id, OWNER, dm(OWNER))
    };
    rs.begin(r);
}

/// What was agreed is the record's: a sign-in that needs I agree is not ready until its user's own
/// press moves it, and a sent one takes no second form.
#[test]
fn a_form_needs_the_agree_the_record_holds() {
    let rs = Records::default();
    begun(&rs, "mcpin", "s1", true);
    assert_eq!(
        rs.step("mcpin", "s1", Some((OWNER, "500")), Record::ready)
            .unwrap_err(),
        Why::Stage,
        "no agree yet"
    );
    rs.set("mcpin", "s1", Stage::Agreed);
    assert!(rs
        .step("mcpin", "s1", Some((OWNER, "500")), Record::ready)
        .is_ok());
    rs.set("mcpin", "s1", Stage::Pasted);
    assert_eq!(
        rs.step("mcpin", "s1", Some((OWNER, "500")), Record::ready)
            .unwrap_err(),
        Why::Stage,
        "sent already"
    );
}

/// A second owner, or no presser, goes no further with the first owner's sign-in.
#[test]
fn another_user_cannot_step_a_sign_in() {
    let rs = Records::default();
    begun(&rs, "mcpin", "s1", false);
    assert_eq!(
        rs.step("mcpin", "s1", Some((SECOND, "500")), Record::ready)
            .unwrap_err(),
        Why::NotYours
    );
    assert_eq!(
        rs.step("mcpin", "s1", None, Record::ready).unwrap_err(),
        Why::NotYours
    );
    assert_eq!(
        rs.step("mcpin", "s1", Some((OWNER, "900")), Record::ready)
            .unwrap_err(),
        Why::NotYours,
        "the same user, from another place"
    );
    assert!(rs
        .step("mcpin", "s1", Some((OWNER, "500")), Record::ready)
        .is_ok());
}

/// An id this binding never issued, of any kind, is refused.
#[test]
fn an_unissued_id_is_refused() {
    let rs = Records::default();
    begun(&rs, "mcpin", "s1", false);
    assert_eq!(
        rs.step("mcpin", "forged", Some((OWNER, "500")), Record::ready)
            .unwrap_err(),
        Why::Missing
    );
    assert_eq!(
        rs.step("gsi", "s1", Some((OWNER, "500")), Record::ready)
            .unwrap_err(),
        Why::Missing,
        "another kind's id is not this kind's"
    );
}

/// Past its deadline a record is refused and retired: the clock is moved, nothing sleeps.
#[test]
fn a_record_past_its_deadline_is_refused_and_retired() {
    let rs = Records::default();
    begun(&rs, "mcpin", "s1", false);
    rs.advance(Duration::from_secs(599));
    assert!(rs
        .step("mcpin", "s1", Some((OWNER, "500")), Record::ready)
        .is_ok());
    rs.advance(Duration::from_secs(2));
    assert_eq!(
        rs.step("mcpin", "s1", Some((OWNER, "500")), Record::ready)
            .unwrap_err(),
        Why::Stale
    );
    assert_eq!(
        rs.step("mcpin", "s1", Some((OWNER, "500")), Record::ready)
            .unwrap_err(),
        Why::Missing
    );
}

/// A newer sign-in of a kind retires the older one, so an old form is refused before it reaches
/// the daemon; another kind's is untouched; a sign-out retires its target's.
#[test]
fn a_newer_sign_in_and_a_sign_out_retire_the_old() {
    let rs = Records::default();
    begun(&rs, "mcpin", "old", false);
    begun(&rs, "gsi", "g1", false);
    begun(&rs, "mcpin", "new", false);
    assert_eq!(
        rs.step("mcpin", "old", Some((OWNER, "500")), Record::ready)
            .unwrap_err(),
        Why::Missing
    );
    assert!(rs
        .step("mcpin", "new", Some((OWNER, "500")), Record::ready)
        .is_ok());
    assert!(rs
        .step("gsi", "g1", Some((OWNER, "500")), Record::ready)
        .is_ok());
    rs.retire_target("mcpin", "docs");
    assert_eq!(
        rs.step("mcpin", "new", Some((OWNER, "500")), Record::ready)
            .unwrap_err(),
        Why::Missing
    );
    assert_eq!(rs.len(), 1);
}

/// An interaction is acted on once while Discord could deliver it again, and forgotten after.
#[test]
fn an_interaction_is_claimed_once() {
    let rs = Records::default();
    assert!(rs.claim(7));
    assert!(!rs.claim(7), "a second delivery");
    assert!(rs.claim(8));
    rs.advance(CLAIM_FOR + Duration::from_secs(1));
    assert!(rs.claim(7), "past its life it is gone from the list");
}

/// Nothing shown is cut: lines are split over messages whole, an address too long for one message
/// is refused, and a line too long for one is refused.
#[test]
fn nothing_shown_is_cut() {
    let lines: Vec<String> = (0..40)
        .map(|n| {
            format!(
                "Part of the sign-in goes through `host{n}.example.invalid`, padded {}",
                "x".repeat(60)
            )
        })
        .collect();
    let pages = pages(&lines).unwrap();
    assert!(pages.len() > 1);
    assert!(pages.iter().all(|p| p.chars().count() <= SHOWN_MAX));
    let joined = pages.join("\n");
    for l in &lines {
        assert!(joined.contains(l.as_str()), "every line whole");
    }
    assert!(super::pages(&["y".repeat(SHOWN_MAX + 1)]).is_none());
    let long = format!("https://auth.example.invalid/{}", "z".repeat(SHOWN_MAX));
    assert!(address_words(&long).is_none());
    assert!(address_words("https://auth.example.invalid/a").is_some());
}

/// The paste and token forms fit Discord's caps as built (issue 71): the 19th sign-in's paste
/// modal was refused with 50035, its description 118 against the cap of 100, and the token
/// form's 148. The builder clips as a net; each raw text is written to fit, and the test holds
/// it there — the built description must be the raw whole, so the net is never in use.
#[test]
fn the_paste_and_token_forms_fit_discords_caps() {
    use crate::runtime::{aws_alerts, google_sign_in, mcp_sign_in};
    let address = "The whole address (at most 4,000 characters), kept nowhere.";
    let token = "The Token=… value, or the whole link (copy it, do not open it; at most 4,000).";
    for (m, about) in [
        (mcp_sign_in::modal("s1"), address),
        (google_sign_in::modal("g1"), address),
        (aws_alerts::modal("a1"), token),
    ] {
        let d = &m["data"];
        assert!(
            d["title"].as_str().unwrap().chars().count() <= super::TITLE_MAX,
            "title over the cap: {}",
            d["title"]
        );
        let c = &d["components"][0];
        assert!(
            c["label"].as_str().unwrap().chars().count() <= super::LABEL_MAX,
            "label over the cap: {}",
            c["label"]
        );
        assert_eq!(
            c["description"].as_str().unwrap(),
            about,
            "the raw text must fit the cap whole; the clip is the net, never in use here"
        );
    }
    // A too-long text comes back clipped, never refused: the net holds.
    let long = "z".repeat(200);
    let f = super::form("x:1", "t", "l", &long);
    assert_eq!(
        f["data"]["components"][0]["description"]
            .as_str()
            .unwrap()
            .chars()
            .count(),
        super::ABOUT_MAX
    );
}
