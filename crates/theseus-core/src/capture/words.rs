//! The words a captured directive keeps: the owner's own, normalised to one line and cut at a size no
//! standing line should pass. How two of them compare is `card::words`.

pub use crate::card::words::same;

/// The longest line kept, in chars: a record rides every prompt of its scope.
pub const MAX_LINE: usize = 240;

/// The message as one line: its whitespace folded, its ends trimmed. None
/// when it is empty or past [`MAX_LINE`] (a long message is not a line to
/// keep as it stands, and nothing here rewrites the owner's words).
pub fn line(text: &str) -> Option<String> {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let n = line.chars().count();
    (n > 0 && n <= MAX_LINE).then_some(line)
}
