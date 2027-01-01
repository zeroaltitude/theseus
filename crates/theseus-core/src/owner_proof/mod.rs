//! The owner's second proof (issue 22): a code from the owner's own
//! authenticator app, for the changes that matter most. Read
//! `docs/design/owner-proof.md` for the whole of it.
//!
//! **The point of it: neither the secret nor a code ever passes through a
//! turn.** The model never sees the secret, never sees a code, and cannot
//! supply one. That is why it is an app and not a code sent by mail:
//! Theseus can read the owner's mail.
//!
//! - [`totp`]: the code (RFC 6238), pure.
//! - [`file`]: the one file the secret and the counters live in, and the
//!   paths the floor holds for it.
//! - [`marks`]: a question marked as needing the proof, by the daemon's own code.
//! - [`proofs`]: enrolment, status, reset, and the check with its rate limit.
//! - [`footing`]: what an approved answer rested on, said on its settled card.
//! - [`windows`]: a good code covers the place it came from for a while, and
//!   the seam a question's answer is judged by (`Proofs::required_and_given`).
//! - [`press`]: a press with a fresh code on a card of a change, which stands for his signature.
//! - [`door`]: the one place that moves the project's main, and what it asks main's guard first.

pub mod door;
pub mod file;
pub mod footing;
pub mod marks;
pub mod press;
pub mod proofs;
pub mod totp;
pub mod windows;

pub use file::{floor_paths, FILE};
pub use footing::Footing;
pub use marks::{mark, marked};
pub use proofs::{EnrolError, Offer, Proofs, Refused, Status, MAX_WINDOW_HOURS};
pub use windows::{Answer, Proof};

#[cfg(test)]
pub(crate) mod stand_in;

#[cfg(test)]
mod tests_floor;

#[cfg(test)]
mod tests_door;

#[cfg(test)]
mod tests_answer;

#[cfg(test)]
mod tests_repeat;
