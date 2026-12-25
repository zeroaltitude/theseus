//! Where a card's task belongs, in words (GitHub issue 157). A child of `forum`.

use std::collections::HashMap;

use theseus_core::places::PlaceClass;
use theseus_protocol::work::WorkView;

use crate::runtime::Shared;

impl Shared {
    /// Where each task belongs, by its view's id (`Harbour survey › Drawings`, issue 157), for a card that is drawn in
    /// `drawn_in`: the words are his own, so they are said in a place that is his alone, and there is nothing to say
    /// anywhere else. A run belongs where its task's record hangs; one that hangs nowhere has no word.
    pub(crate) fn task_places<'v>(
        &self,
        views: impl IntoIterator<Item = &'v WorkView>,
        drawn_in: &str,
    ) -> HashMap<String, String> {
        let core = &self.core;
        let class = core.runner.place_rule.class(&core.cfg, Some(drawn_in));
        let views: Vec<&WorkView> = views.into_iter().collect();
        if class != PlaceClass::Private || views.is_empty() {
            return HashMap::new();
        }
        let Ok(all) = theseus_core::task_graph::all(&core.store) else {
            return HashMap::new();
        };
        let by: HashMap<&str, _> = all.iter().map(|t| (t.id.as_str(), t)).collect();
        let of: HashMap<&str, _> = (all.iter())
            .filter_map(|t| Some((t.session.as_deref()?, t)))
            .collect();
        let get = |id: &str| by.get(id).copied();
        (views.into_iter())
            .filter_map(|v| {
                let t = of.get(v.session_id.as_deref()?)?;
                let over = t.parent.as_deref().filter(|p| by.contains_key(p))?;
                let words = theseus_protocol::plan::place(&get, Some(over));
                Some((v.id.clone(), core.exits.text(&words).0.into_owned()))
            })
            .collect()
    }
}
