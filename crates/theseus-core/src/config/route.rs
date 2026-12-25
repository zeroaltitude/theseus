//! `[route_bench]` (theseus-pw1q.12): the caps of a replay of a whole past
//! turn (`theseus model replay --whole`, and a minted flow's A/B), each a
//! ceiling on one replay: `whole_loops` model calls (24), `whole_seconds` of
//! wall clock (300), `whole_usd` of model spend (0.50), `whole_tree_mb` for
//! the scratch copy of the directory (256).

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteConfig {
    #[serde(default = "default_whole_loops")]
    pub whole_loops: u32,
    #[serde(default = "default_whole_seconds")]
    pub whole_seconds: u64,
    #[serde(default = "default_whole_usd")]
    pub whole_usd: f64,
    #[serde(default = "default_whole_tree_mb")]
    pub whole_tree_mb: u64,
}

fn default_whole_loops() -> u32 {
    24
}

fn default_whole_seconds() -> u64 {
    300
}

fn default_whole_usd() -> f64 {
    0.5
}

fn default_whole_tree_mb() -> u64 {
    256
}

impl Default for RouteConfig {
    fn default() -> Self {
        Self {
            whole_loops: default_whole_loops(),
            whole_seconds: default_whole_seconds(),
            whole_usd: default_whole_usd(),
            whole_tree_mb: default_whole_tree_mb(),
        }
    }
}

impl RouteConfig {
    pub fn validate(&self) -> Result<()> {
        if !(1..=200).contains(&self.whole_loops) {
            bail!(
                "route.whole_loops = {} is outside 1 to 200",
                self.whole_loops
            );
        }
        if !(1..=3600).contains(&self.whole_seconds) {
            bail!(
                "route.whole_seconds = {} is outside 1 to 3600",
                self.whole_seconds
            );
        }
        if !(0.0..=100.0).contains(&self.whole_usd) {
            bail!("route.whole_usd = {} is outside 0 to 100", self.whole_usd);
        }
        if !(1..=4096).contains(&self.whole_tree_mb) {
            bail!(
                "route.whole_tree_mb = {} is outside 1 to 4096",
                self.whole_tree_mb
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The template's `[route_bench]` is the default, and a note may change it.
    #[test]
    fn the_templates_route_section_is_the_default() {
        let cfg = crate::Config::from_toml(crate::Config::EXAMPLE_TOML).unwrap();
        assert_eq!(cfg.route_bench, RouteConfig::default());
        assert!(crate::Config::EXAMPLE_TOML.contains("# [route_bench]\n# whole_loops = 24"));
        let secrets = "[secrets]\nanthropic_api_key = \"op://v/i/f\"\n";
        // The nightly replay's two keys are gone (issue 176): a file that still has them loads, and is told.
        let (old, _) = crate::Config::parse(&format!(
            "{secrets}\n[route_bench]\nreplay_day_usd = 5.0\nwhole_label_bar = 0.9\nwhole_loops = 7\n"
        ))
        .unwrap();
        assert_eq!(old.route_bench.whole_loops, 7);
        let told: Vec<&str> = old.ignored_keys.iter().map(|k| k.name.as_str()).collect();
        assert_eq!(told.len(), 2, "{told:?}");
        assert!(crate::Config::from_toml("[route_bench]\nbogus = 1\n").is_err());
        // The whole-turn replay's caps (theseus-pw1q.20): defaults in the
        // template, each bounded.
        assert_eq!(cfg.route_bench.whole_loops, 24);
        assert_eq!(cfg.route_bench.whole_seconds, 300);
        assert!((cfg.route_bench.whole_usd - 0.5).abs() < f64::EPSILON);
        assert_eq!(cfg.route_bench.whole_tree_mb, 256);
        for bad in [
            "whole_loops = 0",
            "whole_seconds = 0",
            "whole_usd = -1",
            "whole_tree_mb = 0",
        ] {
            assert!(
                crate::Config::parse(&format!("{secrets}\n[route_bench]\n{bad}\n")).is_err(),
                "{bad}"
            );
        }
    }
}
