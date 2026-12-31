//! `theseus content`'s lines (theseus-9ymz0): the labelled items of a conversation, one line for each label, and what
//! a clearing did.

use theseus_protocol::{ContentCleared, ItemLabelsView};

/// The items' lines: `injection  12-08 14:47  trs_…  a fetched page from http.fetch https://…`, a cleared label said as
/// that, and one whose record does not read as not known. One line that says so when no item is labelled.
pub fn item_lines(items: &[ItemLabelsView]) -> Vec<String> {
    if items.is_empty() {
        return vec!["no item here is labelled".into()];
    }
    let mut out = Vec::new();
    for i in items {
        let kind = i.kind.as_deref().unwrap_or("item").replace('_', " ");
        if i.state == "failed" && i.flags.is_empty() {
            let why = i.why.as_deref().unwrap_or("it could not be read");
            out.push(format!(
                "{:<12} {}  not known to be clean: {why}",
                "unread", i.node
            ));
        }
        for f in &i.flags {
            let cleared = match &f.removed {
                Some(by) => format!("  (cleared by {by})"),
                None => String::new(),
            };
            out.push(format!(
                "{:<12} {}  {}  {kind} from {}{cleared}",
                f.flag,
                super::fmt_time(f.at_ms),
                i.node,
                f.source
            ));
        }
    }
    out
}

/// What a clearing did.
pub fn cleared_line(r: &ContentCleared) -> String {
    format!(
        "cleared {} from {} ({} from {})",
        r.flag,
        r.node,
        r.kind.replace('_', " "),
        r.source
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use theseus_protocol::ItemFlag;

    #[test]
    fn each_label_has_its_line_with_the_item_and_its_source() {
        let flag = |flag: &str, removed: Option<&str>| ItemFlag {
            flag: flag.into(),
            source: "http.fetch https://example.com/x".into(),
            at_ms: 1_000,
            removed: removed.map(str::to_string),
            ..ItemFlag::default()
        };
        let item = ItemLabelsView {
            node: "trs_1".into(),
            kind: Some("fetched_page".into()),
            flags: vec![flag("injection", None), flag("secret", Some("the CLI cli"))],
            ..ItemLabelsView::default()
        };
        let lines = item_lines(&[item]);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(
            lines[0].starts_with("injection ")
                && lines[0].ends_with("trs_1  fetched page from http.fetch https://example.com/x"),
            "{}",
            lines[0]
        );
        assert!(
            lines[1].ends_with("(cleared by the CLI cli)"),
            "{}",
            lines[1]
        );
        assert_eq!(item_lines(&[]), ["no item here is labelled"]);
        let unread = ItemLabelsView {
            node: "trs_2".into(),
            state: "failed".into(),
            why: Some("its record does not read".into()),
            ..ItemLabelsView::default()
        };
        assert_eq!(
            item_lines(&[unread]),
            ["unread       trs_2  not known to be clean: its record does not read"]
        );
        let r = ContentCleared {
            node: "trs_1".into(),
            flag: "injection".into(),
            kind: "fetched_page".into(),
            source: "http.fetch https://example.com/x".into(),
            ..ContentCleared::default()
        };
        assert_eq!(
            cleared_line(&r),
            "cleared injection from trs_1 (fetched page from http.fetch https://example.com/x)"
        );
    }
}
