//! `private.v1`: whether a piece of text that is about to be public reveals something private about the owner, another person or an
//! organization. What is asked, in which pieces, and what becomes of the answer is `rsi/join/contribute/private.rs`; the call is
//! `one.rs`. Nothing here answers in Jev's place: without an answer that can be read, the asker is told so ([`Silent`]).

use std::time::Duration;

use theseus_judge::builders::{private_whole, Input, PrivateInput};
use theseus_judge::Judgment;

pub use super::one::Silent;
use super::JudgeService;

/// The pack, the question that decides, and the one that says what kind of thing it was.
pub const PACK: &str = "private.v1";
pub const REVEALS: &str = "reveals";
pub const KIND: &str = "kind";

/// How long one piece may take, how often it is asked for before nobody has said, and the wait between.
const WITHIN: Duration = Duration::from_secs(20);
const TRIES: usize = 2;
const BETWEEN: Duration = Duration::from_millis(500);

/// What Jev said of one piece.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    /// It reveals nothing private, and Jev is sure enough of it.
    Clear,
    /// It does; the kind, by its id in the pack.
    Private(String),
    /// Between the two.
    Unsure,
}

/// A test's judge in Jev's place.
#[cfg(test)]
pub(crate) type StandIn =
    std::sync::Arc<dyn Fn(&PrivateInput) -> Result<Said, Silent> + Send + Sync>;

impl JudgeService {
    #[cfg(test)]
    fn private_stand_in(&self) -> Option<StandIn> {
        self.private_judge.lock().unwrap().clone()
    }

    /// `judge` answers in Jev's place; none, and Jev is asked as ever.
    #[cfg(test)]
    pub(crate) fn private_with(&self, judge: Option<StandIn>) {
        *self.private_judge.lock().unwrap() = judge;
    }

    /// What a verdict of now rests on: the question's very text and the version of Jev that is asked. A verdict given on another is none.
    pub(crate) fn private_basis(&self) -> Result<String, Silent> {
        #[cfg(test)]
        if self.private_stand_in().is_some() {
            return Ok("a test's".into());
        }
        let pack = self.pack_asked(PACK, "")?;
        Ok(format!(
            "{} {}",
            pack.sha256,
            theseus_judge::price::JEV_MODEL
        ))
    }

    /// Whether `input` reveals something private, asked for the item or the change `node`.
    pub(crate) async fn judge_private(
        &self,
        node: &str,
        input: PrivateInput,
    ) -> Result<Said, Silent> {
        #[cfg(test)]
        if let Some(judge) = self.private_stand_in() {
            return judge(&input);
        }
        let pack = self.pack_asked(PACK, "")?;
        let input = Input::Private(input);
        let state = self.state_of(&pack, &input).ok_or(Silent::Unreached)?;
        let Input::Private(input) = &input else {
            return Err(Silent::Unreached);
        };
        // What Jev is not shown he has not judged.
        if !private_whole(input, &state) {
            return Err(Silent::Cut);
        }
        let mut last = Silent::Unreached;
        for n in 0..TRIES {
            if n > 0 {
                tokio::time::sleep(BETWEEN).await;
            }
            match self
                .ask_state(pack.clone(), &state, ("", node), WITHIN)
                .await
                .and_then(|j| said(&j))
            {
                Ok(said) => return Ok(said),
                Err(why) if why.passes() => last = why,
                Err(why) => return Err(why),
            }
        }
        Err(last)
    }
}

/// What `j` says. One that leaves the deciding question out says nothing.
fn said(j: &Judgment) -> Result<Said, Silent> {
    let reveals = j.answer(REVEALS).ok_or(Silent::Unreadable)?;
    if reveals.band.acts_false() {
        return Ok(Said::Clear);
    }
    if !reveals.band.acts_true() {
        return Ok(Said::Unsure);
    }
    let kind = j.answer(KIND).and_then(|a| a.ran());
    Ok(Said::Private(kind.unwrap_or("other").to_string()))
}
