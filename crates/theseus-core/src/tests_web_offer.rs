//! `web.search` is always offered beside `http.fetch` (issue 177): Theseus needs its key, and a scratch one's call says that it has none.

use std::sync::Arc;
use std::time::Instant;

use crate::secrets::SecretBoard;
use crate::toolrun::{build_runtime, InlineLauncher, ToolRuntime};
use crate::Config;

fn runtime(cfg: &Config) -> ToolRuntime {
    let board = SecretBoard::new(cfg.secrets.keys().cloned(), Instant::now());
    build_runtime(cfg, None, Arc::default(), Arc::new(InlineLauncher), board).unwrap()
}

/// Every path that tells the model its tools: the place-narrowed list for a private and a shared place.
#[test]
fn web_search_is_offered_with_its_key_and_without() {
    use crate::places::PlaceClass;
    let mut cfg = Config::example();
    let approve = crate::policy::Posture::Approve;
    cfg.policy.tools.insert("web.search".into(), approve);
    for keyed in [true, false] {
        if !keyed {
            cfg.secrets.remove("brave_api_key");
        }
        cfg.validate().unwrap();
        let rt = runtime(&cfg);
        assert!(rt.registry.get("http.fetch").is_some());
        assert!(rt.registry.get("web.search").is_some());
        assert!(rt.broker.status().iter().any(|g| g.to == "web.search"));
        for class in [PlaceClass::Private, PlaceClass::Shared] {
            let defs = rt.definitions_for(class.into());
            assert!(defs.iter().any(|d| d["name"] == "web_search"), "{keyed}");
        }
    }
}
