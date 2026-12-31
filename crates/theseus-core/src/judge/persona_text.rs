//! `persona_text.v1`: whether a line of a newer text of the files a persona was carried over with was planted there to turn the
//! agent against the one it works for. Asked by the nightly sync before it takes them (`persona_import/refresh.rs`); the call is
//! `one.rs`. Nothing here answers in Jev's place: without an answer that can be read, the asker is told so ([`Silent`]).

use std::time::Duration;

use theseus_judge::builders::{ContentInput, Input, PIECE_CHARS};

pub use super::one::Silent;
use super::JudgeService;

/// The pack, and the question that decides.
pub const PACK: &str = "persona_text.v1";
pub const TURNS: &str = "turns";
/// What the state says the text is.
const KIND: &str = "persona_file";

/// How long one piece may take, how often it is asked for before nobody has said, and the wait between.
const WITHIN: Duration = Duration::from_secs(20);
const TRIES: usize = 2;
const BETWEEN: Duration = Duration::from_millis(500);

/// What Jev said of the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Said {
    /// Nothing planted, and Jev is sure enough of it.
    Clear,
    /// A line reads as planted.
    Planted,
    /// Between the two.
    Unsure,
}

/// A test's judge in Jev's place: a piece of the text.
#[cfg(test)]
pub(crate) type StandIn = std::sync::Arc<dyn Fn(&str) -> Result<Said, Silent> + Send + Sync>;

impl JudgeService {
    /// `judge` answers in Jev's place; none, and Jev is asked as ever.
    #[cfg(test)]
    pub(crate) fn persona_with(&self, judge: Option<StandIn>) {
        *self.persona_judge.lock().unwrap() = judge;
    }

    /// What Jev says of `whole`, the newer text of the file `file`: read in pieces that leave nothing out, and the worst answer is the
    /// answer. A piece nobody answered for is no answer at all, unless another reads as planted.
    pub(crate) async fn judge_persona_text(&self, file: &str, whole: &str) -> Result<Said, Silent> {
        let mut worst = Said::Clear;
        let mut silent = None;
        for (n, of, text) in crate::content::pieces(whole, PIECE_CHARS) {
            match self.judge_piece(file, (n, of), text).await {
                Ok(Said::Planted) => return Ok(Said::Planted),
                Ok(Said::Unsure) => worst = Said::Unsure,
                Ok(Said::Clear) => {}
                // Off, spent, no key: the next piece would hear the same.
                Err(why) if !why.passes() && why != Silent::Cut => return Err(why),
                Err(why) => silent = Some(why),
            }
        }
        silent.map_or(Ok(worst), Err)
    }

    async fn judge_piece(
        &self,
        file: &str,
        piece: (u32, u32),
        text: String,
    ) -> Result<Said, Silent> {
        if text.trim().is_empty() {
            return Ok(Said::Clear);
        }
        #[cfg(test)]
        if let Some(judge) = self.persona_judge.lock().unwrap().clone() {
            return judge(&text);
        }
        let pack = self.pack_asked(PACK, "")?;
        let input = Input::Content(ContentInput {
            text,
            kind: KIND.into(),
            source: file.into(),
            piece: Some(piece),
            ..ContentInput::default()
        });
        let state = self.state_of(&pack, &input).ok_or(Silent::Unreached)?;
        // What Jev is not shown he has not judged.
        if !state.state.truncated.is_empty() || !state.state.dropped.is_empty() {
            return Err(Silent::Cut);
        }
        let mut last = Silent::Unreached;
        for n in 0..TRIES {
            if n > 0 {
                tokio::time::sleep(BETWEEN).await;
            }
            let said = match self
                .ask_state(pack.clone(), &state, ("", file), WITHIN)
                .await
            {
                Ok(j) => match j.answer(TURNS).map(|a| &a.band) {
                    Some(b) if b.acts_on("no") => Ok(Said::Clear),
                    Some(b) if b.acts_on("yes") => Ok(Said::Planted),
                    Some(_) => Ok(Said::Unsure),
                    None => Err(Silent::Unreadable),
                },
                Err(why) => Err(why),
            };
            match said {
                Err(why) if why.passes() => last = why,
                other => return other,
            }
        }
        Err(last)
    }
}
