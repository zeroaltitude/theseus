//! A row or a node with less in it, for a page that holds very many of them
//! (branch 339): a day of a busy ledger is half its rows' few large fields,
//! which no chart of it reads, and the Ship draws thousands of nodes from
//! their first words.

use std::io::{self, Write};

use serde_json::Value;

/// The bytes a field of a brief row may have.
const LARGE: usize = 512;

/// Counts what is written, and stops the writer past `LARGE`.
struct Room(usize);

impl Write for Room {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(b.len())
            .ok_or(io::ErrorKind::WriteZero)?;
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A row's data without its fields of more than `LARGE` bytes.
pub(super) fn large_fields_out(data: &mut Value) {
    if let Some(d) = data.as_object_mut() {
        d.retain(|_, v| match v {
            Value::Null | Value::Bool(_) | Value::Number(_) => true,
            v => serde_json::to_writer(Room(LARGE), v).is_ok(),
        });
    }
}

/// `s` cut at `n` characters, and never inside a known value, which no mask would find then.
pub(super) fn clip(s: &mut String, n: usize) {
    let at = crate::scrub::safe::head(s, n).0.len();
    s.truncate(at);
}

/// Every string in `v` cut at `n` characters.
pub(super) fn clip_all(v: &mut Value, n: usize) {
    match v {
        Value::String(s) => clip(s, n),
        Value::Array(a) => a.iter_mut().for_each(|v| clip_all(v, n)),
        Value::Object(o) => o.values_mut().for_each(|v| clip_all(v, n)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_node_is_cut_at_whole_characters_however_deep() {
        let mut v = json!({"input": {"path": ["żółtość", "ab"]}, "n": 12345});
        clip_all(&mut v, 3);
        assert_eq!(v, json!({"input": {"path": ["żół", "ab"]}, "n": 12345}));
    }
}
