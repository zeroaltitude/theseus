//! A result's cap (theseus-46v), and what it keeps of what it cuts
//! (theseus-v73m). A job's result (`proc.run`, a batch's step) and a
//! terminal's screen (`term.read`) cut by `[tools] result_max_chars` keep
//! their whole output, as printed, in the session's outputs
//! (`crate::outputs`), and the cut line names the file and the lines it left
//! out, counted in the whole output, with the `fs_read` that reads them. A
//! tool with a cap of its own (`fs.read`, `Tool::result_max_chars`) is cut to
//! a contiguous head at its last whole line, never head and tail. Every other
//! result keeps its head and tail, as before.
//!
//! This is also where a **large payload** is flagged (theseus-czpp): an
//! output of `[tools] large_payload_chars` characters or more, whose whole
//! bytes the keep above has just saved, is given a guid here and recorded on
//! the result ([`crate::payload::Marked`]), and every compile then renders
//! its marker in place of the capped text. The flag is at ingest and nowhere
//! else: the compile reads the record and decides nothing.

use theseus_tools::REST_NARROWER;

use super::{cap, ResultNode, ToolRuntime};
use crate::narrative;
use crate::payload::Marked;
use crate::scrub::Cuts;

/// What the cap made of a result's text: what the model sees, whether it was
/// cut, the file its whole output was kept in, and the large payload it is
/// when its whole output passed `[tools] large_payload_chars`.
#[derive(Debug, Default)]
pub(super) struct Capped {
    pub content: String,
    pub truncated: bool,
    pub full_ref: Option<String>,
    pub payload: Option<Box<Marked>>,
}

/// Where the output in a result's text is, and what it was read from: the
/// output is the text's last `from_end` bytes but its last `after` (a batch's
/// later steps), and `raw`, when it is a job's, the file whose last bytes it
/// is, `unread` bytes not read before them.
#[derive(Debug, Clone, Default)]
pub(super) struct Source {
    pub raw: Option<String>,
    pub unread: u64,
    pub from_end: usize,
    pub after: usize,
}

/// The most lines a cut line's `fs_read` asks for at once: its default.
const READ_LINES: usize = 2000;

impl ToolRuntime {
    /// `text`, `r`'s text, capped: the content, whether it was cut, the
    /// file it names when the whole output was kept, and the large payload
    /// it is when that whole output passed `[tools] large_payload_chars`.
    pub(super) fn capped(&self, session_id: &str, r: &ResultNode<'_>, text: &str) -> Capped {
        let tool = self.tool(r.tool);
        let cuts = self.scrubber.cuts();
        let rest = |left: &str| {
            tool.as_ref()
                .map_or_else(|| REST_NARROWER.into(), |t| t.rest(left))
        };
        if let Some(max) = tool.as_ref().and_then(|t| t.result_max_chars()) {
            let (content, truncated) = head(text, max, rest, &cuts);
            return Capped {
                content,
                truncated,
                ..Capped::default()
            };
        }
        let max = self.result_max_chars;
        let source = r.kept.clone().or_else(|| {
            (r.tool == crate::term::READ).then(|| Source {
                from_end: r.text.len(),
                ..Source::default()
            })
        });
        let Some(source) = source.filter(|_| text.chars().count() > max && max >= 64) else {
            let (content, truncated) = cap(text, max, rest, &cuts);
            return Capped {
                content,
                truncated,
                ..Capped::default()
            };
        };
        let span = output_span(&r.text, &source);
        match self.keep(session_id, r.tool_use_id, &source, span.as_ref(), text) {
            Ok((path, before)) => {
                let (content, truncated) = cap(
                    text,
                    max,
                    |left| {
                        // `left` is a part of `text`: where it starts.
                        let at = left.as_ptr() as usize - text.as_ptr() as usize;
                        words(&path, span.as_ref(), text, at, left, before)
                    },
                    &cuts,
                );
                let payload = self.large(r.tool, text, span.as_ref(), max, &path);
                Capped {
                    content,
                    truncated,
                    full_ref: Some(path),
                    payload,
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, tool = r.tool, "a capped result's whole output was not kept");
                let (content, truncated) = cap(
                    text,
                    max,
                    |left| format!("its whole output was not kept ({e}): {}", rest(left)),
                    &cuts,
                );
                Capped {
                    content,
                    truncated,
                    ..Capped::default()
                }
            }
        }
    }

    /// The large payload `text` is, or None (theseus-czpp). The line is
    /// `[tools] large_payload_chars`, never under the result cap: a payload
    /// the cap did not cut has nothing kept to rehydrate from, and this is
    /// only reached once the keep above has succeeded. The payload's own
    /// text is the output within the result (`span`), so a result's header
    /// is no part of what the marker quotes.
    fn large(
        &self,
        tool: &str,
        text: &str,
        span: Option<&std::ops::Range<usize>>,
        max: usize,
        path: &str,
    ) -> Option<Box<Marked>> {
        let line = self.large_payload_chars;
        if line == 0 {
            return None;
        }
        let whole = span.map_or(text, |s| &text[s.clone()]);
        (whole.chars().count() >= line.max(max)).then(|| Box::new(Marked::of(tool, whole, path)))
    }

    /// The whole output kept: the job's raw file, or the result's own
    /// output. Its path, and the lines before the result's output begins.
    fn keep(
        &self,
        session_id: &str,
        call: &str,
        s: &Source,
        span: Option<&std::ops::Range<usize>>,
        text: &str,
    ) -> anyhow::Result<(String, u64)> {
        let to = self
            .outputs
            .path_for(session_id, call)
            .ok_or_else(|| anyhow::anyhow!("no outputs directory"))?;
        let before = match (&s.raw, span) {
            (Some(raw), _) => theseus_store::blocking(|| {
                let max = self.output_max_bytes.saturating_add(64 * 1024);
                self.outputs
                    .keep_file(std::path::Path::new(raw), &to, s.unread, max)
            })?,
            (None, Some(span)) => {
                theseus_store::blocking(|| self.outputs.keep_text(&text[span.clone()], &to))?;
                0
            }
            (None, None) => anyhow::bail!("its output could not be told from its text"),
        };
        // The identity's key is in no kept file either (372).
        if let Some(u) = self.unkept.get() {
            let text = std::fs::read(&to)?;
            if let Some(clean) = u.out_of(&String::from_utf8_lossy(&text)) {
                self.outputs.keep_text(&clean, &to)?;
            }
        }
        Ok((to.display().to_string(), before))
    }
}

/// Where the output is in the result's text: its last `from_end` bytes but
/// its last `after`. None when the source says more than the text holds, or
/// cuts it inside a character.
fn output_span(text: &str, s: &Source) -> Option<std::ops::Range<usize>> {
    let start = text.len().checked_sub(s.from_end)?;
    let end = text.len().checked_sub(s.after)?;
    // plain cut: checks a span the source recorded; nothing is cut here
    (start <= end && text.is_char_boundary(start) && text.is_char_boundary(end))
        .then_some(start..end)
}

/// The cut line's words for a kept output: the lines `left` (at byte `at`
/// of `text`) holds, counted in the whole output, and the read that returns
/// them; only the file, when the cut is not all output.
fn words(
    path: &str,
    span: Option<&std::ops::Range<usize>>,
    text: &str,
    at: usize,
    left: &str,
    before: u64,
) -> String {
    let lines = |s: &str| s.bytes().filter(|&b| b == b'\n').count() as u64;
    match span.filter(|s| s.start <= at && at + left.len() <= s.end && !left.is_empty()) {
        Some(s) => {
            let first = before + 1 + lines(&text[s.start..at]);
            let last = first + lines(&left[..left.len() - 1]);
            let limit = (last + 1 - first).min(READ_LINES as u64);
            format!(
                "they are lines {first}-{last} of the whole output, kept at {path}; fs_read with \
                 offset={first} and limit={limit} reads them"
            )
        }
        None => format!(
            "the whole output is kept at {path}; fs_read with offset and limit reads it in ranges"
        ),
    }
}

/// `text` cut to at most `max` characters as a contiguous head, at the last
/// whole line that fits and never inside a known value (`cuts`), with a line
/// that says what is not shown and how to get it (`rest`).
fn head(text: &str, max: usize, rest: impl FnOnce(&str) -> String, cuts: &Cuts) -> (String, bool) {
    let n = text.chars().count();
    if n <= max || max < 1024 {
        return (text.to_string(), false);
    }
    // Room for the line that says what is left.
    let keep = max - 512;
    // plain cut: a budget only; `cuts.before` below sets where the head ends
    let mut h = text.char_indices().nth(keep).map_or(text.len(), |(i, _)| i);
    if let Some(i) = text[..h].rfind('\n') {
        h = i + 1;
    }
    let h = cuts.before(text, h);
    let left = &text[h..];
    let size = format!(
        "{} ({})",
        narrative::count(left.lines().count() as u64, "line", "lines"),
        narrative::count(left.chars().count() as u64, "character", "characters")
    );
    (
        format!("{}…[{size} not shown: {}]…\n", &text[..h], rest(left)),
        true,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_head_is_cut_at_a_whole_line_and_says_what_follows() {
        let text: String = (1..=500).map(|i| format!("{i:>6}\trow {i}\n")).collect();
        let (c, cut) = head(
            &text,
            2_000,
            |left| format!("from {}", &left[..6]),
            &Cuts::none(),
        );
        assert!(cut);
        assert!(c.chars().count() <= 2_000, "{}", c.chars().count());
        let shown: Vec<&str> = c.lines().collect();
        let last = shown[shown.len() - 2];
        assert!(
            last.ends_with(&format!("row {}", shown.len() - 1)),
            "{last}"
        );
        assert!(
            shown[shown.len() - 1].starts_with(&format!("…[{} lines (", 500 - (shown.len() - 1))),
            "{c}"
        );
        assert!(
            c.ends_with(&format!("not shown: from {:>6}]…\n", shown.len())),
            "{c}"
        );
        assert_eq!(
            head("short", 2_000, |_| unreachable!(), &Cuts::none()),
            ("short".into(), false)
        );
    }

    /// A head that would end inside a known value ends before it.
    #[test]
    fn a_head_stops_before_a_known_value() {
        let v = "kqzv-tlgr-wjxp-nwsp-hmfb";
        let cuts = crate::scrub::Scrubber::with_values(vec![(v.into(), "v".into())]).cuts();
        let text = format!("{}{v}{}", "x".repeat(1480), "y".repeat(2000));
        let (c, cut) = head(&text, 2_000, |_| String::new(), &cuts);
        assert!(cut);
        assert!(c.starts_with(&format!("{}…[", "x".repeat(1480))), "{c}");
        let (raw, _) = head(&text, 2_000, |_| String::new(), &Cuts::none());
        assert!(raw.contains("kqzv-tlg"), "{raw}");
    }

    #[test]
    fn the_cut_line_counts_lines_in_the_whole_output() {
        let text = "[exit code 1]\nl1\nl2\nl3\nl4\nl5\n";
        let span = 14..text.len();
        let at = text.find("l3").unwrap();
        let left = &text[at..text.find("l5").unwrap()];
        assert_eq!(
            words("/s/o.out", Some(&span), text, at, left, 100),
            "they are lines 103-104 of the whole output, kept at /s/o.out; fs_read with \
             offset=103 and limit=2 reads them"
        );
        // A cut that reaches past the output names the file alone.
        assert_eq!(
            words("/s/o.out", Some(&span), text, 3, &text[3..20], 0),
            "the whole output is kept at /s/o.out; fs_read with offset and limit reads it in ranges"
        );
    }
}
