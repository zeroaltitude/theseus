//! An answer given beside a working turn, as its message (`docs/design/an-answer-at-once.md`): its words, then one small
//! line in the shape of a reply's footer. The words of that line are `BesideFooter::bits`.

use theseus_protocol::beside::BesideFooter;

use super::DISCORD_LIMIT;

/// The message's parts under `key`: the footer rides on the words when it fits, else it stands alone. With no footer (a
/// post from a daemon before it), the words as they are.
pub fn beside_parts(
    key: &str,
    words: &str,
    footer: Option<&BesideFooter>,
) -> Vec<(String, String)> {
    let mut out = vec![(key.to_string(), words.to_string())];
    let Some(line) = footer.and_then(line) else {
        return out;
    };
    if words.len() + line.len() < DISCORD_LIMIT {
        out[0].1 = format!("{words}\n{line}");
    } else {
        out.push((format!("{key}:footer"), line));
    }
    out
}

fn line(f: &BesideFooter) -> Option<String> {
    let mut bits = f.bits();
    // Its angle brackets keep Discord from an embed, as in a reply's footer.
    bits.extend(f.inspect_url.as_ref().map(|u| format!("[inspect](<{u}>)")));
    (!bits.is_empty()).then(|| format!("-# {}", bits.join(" · ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_footer_rides_on_the_words_or_stands_alone() {
        let f = BesideFooter {
            profile: "opus".into(),
            model: "claude-opus-5-6".into(),
            cost_usd: Some(0.0312),
            working_ms: Some(720_000),
            inspect_url: Some("http://localhost:7433/session/s/turn/t".into()),
        };
        let line = "-# opus · claude-opus-5-6 · $0.0312 · still working, 12m so far · \
                    [inspect](<http://localhost:7433/session/s/turn/t>)";
        let one = beside_parts("answer:act_1", "Pier four.", Some(&f));
        assert_eq!(
            one,
            [("answer:act_1".to_string(), format!("Pier four.\n{line}"))]
        );
        let long = "é".repeat(950);
        let two = beside_parts("answer:act_1", &long, Some(&f));
        assert_eq!(two[0], ("answer:act_1".into(), long));
        assert_eq!(two[1], ("answer:act_1:footer".into(), line.into()));
        for none in [None, Some(&BesideFooter::default())] {
            let bare = beside_parts("answer:act_1", "Pier four.", none);
            assert_eq!(bare, [("answer:act_1".into(), "Pier four.".into())]);
        }
    }
}
