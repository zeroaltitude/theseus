//! What `profile.list` says of each profile on the wire: where its model comes from, that an older cockpit refuses none,
//! and its configured effort.

use crate::catalog::ModelOrigin;
use crate::tests_route::rig;

#[tokio::test]
async fn profile_list_names_each_profiles_origin() {
    for (vouched, want) in [
        (None, "cn"),
        (Some(ModelOrigin::Unknown), "unknown"),
        (Some(ModelOrigin::Eu), "eu"),
    ] {
        let r = rig(None, 1, |c| {
            if let Some(o) = vouched {
                c.serve_glm_unrestricted();
                c.vouch_zai(o);
            }
        });
        let list = r.core.profile_list();
        let origin = |n: &str| {
            list.profiles
                .iter()
                .find(|p| p.name == n)
                .and_then(|p| p.origin.clone())
        };
        assert_eq!(origin("sonnet").as_deref(), Some("us"));
        assert_eq!(origin("glm").as_deref(), Some(want), "{vouched:?}");
    }
}

/// `profile.list` sends `cleared: true` for every configured profile, on the
/// wire (review of issue 46): a cockpit page open since before the upgrade
/// runs the old floor, `greyOf(mark, name, profile)`, which returned null at
/// once for `profile.cleared === true` and otherwise refused every profile of a
/// private or sensitive session, US ones too. Given this response it greys
/// nothing, as the current cockpit does.
#[tokio::test]
async fn profile_list_still_tells_an_older_cockpit_that_every_profile_is_cleared() {
    let r = rig(None, 1, |_| {});
    let wire = serde_json::to_value(r.core.profile_list()).unwrap();
    let profiles = wire["profiles"].as_array().unwrap();
    assert!(profiles.len() >= 2, "{wire}");
    for p in profiles {
        assert_eq!(p["cleared"], serde_json::Value::Bool(true), "{p}");
    }
    assert!(
        profiles.iter().any(|p| p["origin"] == "cn"),
        "a restricted-origin profile is cleared too: {wire}"
    );
}

/// `ProfileInfo.effort` is the effort the profile is configured at, so the
/// cockpit can group `opus` and `opus_high` (a profile of the operator's own,
/// added here) as one model at two efforts before any turn has said what it
/// ran at (theseus-yxkww); a profile with none configured says none.
#[tokio::test]
async fn profile_list_carries_each_profiles_configured_effort() {
    let r = rig(None, 1, |c| {
        let text = format!(
            "{}\n[profiles.opus_high]\nprovider = \"anthropic\"\nmodel = \"claude-opus-5-5\"\neffort = \"high\"\n",
            crate::Config::EXAMPLE_TOML
        );
        let (mut with, _) = crate::Config::parse(&text).unwrap();
        with.server = c.server.clone();
        with.tools = c.tools.clone();
        with.judge = c.judge.clone();
        with.routing = c.routing.clone();
        with.memory = c.memory.clone();
        with.ontology = c.ontology.clone();
        *c = with;
    });
    let list = r.core.profile_list();
    let effort = |n: &str| {
        list.profiles
            .iter()
            .find(|p| p.name == n)
            .unwrap_or_else(|| panic!("no profile {n}"))
            .effort
            .clone()
    };
    assert_eq!(effort("opus_high").as_deref(), Some("high"));
    assert_eq!(effort("haiku").as_deref(), Some("low"));
    assert_eq!(effort("sonnet"), None);
}
