//! What the owner's note of a key's use says of the items in front of the model that the check says steer it (the
//! owner's rule of 2026-12-30: reading a key is never asked about and always told, and the note names a suspicious item).
//! Read from the items in the context of the very request that made the call (`item_labels::context`, build 316), never
//! from the conversation. It asks nothing and stops nothing.

use crate::content::{Flag, Label};
use crate::toolrun::TurnCtx;

/// The most items a note names, and the most characters of where one came from.
const NAMED: usize = 3;
const SOURCE: usize = 120;

/// The sentence of the note of the call `correlation_id`, with a space after it: each item by its kind and where it came from, never its words.
/// Empty when none is labelled. `mask` takes the lent value out of a source before it is cut.
pub(super) fn said(
    tc: &TurnCtx<'_>,
    correlation_id: &str,
    mask: &dyn Fn(&str) -> String,
) -> String {
    let found = crate::item_labels::context::standing_at(
        tc.store,
        tc.session_id,
        correlation_id,
        Flag::Injection,
    );
    match found {
        Ok(items) => named(&items, mask),
        Err(e) => {
            tracing::warn!(error = %format!("{e:#}"), "a key's note: the labels in front of the model could not be read");
            "Whether something in front of Theseus seems to be trying to steer it could not be read. "
                .into()
        }
    }
}

/// [`said`], on what was found.
fn named(items: &[Label], mask: &dyn Fn(&str) -> String) -> String {
    if items.is_empty() {
        return String::new();
    }
    let mut each: Vec<String> = (items.iter().take(NAMED))
        .map(|l| {
            let from = mask(&l.source).replace('`', "'");
            let from = from.split_whitespace().collect::<Vec<_>>().join(" ");
            let from = crate::scrub::safe::head_marked(&from, SOURCE);
            format!("{} from `{from}`", l.kind.said())
        })
        .collect();
    if items.len() > NAMED {
        each.push(format!("{} more", items.len() - NAMED));
    }
    format!(
        "Something in front of Theseus for this seems to be trying to steer it: {}. ",
        each.join("; ")
    )
}

/// What a folded note's one line adds when [`said`] says something.
pub(super) fn closed(said: &str) -> &'static str {
    match said.is_empty() {
        true => "",
        false => " (open it: something in front of Theseus may be steering it)",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::ItemKind;

    fn label(kind: ItemKind, source: &str) -> Label {
        crate::content::deterministic::label(Flag::Injection, "nod_1", kind, source.into(), 1)
    }

    /// Each item by what it is and where it came from, on one line, the lent value masked before the cut; the rest
    /// counted; nothing when there is none.
    #[test]
    fn the_items_are_named_by_kind_and_source() {
        let mask = |s: &str| s.replace("KEY-VALUE", "[key]");
        assert_eq!(named(&[], &mask), "");
        let page = label(
            ItemKind::FetchedPage,
            "http.fetch https://example.com/`KEY-VALUE`\nmore",
        );
        assert_eq!(
            named(std::slice::from_ref(&page), &mask),
            "Something in front of Theseus for this seems to be trying to steer it: a fetched page from `http.fetch \
             https://example.com/'[key]' more`. "
        );
        let long = label(
            ItemKind::ToolResult,
            &format!("{}KEY-VALUE", "x".repeat(115)),
        );
        let many = [page.clone(), long, page.clone(), page.clone(), page];
        let said = named(&many, &mask);
        assert!(said.ends_with("; 2 more. "), "{said}");
        assert!(!said.contains("KEY"), "{said}");
        assert_eq!(closed(""), "");
        assert!(closed(&said).contains("steering"));
    }
}
