//! The file inside a writing model's answer: asked for in one code block and nothing else, it mostly comes so, and
//! sometimes with a sentence around it or with no block at all. Where it cannot be told which lines are the file, there
//! is no file: a wrong guess would be written as if it were whole.

/// A file's text, and whether words around it were left out.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Body {
    pub text: String,
    pub dropped: bool,
}

/// The most lines that may stand around a block and still be words about it, not the file itself.
const WORDS_AROUND: usize = 3;

/// A code block's fence: its mark, how many of it, and whether words follow it (a language), as an opening one's may.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Fence {
    mark: char,
    len: usize,
    named: bool,
}

fn fence(line: &str) -> Option<Fence> {
    let l = line.trim();
    let mark = l.chars().next().filter(|c| ['`', '~'].contains(c))?;
    let len = l.chars().take_while(|c| *c == mark).count();
    let rest = &l[len..];
    // Three marks and a word that holds one more are a word in code, not a fence.
    (len >= 3 && !rest.contains(mark)).then_some(Fence {
        mark,
        len,
        named: !rest.is_empty(),
    })
}

/// The file `answer` holds, or why it holds none. `markdown`: the file itself may have code blocks, so only a block
/// around the whole answer is taken off.
pub(super) fn of(answer: &str, markdown: bool) -> Result<Body, String> {
    let several = || Err("the model answered with several pieces, not one file".to_string());
    let all = answer.trim_matches(['\n', '\r']);
    if all.trim().is_empty() {
        return Err("the model answered with nothing".into());
    }
    // Split at the newline alone, so a file of CRLF lines keeps them.
    let lines: Vec<&str> = all.split('\n').collect();
    let first = lines.iter().find_map(|l| fence(l));
    // The fences that can close the first one: of its mark, and as long. Shorter ones are inside it.
    let marks: Vec<(usize, Fence)> = (lines.iter().enumerate())
        .filter_map(|(n, l)| Some((n, fence(l)?)))
        .filter(|(_, f)| first.is_some_and(|o| f.mark == o.mark && f.len >= o.len))
        .collect();
    let last = lines.len() - 1;
    let inside = |a: usize, b: usize| lines[a + 1..b].join("\n");
    let (text, dropped) = match marks[..] {
        // No block: the answer is the file.
        [] => (all.to_string(), false),
        [(0, _), (end, close)] if end == last && !close.named => (inside(0, end), false),
        // A block around the whole answer with blocks of the file's own in it, or one piece after another: the second
        // fence closes a piece when the third opens one. Two bare fences may be either, and only Markdown has them often.
        [(0, _), (_, second), (_, third), .., (end, close)] if end == last && !close.named => {
            let pieces = !second.named && (third.named || !markdown);
            if pieces {
                return several();
            }
            (inside(0, end), false)
        }
        _ if markdown => (all.to_string(), false),
        // One block, with a few words around it. More than a few, and the fences may be the file's own.
        [(a, _), (b, close)] if !close.named => {
            let around = lines[..a].iter().chain(&lines[b + 1..]);
            if around.filter(|l| !l.trim().is_empty()).count() > WORDS_AROUND {
                return Err("it cannot be told which part of the answer is the file".into());
            }
            (inside(a, b), true)
        }
        [_] => {
            return Err(
                "the answer's code block is not closed, so the file may not be whole".into(),
            )
        }
        _ => return several(),
    };
    if text.trim().is_empty() {
        return Err("the model's code block is empty".into());
    }
    Ok(Body {
        text: format!("{}\n", text.trim_end_matches('\n')),
        dropped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn got(a: &str, md: bool) -> Result<(String, bool), String> {
        of(a, md).map(|b| (b.text, b.dropped))
    }

    fn ok(t: &str, dropped: bool) -> Result<(String, bool), String> {
        Ok((t.to_string(), dropped))
    }

    #[test]
    fn the_file_is_taken_out_of_the_answer() {
        assert_eq!(
            got("```rust\nfn a() {}\n```\n", false),
            ok("fn a() {}\n", false)
        );
        assert_eq!(got("fn a() {}", false), ok("fn a() {}\n", false));
        assert_eq!(
            got("Here it is:\n```\nx\n```\nEnjoy.", false),
            ok("x\n", true)
        );
        assert_eq!(got("~~~py\nx = 1\n~~~", false), ok("x = 1\n", false));
        assert_eq!(
            got("```bat\r\necho a\r\necho b\r\n```", false),
            ok("echo a\r\necho b\r\n", false)
        );
    }

    /// A file with code blocks of its own keeps them, whatever is around it.
    #[test]
    fn a_files_own_blocks_stay_in_it() {
        let md = "# T\n```sh\nls\n```\nend\n";
        assert_eq!(got(&format!("```md\n{md}```"), true), ok(md, false));
        assert_eq!(got(&format!("````md\n{md}````"), true), ok(md, false));
        assert_eq!(got(md, true), ok(md, false));
        let py = "\"\"\"Doc.\n```sh\nrun\n```\n\"\"\"\nx = 1\n";
        assert_eq!(got(&format!("```python\n{py}```"), false), ok(py, false));
        assert_eq!(got(&format!("````python\n{py}````"), false), ok(py, false));
    }

    /// Where it cannot be told what the file is, there is none: never a part of it as if it were whole.
    #[test]
    fn an_answer_that_may_be_a_part_is_no_file() {
        let bare = "\"\"\"Doc.\n```\nrun\n```\n\"\"\"\nx = 1\ny = 2\n";
        for bad in [
            "",
            "```\n```",
            "```py\nx = 1",
            bare,
            "a\n```\nb\n```\nc\n```\nd\n```\n",
            "```\na\n```\nwords\n```\nb\n```",
            "```py\na\n```\nwords\n```py\nb\n```",
        ] {
            assert!(got(bad, false).is_err(), "{bad:?}");
        }
    }
}
