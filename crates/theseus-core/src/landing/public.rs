//! Main is public. Before a landing is pushed, the values of the vault are looked for in it, and Jev is asked one question of all that
//! would be new there: does it tell strangers something private? A yes of his goes to the owner. "Not sure" is no finding. Names are
//! the gate's to find (`scripts/scrub-added.sh`).

use anyhow::{bail, ensure, Result};
use theseus_judge::builders::{PrivateInput, PrivatePart, PRIVATE_PIECE};

use super::{blocking, short, Place};
use crate::ask;
use crate::judge::private::{Said, Silent};
use crate::rpc::Core;
use crate::toolrun::TurnCtx;

/// The most of one question, as it is shown to Jev, with room for where each part of it stands.
const PIECE: usize = PRIVATE_PIECE - 500;
/// How many pieces are asked about at once.
const AT_ONCE: usize = 8;
/// The answer by which he lets a finding go out.
const PUBLISH: &str = "Publish it";

/// What was found.
pub(super) enum Found {
    Nothing,
    /// He has to say, and what stands for it, for whoever called.
    Ask(String),
    /// Nobody has judged it yet: asked again at the next pass.
    Later(&'static str),
}

/// All that `commit` would make public on `main`, each part with where it stands: its messages, its paths, and the lines it adds.
fn parts(p: &Place, main: &str, commit: &str, title: &str) -> Result<Vec<(String, String)>> {
    let range = format!("{main}..{commit}");
    let of = |args: &[&str]| p.git_ok(&p.repo, args);
    let mut all = vec![("its title".to_string(), title.to_string())];
    all.push(("its messages".into(), of(&["log", "--format=%B", &range])?));
    // Each commit's own lines: main keeps every one, also what a later one takes out again.
    let diff = of(&[
        "-c",
        "core.quotePath=false",
        "log",
        "--format=",
        "-p",
        "-U0",
        "--no-color",
        "--no-ext-diff",
        "--no-renames",
        &range,
    ])?;
    let mut file = String::new();
    for line in diff.lines() {
        if let Some(f) = line.strip_prefix("+++ b/") {
            file = f.to_string();
            all.push((file.clone(), file.clone()));
        } else if let Some(new) = line.strip_prefix('+').filter(|_| !line.starts_with("+++ ")) {
            match all.last_mut().filter(|(at, _)| *at == file) {
                Some((_, text)) => {
                    text.push('\n');
                    text.push_str(new);
                }
                None => all.push((file.clone(), new.to_string())),
            }
        }
    }
    Ok(all
        .into_iter()
        .flat_map(|(at, text)| cut(&text).into_iter().map(move |t| (at.clone(), t)))
        .collect())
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
    /// Whether `commit` may be public as it would stand on `main`.
    pub(super) async fn landing_public(
        &self,
        p: &Place,
        main: &str,
        commit: &str,
        title: &str,
    ) -> Result<Found> {
        let (place, m, c, t) = (
            p.clone(),
            main.to_string(),
            commit.to_string(),
            title.to_string(),
        );
        let scrubber = self.tools.scrubber.clone();
        let parts = blocking(move || {
            let parts = parts(&place, &m, &c, &t)?;
            if let Some((at, _)) = parts.iter().find(|(_, t)| scrubber.scrub(t).1 > 0) {
                // The place is a path of the branch's own, and was looked at with the rest.
                let at = scrubber.scrub(at).0;
                bail!("it holds a secret of the vault's, in {at}: take it out of every commit, and change that secret");
            }
            Ok(parts)
        })
        .await?;
        let judge = &self.runner.judge;
        let basis = match judge.private_basis() {
            Ok(b) => b,
            Err(Silent::Off | Silent::NoKey) => {
                bail!("nobody can judge whether it may be public: Jev is turned off or has no key")
            }
            Err(why) => return Ok(Found::Later(why.words())),
        };
        for some in questions(parts).chunks(AT_ONCE) {
            let asked = some
                .iter()
                .map(|i| judge.judge_private(&basis, commit, i.clone()));
            for (i, said) in some.iter().zip(futures_util::future::join_all(asked).await) {
                match said {
                    Ok(Said::Clear | Said::Unsure) => {}
                    Ok(Said::Private(kind)) => {
                        let mut at: Vec<&str> = i.leaving.iter().map(|l| l.of.as_str()).collect();
                        at.dedup();
                        return Ok(Found::Ask(asks(commit, title, &kind, &at.join(", "))));
                    }
                    Err(why) => return Ok(Found::Later(why.words())),
                }
            }
        }
        Ok(Found::Nothing)
    }
}

/// What whoever called does about a finding.
fn asks(commit: &str, title: &str, kind: &str, at: &str) -> String {
    format!(
        "main is public, and Jev found something that may be private in it ({kind}), in {at}. Take it out if it is, in every commit. \
         If it is harmless, ask the owner with {}, quoting the line to him: the question names {} (\"{title}\"), its first answer is \
         \"{PUBLISH}\" and its default is not that one. After his yes, land the same commit with `agreed` set to that question's id",
        ask::OWNER_ASK,
        short(commit),
    )
}

/// The commit that his yes to the question `id` was for, by its first twelve characters.
pub(super) fn agreed(tc: &TurnCtx<'_>, id: &str) -> Result<String> {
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
    let hex = |w: &&str| w.len() == 12 && w.bytes().all(|b| b.is_ascii_hexdigit());
    let named = asked
        .question
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find(hex);
    named
        .map(str::to_string)
        .ok_or_else(|| anyhow::anyhow!("that question names no commit"))
}

#[cfg(test)]
mod tests {
    use super::*;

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
