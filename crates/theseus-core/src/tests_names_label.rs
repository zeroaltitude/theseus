//! `[privacy] sensitive_names` (theseus-oejh3): a pack whose text holds a listed
//! name is said at start by the pack, never by the name. The rig is `tests_route`'s.

use crate::tests_route::rig;

/// A configured name that an embedded pack's text holds is said at start by
/// the pack and the number of hits, never by the name (theseus-oejh3).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pack_naming_a_sensitive_name_is_reported_at_start() {
    let (_, text) = theseus_judge::pack::EMBEDDED
        .iter()
        .find(|(name, _)| *name == "route.v24")
        .expect("route.v24 is embedded");
    let word = text
        .split(|c: char| !c.is_alphanumeric())
        .find(|w| w.chars().count() > 9)
        .expect("a long word in the pack");
    let word = word.to_string();
    let r = rig(None, 0, |c| c.privacy.sensitive_names = vec![word.clone()]);
    r.core.check_pack_text_after_serving();
    let t0 = std::time::Instant::now();
    let phase = loop {
        let found = r
            .core
            .startup_log
            .snapshot()
            .into_iter()
            .find(|p| p.name == crate::pack_names::PHASE);
        if let Some(p) = found {
            break p;
        }
        assert!(t0.elapsed().as_secs() < 10, "no phase for the hit");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    };
    let said = phase.detail.to_string();
    assert!(said.contains("route.v24"), "{said}");
    assert!(
        !said.to_lowercase().contains(&word.to_lowercase()),
        "the name is never said: {said}"
    );
}
