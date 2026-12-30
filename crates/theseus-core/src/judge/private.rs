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

/// The question as it is asked: a verdict rests on its very text and on the version of Jev, and one given on another is none.
#[derive(Clone, Default)]
pub struct Basis {
    pack: Option<std::sync::Arc<theseus_judge::Pack>>,
    pub words: String,
}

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

    /// The question as it is asked now, for all the pieces of one text.
    pub(crate) fn private_basis(&self) -> Result<Basis, Silent> {
        #[cfg(test)]
        if self.private_stand_in().is_some() {
            return Ok(Basis::default());
        }
        let pack = self.pack_asked(PACK, "")?;
        Ok(Basis {
            words: format!("{} {}", pack.sha256, theseus_judge::price::JEV_MODEL),
            pack: Some(pack),
        })
    }

    /// Whether `input` reveals something private, by `basis`, asked for the item or the change `node`.
    pub(crate) async fn judge_private(
        &self,
        basis: &Basis,
        node: &str,
        input: PrivateInput,
    ) -> Result<Said, Silent> {
        #[cfg(test)]
        if let Some(judge) = self.private_stand_in() {
            return judge(&input);
        }
        let pack = basis.pack.clone().ok_or(Silent::Off)?;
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
