//! The private half is in no record (372). The log keeps what a tool says as it was, and a command that runs without the mask
//! can print the key file: from there it would be in every copy of the state. So these values, and no others, are taken out of
//! each frame before the store writes it, whoever wrote it, and out of a long output that is kept as a file.

use serde::de::IgnoredAny;
use tokio::sync::Notify;

use crate::scrub::lent::Lent;
use crate::scrub::Scrubber;

pub(crate) struct Unkept {
    exact: Scrubber,
    strings: Lent,
    /// One was there: the owner is told.
    pub met: Notify,
}

impl Unkept {
    /// `seeds` as `(value, name)`.
    pub fn new(seeds: Vec<(String, String)>) -> Self {
        Unkept {
            exact: Scrubber::with_values(seeds.clone()),
            strings: Lent::new(seeds),
            met: Notify::new(),
        }
    }

    /// `text`, a record's JSON or a plain output, without them; none where it holds none.
    pub fn out_of(&self, text: &str) -> Option<String> {
        let (mut clean, n) = self.exact.scrub(text);
        if n == 0 {
            return None;
        }
        self.met.notify_one();
        // A stand-in may have taken a piece of the JSON with it: then each string by itself.
        if serde_json::from_str::<IgnoredAny>(&clean).is_err() {
            if let Ok(mut v) = serde_json::from_str(text) {
                self.strings.clean_value(&mut v);
                clean = v.to_string();
            }
        }
        Some(clean)
    }
}
