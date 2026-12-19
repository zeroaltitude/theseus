//! Jev's tool picks (issue 137, `tools.v1`): which of the tools a turn's message needs, loaded with their full
//! definitions before the turn's first request.
//!
//! The pack's one Choice answers with a probability for every tool the place may use (and `none`); the rule here
//! reads those probabilities, never the choice alone: the tools at `pick_floor` or more, most probable first,
//! until together with what came before them they reach `pick_cut`, and at most `pick_max`. `none` counts toward
//! the cut and is never a pick, so a message Jev thinks needs no listed tool loads nothing. Chosen on the 276
//! saved requests of the build 264 measurement (the report has the numbers).

use super::FIND;

/// The pack's own option for "no listed tool".
pub const NONE: &str = "none";

/// The picks a turn loads from Jev's probabilities `probs` (option id, probability), most probable first.
pub fn chosen(probs: &[(String, f64)], floor: f64, cut: f64, max: u32) -> Vec<(String, f64)> {
    let mut ranked: Vec<&(String, f64)> = probs.iter().filter(|(_, p)| p.is_finite()).collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut out = Vec::new();
    let mut sum = 0.0;
    for (id, p) in ranked {
        if out.len() >= max as usize || sum >= cut || *p < floor {
            break;
        }
        sum += p;
        if id != NONE && id != FIND {
            out.push((id.clone(), *p));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(v: &[(&str, f64)]) -> Vec<(String, f64)> {
        v.iter().map(|(n, x)| (n.to_string(), *x)).collect()
    }

    /// A sure first pick loads alone: it reaches the cut by itself.
    #[test]
    fn a_sure_pick_loads_alone() {
        let got = chosen(&p(&[("b", 0.03), ("a", 0.95), ("c", 0.02)]), 0.1, 0.9, 5);
        assert_eq!(got, p(&[("a", 0.95)]));
    }

    /// Unsure: every tool over the floor, most probable first, until the cut; none under the floor.
    #[test]
    fn an_unsure_answer_loads_the_tools_over_the_floor_until_the_cut() {
        let probs = p(&[
            ("a", 0.4),
            ("b", 0.3),
            ("c", 0.15),
            ("d", 0.08),
            ("e", 0.07),
        ]);
        assert_eq!(
            chosen(&probs, 0.1, 0.9, 5),
            p(&[("a", 0.4), ("b", 0.3), ("c", 0.15)])
        );
        assert_eq!(chosen(&probs, 0.1, 0.6, 5), p(&[("a", 0.4), ("b", 0.3)]));
        assert_eq!(chosen(&probs, 0.1, 0.9, 1), p(&[("a", 0.4)]));
        assert!(chosen(&probs, 0.1, 0.9, 0).is_empty());
    }

    /// `none` counts toward the cut and is never a pick: a message that needs no listed tool loads nothing.
    #[test]
    fn none_is_never_a_pick() {
        assert!(chosen(&p(&[("none", 0.92), ("a", 0.05)]), 0.1, 0.9, 5).is_empty());
        assert_eq!(
            chosen(&p(&[("none", 0.5), ("a", 0.3), ("b", 0.2)]), 0.1, 0.9, 5),
            p(&[("a", 0.3), ("b", 0.2)])
        );
    }
}
