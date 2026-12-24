//! Who reads each fix before it counts. A fix is read by another model than the one that wrote it, so an install whose
//! settings name one model only would build fixes that never get through: the setup sees to a second one, of the provider
//! the person uses already, and names it in the settings whether Jev is on or not, since Jev may pick none.

use serde_json::json;
use theseus_core::catalog::{same_model, Catalog};

use theseus_protocol::setup::{State, Step};

use super::{yours, Setup, Wrote, PLAN_AGAIN};

/// The profile the setup adds when the settings name one model only.
const READER: &str = "reviewer";
/// The models it is given: the first that is not the one that builds.
const READERS: [&str; 2] = ["claude-opus-5-6", "claude-sonnet-5-6"];

/// Who reads a fix.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Reviewer {
    /// The settings say so already.
    There,
    /// The settings say so, and it is at another provider than the one that builds: the profile and the provider. The
    /// person moved one of them, so it is said, and left.
    Elsewhere([String; 2]),
    /// A profile there is.
    Named(String),
    /// A profile to add: its name, its provider and its model.
    Made([String; 3]),
    None,
}

impl Setup<'_> {
    pub(super) fn reviewer(&self) -> Reviewer {
        let cfg = &self.cfg;
        // What builds is what is live: the profile the settings start with.
        let Ok(builds) = cfg.profile(&cfg.model.live) else {
            return Reviewer::None;
        };
        let catalog = Catalog::builtin();
        let other = |model: &str| !same_model(&builds.model, model) && catalog.get(model).is_some();
        if let Some(pin) = &cfg.self_improve.reviewer_profile {
            // The person's own choice is left alone, and so is this setup's while it still serves.
            let ours = (self.made.settings.iter())
                .any(|w| w.path == "self.reviewer_profile" && w.after == json!(pin));
            let named = cfg.profile(pin).ok();
            return match named.filter(|p| !same_model(&builds.model, &p.model)) {
                Some(p) if p.provider == builds.provider => Reviewer::There,
                Some(p) => Reviewer::Elsewhere([pin.clone(), p.provider.clone()]),
                None if ours => self.another(&other, &builds.provider),
                None => Reviewer::None,
            };
        }
        self.another(&other, &builds.provider)
    }

    fn another(&self, other: &dyn Fn(&str) -> bool, provider: &str) -> Reviewer {
        let all = self.cfg.all_profiles();
        let mut can: Vec<&String> = (all.iter())
            .filter(|(_, p)| p.provider == provider && other(&p.model))
            .map(|(n, _)| n)
            .collect();
        // The shipped names, the more careful reader first; else the first there is.
        can.sort_by_key(|n| n.as_str() != "opus");
        if let Some(n) = can.first() {
            return Reviewer::Named(n.to_string());
        }
        let first_party = (self.cfg.all_providers().get(provider))
            .is_some_and(|p| p.api_base.trim_end_matches('/') == "https://api.anthropic.com");
        // A name nobody uses: a profile there is keeps its own provider and model.
        let name = std::iter::once(READER.to_string())
            .chain((2..10).map(|i| format!("{READER}-{i}")))
            .find(|n| !all.contains_key(n));
        match (READERS.iter().find(|m| other(m)), name) {
            (Some(m), Some(name)) if first_party => {
                Reviewer::Made([name, provider.to_string(), m.to_string()])
            }
            _ => Reviewer::None,
        }
    }
}

/// What the plan says of it; nothing where there is nothing to say.
pub(super) fn step(who: &Reviewer) -> Option<Step> {
    match who {
        Reviewer::Elsewhere([who, at]) => {
            let does = format!(
                "by these settings fixes are read by the profile {who}, at {at}, which is not the provider that builds \
                 them: name another as `[self] reviewer_profile` if you do not want that"
            );
            Some(Step::new("reviewer", does, State::Done))
        }
        Reviewer::None => Some(yours(
            "reviewer",
            "a second model, which reads each fix before it counts",
            "Every fix is read by another model than the one that wrote it, and your settings name no second one that \
             this setup may use: none of the provider you use, or the reviewer you named is the model that builds. Until \
             there is one, no fix gets through. Add a profile with another model to your settings, and name it as `[self] \
             reviewer_profile`",
            None,
            PLAN_AGAIN,
        )),
        _ => None,
    }
}

/// The settings that say so.
pub(super) fn settings(who: Reviewer) -> Vec<(String, serde_json::Value)> {
    let pin = |n: &str| ("self.reviewer_profile".to_string(), json!(n));
    match who {
        Reviewer::There | Reviewer::Elsewhere(_) | Reviewer::None => vec![],
        Reviewer::Named(n) => vec![pin(&n)],
        Reviewer::Made([name, provider, model]) => vec![
            (format!("profiles.{name}.provider"), json!(provider)),
            (format!("profiles.{name}.model"), json!(model)),
            pin(&name),
        ],
    }
}

/// The sections of `wrote` that a removal would leave with nothing in them: a bare header would say something.
pub(super) fn sections(wrote: &[Wrote]) -> Vec<Vec<String>> {
    let mut out = vec![vec!["contribute".to_string()]];
    for w in wrote {
        let p: Vec<String> = w.path.split('.').map(str::to_string).collect();
        if p.len() == 3 && p[0] == "profiles" && !out.contains(&p[..2].to_vec()) {
            out.push(p[..2].to_vec());
        }
    }
    out
}
