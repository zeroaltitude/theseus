//! The components of a message's buttons, made in one place for a create and an edit alike. A child of `courier`,
//! apart from it for the shape budget's file ceiling.

use twilight_model::channel::message::component::Component;

use crate::render::Buttons;
use crate::runtime::{asked_controls, confirm_buttons, consent};

/// What `buttons` puts under a message; nothing for one whose components are left alone, taken away or V2.
pub(super) fn of(buttons: &Buttons) -> Vec<Component> {
    match buttons {
        Buttons::Confirm(corr) => confirm_buttons(corr),
        Buttons::GoOn(corr, task) => crate::runtime::pursuit_press::go_on_buttons(corr, *task),
        Buttons::Decline(corr) => crate::runtime::decline_buttons(corr),
        Buttons::KeepForm(corr) => crate::runtime::keep_form::buttons(corr),
        Buttons::Ask(corr, choices) => crate::runtime::ask_buttons(corr, choices),
        Buttons::Card(corr, choices) => crate::runtime::card_buttons(corr, choices),
        Buttons::ConfirmGrant(corr, o) => crate::runtime::grant::grant_buttons(corr, o),
        Buttons::Accept(corr) => crate::runtime::accept_buttons(corr),
        Buttons::ShouldHaveAsked(options) => asked_controls(options),
        Buttons::JevLabel(j, labels) => crate::runtime::jev_buttons(j, *labels),
        Buttons::Reminder(wake) => crate::runtime::remind_buttons(wake),
        Buttons::Horizon(wake, answers) => crate::runtime::horizon_buttons(wake, answers),
        Buttons::OntoUndo(write) => crate::runtime::onto_buttons(write),
        Buttons::Told(post) => crate::runtime::told_buttons(post),
        Buttons::Pursuit(id, shown) => crate::runtime::pursuit_press::buttons(id, shown),
        Buttons::FailedTask(id, usd) => crate::runtime::failed_task::buttons(id, *usd),
        Buttons::PersonaSoul(key) => crate::runtime::persona_soul::buttons(key),
        Buttons::McpSignIn(server) => crate::runtime::mcp_sign_in::buttons(server),
        Buttons::Proposal(p) => crate::runtime::proposal_press::buttons(p),
        Buttons::Consent(kind) => consent::card_buttons(kind),
        Buttons::SelfNote(items) => crate::runtime::self_note::buttons(items),
        Buttons::SelfResume => crate::runtime::self_note::resume_buttons(),
        Buttons::ContentRemove(s, f) => crate::runtime::content::buttons(s, f),
        Buttons::Defcon(ms) => crate::runtime::defcon::buttons(*ms),
        Buttons::Again(q) => crate::runtime::again_buttons(q),
        Buttons::Standing(mode, id, wide) => crate::runtime::capture_buttons(mode, id, *wide),
        Buttons::CardQuestion(ask, id) => crate::runtime::card_question::buttons(ask, id),
        Buttons::Plan(id, asks) => crate::runtime::plan_buttons(id, asks),
        Buttons::Sources(session, srcs, offer) => {
            crate::runtime::source_buttons(session, srcs, offer.as_deref())
        }
        Buttons::Fold(f) => crate::runtime::fold::buttons(f),
        Buttons::FoldNote(p, open) => crate::runtime::fold::note_buttons(p, *open),
        Buttons::Clear | Buttons::Keep | Buttons::V2 => vec![],
    }
}
