//! The values lent to one run (issue 64), kept out of what Theseus writes down of that run: its
//! output before it is a result, a step, a tail or a kept file, and the words of its own records.
//!
//! The exits read a value whole, verbatim or in an encoding ([`super`]). That is enough for a copy
//! that leaves the machine, whose values stay on the board. It is not enough for what is stored for
//! good, which a later start may read with no board that knows the value. So this reads more, for
//! these values alone:
//!
//! - **As a shell writes it**: quotes, backslashes and `$'…'` between or before its characters, and a
//!   character as an escape (`\n`, `\047`, `\x27`). `set -x`, `printf %q`, `export -p` and a value
//!   doubled inside quotes are one form here, whichever shell wrote them.
//! - **By its lines**: each line of a value of several, long enough to be masked, is masked alone, so
//!   a prefix before each line, or a program that prints one of them, leaves none.
//! - **Begun and not ended**: a tail that ends inside a value does not show its beginning
//!   ([`Lent::unended`]).

use super::{protectable, Scrubber};

/// The most quoting characters read between two of a value's characters: a trace of a trace
/// doubles them, and a run of quotes that is no value is not walked to its end.
const NOISE: usize = 8;

/// The values lent, each under the name its stand-in says.
pub struct Lent {
    exact: Scrubber,
    /// The values and their long lines, longest first, each with its name.
    values: Vec<(String, String)>,
}

impl Lent {
    /// `values` as `(value, name)`; one too short to be masked is left out.
    pub fn new(values: Vec<(String, String)>) -> Self {
        let mut all: Vec<(String, String)> = Vec::new();
        for (value, name) in values {
            let whole = value.trim();
            let lines = whole.lines().map(str::trim).filter(|l| *l != whole);
            for v in std::iter::once(whole).chain(lines) {
                if protectable(v) && !all.iter().any(|(k, _)| k == v) {
                    all.push((v.to_string(), name.clone()));
                }
            }
        }
        all.sort_by_key(|(v, _)| std::cmp::Reverse(v.len()));
        Self {
            exact: Scrubber::with_values(all.clone()),
            values: all,
        }
    }

    /// `text` with every reading of every value replaced by `[redacted:<name>]`.
    pub fn clean(&self, text: &str) -> String {
        // The shell's form first, on the text as it was written: the exact pass may take a line out
        // of the middle of it, and leave the short ones on either side.
        let mut out = self.unquoted(text);
        out = self.exact.scrub(&out).0;
        out
    }

    /// Every string of `v`, cleaned; its keys are the code's own.
    pub fn clean_value(&self, v: &mut serde_json::Value) {
        use serde_json::Value;
        match v {
            Value::String(s) => *s = self.clean(s),
            Value::Array(a) => a.iter_mut().for_each(|v| self.clean_value(v)),
            Value::Object(o) => o.values_mut().for_each(|v| self.clean_value(v)),
            _ => {}
        }
    }

    /// Whether `text` holds a value, in any reading.
    pub fn is_in(&self, text: &str) -> bool {
        self.clean(text) != text
    }

    /// The most bytes one value takes in any reading: what a window's start may have cut into.
    pub fn reach(&self) -> usize {
        // A character as `\u00XX` in a JSON string inside another is 7 bytes, and quoting doubles.
        let longest = self.values.first().map_or(0, |(v, _)| v.len());
        longest.saturating_mul(16).saturating_add(64)
    }

    /// Where a value begins in `text` whose end the text does not hold, at least `least` of its
    /// characters there: the earliest such place, and the value's name.
    pub fn unended(&self, text: &str, least: usize) -> Option<(usize, &str)> {
        let t = text.as_bytes();
        let from = t.len().saturating_sub(self.reach());
        (from..t.len())
            .filter(|&i| t[i] & 0xC0 != 0x80)
            .find_map(|i| {
                let (_, name) = self.values.iter().find(|(v, _)| {
                    let (n, end) = walk(t, i, v.as_bytes());
                    n >= least && n < v.len() && end == t.len()
                })?;
                Some((i, name.as_str()))
            })
    }

    /// `text` with each value a shell quoted replaced (one it left as it is too).
    fn unquoted(&self, text: &str) -> String {
        let t = text.as_bytes();
        let mut out = String::new();
        let (mut copied, mut i) = (0, 0);
        while i < t.len() {
            let hit = self.values.iter().find_map(|(v, name)| {
                let v = v.as_bytes();
                // Most bytes begin no value: only an escape is read further.
                if t[i] != v[0] && t[i] != b'\\' {
                    return None;
                }
                let (n, end) = walk(t, i, v);
                (n == v.len()).then_some((end, name))
            });
            match hit {
                Some((end, name)) => {
                    out.push_str(&String::from_utf8_lossy(&t[copied..i]));
                    out.push_str("[redacted:");
                    out.push_str(name);
                    out.push(']');
                    (copied, i) = (end, end);
                }
                None => i += 1,
            }
        }
        match copied {
            0 => text.to_string(),
            _ => out + &String::from_utf8_lossy(&t[copied..]),
        }
    }
}

/// How many bytes of `v` the text `t` holds from `i` on, read as a shell writes them, and where
/// that reading ends.
fn walk(t: &[u8], i: usize, v: &[u8]) -> (usize, usize) {
    let mut at = i;
    for (n, &want) in v.iter().enumerate() {
        let mut quoting = 0;
        loop {
            if let Some(next) = one(t, at, want) {
                at = next;
                break;
            }
            if n == 0 || quoting == NOISE || !is_quoting(t, at) {
                return (n, at);
            }
            at += 1;
            quoting += 1;
        }
    }
    (v.len(), at)
}

/// The end of `want` at `i`: as it is, or as an escape.
fn one(t: &[u8], i: usize, want: u8) -> Option<usize> {
    let c = *t.get(i)?;
    if c == want {
        return Some(i + 1);
    }
    if c != b'\\' {
        return None;
    }
    let letter = match want {
        b'\n' => b'n',
        b'\r' => b'r',
        b'\t' => b't',
        0x07 => b'a',
        0x08 => b'b',
        0x0b => b'v',
        0x0c => b'f',
        0x1b => b'e',
        _ => 0,
    };
    let next = *t.get(i + 1)?;
    if letter != 0 && (next == letter || (want == 0x1b && next == b'E')) {
        return Some(i + 2);
    }
    let digits = |from: usize, radix: u32| {
        let s = std::str::from_utf8(t.get(from..from + if radix == 8 { 3 } else { 2 })?).ok()?;
        let all = s.chars().all(|c| c.is_digit(radix));
        u32::from_str_radix(s, radix).ok().filter(|_| all)
    };
    if digits(i + 1, 8) == Some(u32::from(want)) {
        return Some(i + 4);
    }
    (next == b'x' && digits(i + 2, 16) == Some(u32::from(want))).then_some(i + 4)
}

/// Whether the byte at `i` only quotes: a quote, a backslash, the `$` of `$'…'`, and the `\r` a
/// terminal puts before a `\n`.
fn is_quoting(t: &[u8], i: usize) -> bool {
    let next = t.get(i + 1);
    match t.get(i) {
        Some(b'\'' | b'"' | b'\\') => true,
        Some(b'$') => matches!(next, Some(b'\'' | b'"')),
        Some(b'\r') => next == Some(&b'\n'),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lent(v: &str) -> Lent {
        Lent::new(vec![(v.into(), "KEY".into())])
    }

    /// What real shells print of a value with quotes, an apostrophe, a dollar, a backslash and
    /// several lines, in a trace and as a quoted word.
    #[test]
    fn what_a_shell_prints_of_a_value_is_masked() {
        let value = "it's \"in\\dented\" $lamp;\nof-the-harbour 42";
        let l = lent(value);
        let printed = [
            ("bash", "set -x; : \"$KEY\""),
            ("bash", "printf '%q\\n' \"$KEY\""),
            ("bash", "export -p | grep -A1 KEY="),
            ("bash", "export -p | sed 's/^/> /' | grep -A1 KEY="),
            ("bash", "echo \"${KEY@Q}\"; echo \"${KEY@A}\""),
            ("bash", "f() { set -x; : \"$KEY\"; }; f 2>&1 | while read -r a; do printf '%q\\n' \"$a\"; done"),
            ("sh", "set -x; : \"$KEY\""),
            ("sh", "export -p | grep -A1 KEY="),
            ("sh", "echo \"$KEY\""),
        ];
        for (shell, script) in printed {
            let out = std::process::Command::new(shell)
                .args(["-c", script])
                .env("KEY", value)
                .output()
                .unwrap();
            let text = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
            assert!(text.contains("dented"), "{shell} {script}: {text}");
            let clean = l.clean(&text);
            assert!(
                clean.contains("[redacted:KEY]"),
                "{shell} {script}: {clean}"
            );
            for part in ["it's", "dented", "lamp", "harbour"] {
                assert!(!clean.contains(part), "{shell} {script}: {clean}");
            }
        }
    }

    #[test]
    fn a_value_is_masked_in_each_form_and_other_text_is_left() {
        let l = lent("INVENTED-'KEY'-1");
        for s in [
            "k=INVENTED-'KEY'-1.",
            r"k=INVENTED-'\''KEY'\''-1.",
            r#"k=INVENTED-'"'"'KEY'"'"'-1."#,
            r"k=INVENTED-\'KEY\'-1.",
            r"k=INVENTED-\047KEY\x27-1.",
            r"k=INVENTED-''KEY''-1.",
        ] {
            let clean = l.clean(s);
            assert!(
                clean.starts_with("k=[redacted:KEY]") && clean.ends_with('.'),
                "{s}: {clean}"
            );
        }
        for s in ["", "INVENTED-", "'INVENTED' \\n é\\", "\\", "$'"] {
            assert_eq!(l.clean(s), s);
        }
    }

    #[test]
    fn a_line_of_a_value_alone_is_masked_and_a_short_one_is_not() {
        let l = lent("-----BEGIN LAMP-----\nQUJDREVGR0hJSktMTU5P\nQg==\n-----END LAMP-----\n");
        let clean = l.clean("  | QUJDREVGR0hJSktMTU5P |\nQg==\n");
        assert_eq!(clean, "  | [redacted:KEY] |\nQg==\n");
    }

    #[test]
    fn a_value_begun_at_the_end_is_found_where_it_begins() {
        let l = lent("INVENTED-'KEY'-1");
        assert_eq!(l.unended("the key: INVEN", 1), Some((9, "KEY")));
        assert_eq!(l.unended(r"the key: INVENTED-'\''KE", 8), Some((9, "KEY")));
        assert_eq!(l.unended("the key: INVEN", 8), None);
        assert_eq!(l.unended("the key: INVENTED-'KEY'-1", 1), None);
        assert_eq!(l.unended("nothing", 1), None);
        assert_eq!(l.unended("é", 1), None);
    }
}
