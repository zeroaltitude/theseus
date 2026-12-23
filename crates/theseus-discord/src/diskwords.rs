//! What the owner is told when free space under the state dir crosses a line
//! or comes back (theseus-f337): the words of a `disk` post. Apart from
//! `render.rs`, which is at its ceiling.

use serde_json::Value;

/// `Free space under the state dir fell below the warning: 4,000 MB free of
/// 100,000 MB (health warns below 5,120 MB). ...`
pub(crate) fn disk_note(body: &Value) -> String {
    use theseus_core::owner_note::{detailed, note, Kind};
    let gb = |k: &str| {
        let mb = body[k].as_u64().unwrap_or(0) as f64;
        match mb {
            m if m < 1024.0 => format!("{m:.0} MB"),
            m if m < 10.0 * 1024.0 => format!("{:.1} GB", m / 1024.0),
            m => format!("{:.0} GB", m / 1024.0),
        }
    };
    let free = format!("{} of {} is free where Theseus keeps its records.", gb("free_mb"), gb("total_mb"));
    let lines = format!(
        "it warns below {} and stops below {} (`[server] disk_warn_mb`, `disk_floor_mb`)",
        gb("warn_mb"),
        gb("floor_mb")
    );
    let said = match body["state"].as_str() {
        Some("below_floor") => note(
            Kind::Alert,
            "The disk is almost full, so Theseus runs nothing new",
            &free,
            "What was running has been stopped, so that nothing is lost. Make room and it goes on by itself.",
        ),
        Some("low") => match body["left"].as_str() {
            Some("below_floor") => note(
                Kind::Fyi,
                "Theseus runs programs again, but the disk is still nearly full",
                &free,
                "",
            ),
            // An FYI: a warning that stops nothing (issue 100); below the floor stays an Alert.
            _ => note(
                Kind::Fyi,
                "The disk is getting full",
                &free,
                "Nothing is stopped yet.",
            ),
        },
        _ => note(Kind::Fyi, "The disk has room again", &free, ""),
    };
    detailed(&said, &[&lines])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn each_state_has_its_words() {
        let body = |state: &str, left: Value| {
            json!({"kind": "disk", "state": state, "left": left, "free_mb": 4000,
                "total_mb": 100000, "warn_mb": 5120, "floor_mb": 1024})
        };
        // Issue 100: a warning that stops nothing is an FYI, so it goes to the notify channel; below
        // the floor jobs stop, an Alert in the DM.
        assert_eq!(
            disk_note(&body("low", json!("ok"))),
            "ℹ️ FYI · The disk is low\nfree space under the state dir: 4,000 MB free of \
             100,000 MB (health warns below 5,120 MB)"
        );
        assert_eq!(
            disk_note(&body("below_floor", json!("low"))),
            "⚠️ Alert · The disk is below the floor: new jobs are refused\nfree space under the \
             state dir: 4,000 MB free of 100,000 MB (floor 1,024 MB)\nRunning jobs are stopped."
        );
        assert!(disk_note(&body("low", json!("below_floor")))
            .contains("back over the floor, but still low"));
        assert_eq!(
            disk_note(&body("ok", json!("low"))),
            "ℹ️ FYI · The disk is back to normal\nfree space under the state dir: 4,000 MB free \
             of 100,000 MB"
        );
    }
}
