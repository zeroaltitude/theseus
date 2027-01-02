//! Main is public. Before a landing is pushed, the values of the vault are looked for in it, and Jev is asked one question of all that
//! would be new there: does it tell strangers something private? A yes of his goes to the owner. What he is not sure of, and a file that
//! is no text, goes out, and the owner hears of it with the landing's end. Names are the gate's to find (`scripts/scrub-added.sh`).

use anyhow::{bail, ensure, Result};
use theseus_judge::builders::{PrivateInput, PrivatePart, PRIVATE_PIECE};

use super::book::Landing;
use super::{blocking, short, Place};
use crate::ask;
use crate::judge::private::{Said, Silent};
use crate::rpc::Core;
use crate::toolrun::TurnCtx;

/// The most of one question, as it is shown to Jev, with room for where each part of it stands.
const PIECE: usize = PRIVATE_PIECE - 500;
/// How many pieces are asked about at once.
const AT_ONCE: usize = 8;
/// How many places his line names.
const NAMED: usize = 5;
/// The answer by which he lets a finding go out.
const PUBLISH: &str = "Publish it";

/// What was found.
pub(super) enum Found {
    /// It goes, and where nobody could say whether it may: the owner hears that.
    Goes(Vec<String>),
    /// He has to say, and what stands for it, for whoever called.
    Ask(String),
    /// Nobody has judged it yet: asked again at the next pass.
    Later(&'static str),
}

/// Where something stands, and what it says.
type Part = (String, String);

/// All that `commit` would make public on `main`, each part with where it stands: its messages, its paths, and the lines it adds. Then
/// the files that are no text, which nobody can read here, and all they hold as git prints it.
fn parts(
    p: &Place,
    main: &str,
    commit: &str,
    title: &str,
) -> Result<(Vec<Part>, Vec<String>, String)> {
    let range = format!("{main}..{commit}");
    let of = |args: &[&str]| p.git_ok(&p.repo, args);
    let mut all = vec![("its title".to_string(), title.to_string())];
    all.push(("its messages".into(), of(&["log", "--format=%B", &range])?));
    // Each commit's own lines: main keeps every one, also what a later one takes out again, and what a merge has of its own.
    let diff = |how: &str| {
        of(&[
            "-c",
            "core.quotePath=false",
            "log",
            "--format=",
            how,
            "--cc",
            "-U0",
            "--no-color",
            "--no-ext-diff",
            "--no-renames",
            &range,
        ])
    };
    let (lines, unread) = added(&diff("-p")?);
    all.extend(lines);
    let raw = match unread.is_empty() {
        true => String::new(),
        false => diff("--text")?,
    };
    Ok((all, unread, raw))
}

/// The paths of `diff`, and the lines it adds under each. A merge's lines begin with a sign for each parent, and are its own where all
/// of them say so. Then the files of which git shows no lines, since they are no text.
fn added(diff: &str) -> (Vec<Part>, Vec<String>) {
    let (mut all, mut unread): (Vec<Part>, _) = (vec![], vec![]);
    let (mut file, mut signs) = (String::new(), 0);
    for line in diff.lines() {
        let ats = line.bytes().take_while(|b| *b == b'@').count();
        if line.starts_with("diff --") {
            signs = 0;
            // `diff --git a/<path> b/<path>`, or `diff --cc <path>` of a merge.
            let both = line.strip_prefix("diff --git ");
            let one = both.and_then(|b| b.get(b.len() / 2 + 3..));
            file = (one.or(line.strip_prefix("diff --cc ")).unwrap_or(line)).to_string();
        } else if signs == 0 && line.starts_with("Binary files ") {
            if !line.ends_with(" and /dev/null differ") {
                all.push((file.clone(), file.clone()));
                unread.push(file.clone());
            }
        } else if ats > 1 {
            signs = ats - 1;
        } else if let (0, Some(f)) = (signs, line.strip_prefix("+++ b/")) {
            file = f.to_string();
            all.push((file.clone(), file.clone()));
        } else if let (1.., Some(new)) = (signs, line.strip_prefix(&"+".repeat(signs))) {
            match all.last_mut().filter(|(at, _)| *at == file) {
                Some((_, text)) => {
                    text.push('\n');
                    text.push_str(new);
                }
                None => all.push((file.clone(), new.to_string())),
            }
        }
    }
    (all, unread)
}

/// How long `s` is as Jev is shown it: a sign of its own may take six.
fn shown(s: &str) -> usize {
    serde_json::to_string(s).map_or(0, |j| j.len() - 2)
}

/// `text` in pieces of at most [`PIECE`], nothing of it left out.
fn cut(text: &str) -> Vec<String> {
    let (mut all, mut size) = (vec![String::new()], 0);
    for c in text.chars() {
        let n = shown(c.encode_utf8(&mut [0; 4]));
        if size + n > PIECE / 2 {
            all.push(String::new());
            size = 0;
        }
        size += n;
        all.last_mut().unwrap_or(&mut String::new()).push(c);
    }
    all
}

/// Parts together in one question as long as they fit.
fn questions(parts: Vec<(String, String)>) -> Vec<PrivateInput> {
    let mut all: Vec<Vec<PrivatePart>> = vec![];
    let mut size = PIECE;
    for (of, text) in parts {
        let n = shown(&of) + shown(&text) + 20;
        if size + n > PIECE {
            all.push(vec![]);
            size = 0;
        }
        size += n;
        all.last_mut()
            .unwrap_or(&mut vec![])
            .push(PrivatePart { of, text });
    }
    let asked = |leaving| PrivateInput {
        goes_as: "a change to the program's own public source code".into(),
        leaving,
        names: vec![],
    };
    all.into_iter().map(asked).collect()
}

impl Core {
    /// Whether the commit of `l` may be public as it would stand on `main`. What was cleared before is looked at for secrets alone.
    pub(super) async fn landing_public(&self, p: &Place, main: &str, l: &Landing) -> Result<Found> {
        let (commit, title) = (&l.commit, &l.title);
        let (place, m, c, t) = (
            p.clone(),
            main.to_string(),
            commit.to_string(),
            title.to_string(),
        );
        let scrubber = self.tools.scrubber.clone();
        let (parts, unread) = blocking(move || {
            let (parts, unread, raw) = parts(&place, &m, &c, &t)?;
            if let Some((at, _)) = parts.iter().find(|(_, t)| scrubber.scrub(t).1 > 0) {
                // The place is a path of the branch's own, and was looked at with the rest.
                let at = scrubber.scrub(at).0;
                bail!("it holds a secret of the vault's, in {at}: take it out of every commit, and change that secret");
            }
            ensure!(
                scrubber.scrub(&raw).1 == 0,
                "a file in it that is no text holds a secret of the vault's: take it out of every commit, and change that secret"
            );
            let cuts = |(at, text): (String, String)| cut(&text).into_iter().map(move |t| (at.clone(), t));
            let parts = parts.into_iter().flat_map(cuts).collect();
            Ok((parts, unread))
        })
        .await?;
        let mut unsure: Vec<String> = (unread.iter())
            .map(|f| format!("{f} (no text, so nobody read it)"))
            .collect();
        if l.cleared.as_ref() == Some(commit) {
            unsure.extend(l.unsure.iter().cloned());
            return Ok(Found::Goes(once(unsure)));
        }
        let judge = &self.runner.judge;
        let basis = match judge.private_basis() {
            Ok(b) => b,
            Err(Silent::Off | Silent::NoKey) => {
                bail!("nobody can judge whether it may be public: Jev is turned off or has no key")
            }
            Err(why) => return Ok(Found::Later(why.words())),
        };
        // All of it is asked about before he is: his yes lets the whole commit go.
        let mut private = vec![];
        for some in questions(parts).chunks(AT_ONCE) {
            let asked = some
                .iter()
                .map(|i| judge.judge_private(&basis, commit, i.clone()));
            for (i, said) in some.iter().zip(futures_util::future::join_all(asked).await) {
                let at = || once(i.leaving.iter().map(|l| l.of.clone()).collect());
                match said {
                    Ok(Said::Clear) => {}
                    Ok(Said::Unsure) => unsure.extend(at()),
                    Ok(Said::Private(kind)) => {
                        private.push(format!("{} ({kind})", at().join(", ")));
                    }
                    Err(why) => return Ok(Found::Later(why.words())),
                }
            }
        }
        let unsure = once(unsure);
        if private.is_empty() {
            return Ok(Found::Goes(unsure));
        }
        let asks = asks(commit, title, &once(private), &unsure);
        // Kept for the landing that his yes brings (`agreed`).
        super::book::of(&self.store, &l.call, |l| l.unsure = unsure)?;
        Ok(Found::Ask(asks))
    }
}

/// Each of `all` once.
fn once(mut all: Vec<String>) -> Vec<String> {
    all.sort();
    all.dedup();
    all
}

/// What the owner hears of `unsure` once it is public.
pub(super) fn told(unsure: &[String]) -> String {
    let more = match unsure.len().saturating_sub(NAMED) {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    match unsure {
        [] => String::new(),
        some => format!(
            " It is public now, and nobody could say whether these may be: {}{more}. Say so and it is taken out again; the history keeps it.",
            some[..some.len().min(NAMED)].join(", ")
        ),
    }
}

/// The files of `unsure` that his question is to name: the first few, each without its directory.
fn names(unsure: &[String]) -> Vec<&str> {
    let name = |f| {
        let path = str::split(f, " (").next().unwrap_or(f);
        path.rsplit('/').next().unwrap_or(path)
    };
    unsure
        .iter()
        .take(NAMED)
        .map(|f| name(f.as_str()))
        .collect()
}

/// The first of them that `question` does not name.
fn untold<'a>(question: &str, unsure: &'a [String]) -> Option<&'a str> {
    (names(unsure).into_iter()).find(|f| !question.contains(f))
}

/// What whoever called does about the findings in `private`, and what else he is to hear before he says yes to all of it.
fn asks(commit: &str, title: &str, private: &[String], unsure: &[String]) -> String {
    let too = match unsure {
        [] => String::new(),
        some => format!(
            " The question names as well where nobody could say: {}.",
            names(some).join(", ")
        ),
    };
    format!(
        "main is public, and Jev found something that may be private in it, in {}. Take out what is, in every commit. \
         If all of it is harmless, ask the owner with {}, quoting each such line to him, since his yes lets the whole commit go.{too} \
         The question names {} (\"{title}\"), its first answer is \"{PUBLISH}\" and its default is not that one. After his yes, land the \
         same commit with `agreed` set to that question's id",
        private.join("; "),
        ask::OWNER_ASK,
        short(commit),
    )
}

/// The commit that his yes to the question `id` was for, by its first twelve characters: under `title`, which is public too. And where
/// nobody could say of it, which that question told him.
pub(super) fn agreed(tc: &TurnCtx<'_>, id: &str, title: &str) -> Result<(String, Vec<String>)> {
    let a = tc
        .kernel
        .action(id)?
        .filter(|a| a.tool == ask::OWNER_ASK && a.session_id == tc.session_id);
    let asked = a.as_ref().and_then(ask::input_of);
    let (Some(a), Some(asked)) = (a, asked) else {
        bail!("`agreed` names no question of yours to the owner");
    };
    let yes = ask::chosen(tc.store, &a.correlation_id)?
        .and_then(|i| ask::choices_in(&a).into_iter().nth(i));
    ensure!(
        yes.as_deref() == Some(PUBLISH),
        "he did not answer that question with \"{PUBLISH}\""
    );
    ensure!(
        super::tool::unquoted(&asked.question).contains(title),
        "that question does not name the title \"{title}\""
    );
    let hex = |w: &&str| w.len() == 12 && w.bytes().all(|b| b.is_ascii_hexdigit());
    let named = asked
        .question
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find(hex);
    let Some(named) = named else {
        bail!("that question names no commit");
    };
    let asked_of =
        (super::book::read(tc.store)?.into_iter().rev()).find(|l| l.commit.starts_with(named));
    let unsure = asked_of.map_or(vec![], |l| l.unsure);
    if let Some(f) = untold(&asked.question, &unsure) {
        bail!("that question does not tell him that nobody could say whether {f} may be public: ask him again with that in it");
    }
    Ok((named.to_string(), unsure))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_merge_has_of_its_own_is_read_too() {
        let diff = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1,2 @@\n-old\n+new\n+++ b/no path\n\n\
                    diff --cc a.txt\n--- a/a.txt\n+++ b/a.txt\n@@@ -1,2 -1,2 +1,3 @@@\n+ mine\n +theirs\n++both\n\
                    diff --git a/a b.png b/a b.png\nBinary files /dev/null and b/a b.png differ\n\
                    diff --git a/old.png b/old.png\nBinary files a/old.png and /dev/null differ\n\
                    diff --cc c.png\nBinary files differ\n";
        let of = |p: &str, t: &str| (p.to_string(), t.to_string());
        let want = [
            of("a.txt", "a.txt\nnew\n++ b/no path"),
            of("a.txt", "a.txt\nboth"),
            of("a b.png", "a b.png"),
            of("c.png", "c.png"),
        ];
        let unread = vec!["a b.png".to_string(), "c.png".into()];
        assert_eq!(added(diff), (want.to_vec(), unread));
    }

    #[test]
    fn his_question_names_where_nobody_could_say() {
        let unsure =
            ["docs/log.txt", "art/chart.png (no text, so nobody read it)"].map(String::from);
        assert_eq!(names(&unsure), ["log.txt", "chart.png"]);
        assert_eq!(untold("Make log.txt public?", &unsure), Some("chart.png"));
        assert_eq!(untold("log.txt and chart.png: public?", &unsure), None);
        assert!(asks("0123456789abcdef", "Trim", &[], &unsure)
            .contains("could say: log.txt, chart.png."));
    }

    #[test]
    fn a_long_text_is_asked_about_whole_in_pieces_that_fit() {
        let long = "ü\u{1}".repeat(PIECE);
        let parts = vec![("a".to_string(), "x".into()), ("b".into(), "y".into())];
        assert_eq!(questions(parts).len(), 1, "small parts share a question");
        let pieces = cut(&long);
        assert_eq!(pieces.concat(), long);
        let all = questions(
            pieces
                .into_iter()
                .map(|t| ("a/long/path.rs".to_string(), t))
                .collect(),
        );
        for q in all {
            let n: usize = q.leaving.iter().map(PrivatePart::json_len).sum();
            assert!(n <= PRIVATE_PIECE, "{n}");
        }
    }
}
