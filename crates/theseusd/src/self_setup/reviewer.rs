//! Who reads each fix before it counts. A fix is read by another model than the one that wrote it, so an install whose
//! settings name one model only would build fixes that never get through: the setup sees to a second one.

use theseus_core::config::PackMode;

use super::Setup;

/// The profile the setup adds when the settings name one model only, and the models it is given, the first that is not
/// the person's own.
pub(super) const READER: &str = "reviewer";
const READERS: [&str; 2] = ["claude-opus-5-6", "claude-sonnet-5-6"];

/// Who reads a fix.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Reviewer {
    /// The settings say so already, or Jev picks.
    There,
    /// A profile there is.
    Named(String),
    /// A profile to add, on this model.
    Made(String),
    None,
}

impl Setup<'_> {
    /// Who reads each fix before it counts: a second model, of the provider the person uses already.
    pub(super) fn reviewer(&self) -> Reviewer {
        let cfg = &self.cfg;
        let own = cfg.self_improve.reviewer_profile.is_some();
        // Jev picks one for each review, where it is on.
        let jev = cfg.judge.enabled && cfg.judge.max_mode != PackMode::Off;
        // What this setup named before stays what it wants, so that a second run finds nothing to do.
        let (Ok(main), false) = (cfg.profile("default"), jev) else {
            return Reviewer::There;
        };
        let named = |name: &str| self.made.settings.iter().any(|w| w.path == name);
        if own && !named("self.reviewer_profile") {
            return Reviewer::There;
        }
        if named(&format!("profiles.{READER}.model")) {
            return Reviewer::Made(match cfg.all_profiles().get(READER) {
                Some(p) => p.model.clone(),
                None => return Reviewer::None,
            });
        }
        if let Some(p) = &cfg.self_improve.reviewer_profile {
            return Reviewer::Named(p.clone());
        }
        let catalog = theseus_core::catalog::Catalog::builtin();
        let other = |model: &str| {
            !theseus_core::catalog::same_model(&main.model, model) && catalog.get(model).is_some()
        };
        let mut can: Vec<&String> = (cfg.all_profiles().iter())
            .filter(|(_, p)| p.provider == main.provider && other(&p.model))
            .map(|(n, _)| n)
            .collect();
        // The shipped names, the more careful reader first; else the first there is.
        can.sort_by_key(|n| !matches!(n.as_str(), "opus"));
        if let Some(n) = can.first() {
            return Reviewer::Named(n.to_string());
        }
        let first_party = (cfg.all_providers().get(&main.provider))
            .is_some_and(|p| p.api_base.trim_end_matches('/') == "https://api.anthropic.com");
        match READERS.iter().find(|m| other(m)) {
            Some(m) if first_party && main.provider == "anthropic" => Reviewer::Made(m.to_string()),
            _ => Reviewer::None,
        }
    }
}
