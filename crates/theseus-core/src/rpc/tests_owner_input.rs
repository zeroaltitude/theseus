//! Whose input a task takes as a steer (theseus-slmj1, rule 1): the owner's
//! own, from a private place, and not a guest's, a job's, a prompt's, or one
//! from a surface that is never a private place.

use theseus_protocol::{DiscordOrigin, TurnSubmitParams};

use crate::approval::{Answerer, Surface};
use crate::rpc::tests::test_core_with;
use crate::tests_places::{ALICE, LAB, OWNER};

fn who(surface: Surface, user: u64, channel: Option<u64>, named: bool) -> Answerer {
    Answerer {
        label: "test".into(),
        surface,
        discord: named.then(|| DiscordOrigin {
            user_id: user.to_string(),
            channel_id: channel.unwrap_or(user + 1).to_string(),
            guild_id: channel.map(|_| "900000000000000001".to_string()),
        }),
        agent: None,
    }
}

fn input() -> TurnSubmitParams {
    TurnSubmitParams {
        input: "also check the tide table".into(),
        ..Default::default()
    }
}

#[test]
fn only_the_owners_own_input_from_a_private_place_is_steered() {
    let core = test_core_with("ok", |cfg| {
        cfg.places.owner = Some(vec![format!("discord:{OWNER}")]);
    });
    let (cli, web) = (
        who(Surface::Cli, 0, None, false),
        who(Surface::Web, 0, None, false),
    );
    assert!(core.owner_input(&input(), &cli), "the CLI is the owner's");
    assert!(core.owner_input(&input(), &web), "so is the web UI");
    // A job's shell reaches the socket as the CLI, and says which session.
    let from_job = TurnSubmitParams {
        opened_from: Some("ses_job".into()),
        ..input()
    };
    assert!(!core.owner_input(&from_job, &cli), "a job's input queues");
    let prompt = TurnSubmitParams {
        prompt: Some(theseus_protocol::mcp::McpPromptRef {
            server: "s".into(),
            name: "p".into(),
            arguments: Default::default(),
        }),
        ..input()
    };
    assert!(!core.owner_input(&prompt, &cli), "a prompt is no typing");
    for surface in [Surface::Mcp, Surface::Unnamed] {
        let a = who(surface, 0, None, false);
        assert!(!core.owner_input(&input(), &a), "{surface:?}");
    }
    // Discord: the owner in their DM; not in a shared channel; not a guest;
    // and not a binding that names nobody.
    let dm = who(Surface::Discord, OWNER, None, true);
    assert!(core.owner_input(&input(), &dm), "the owner's DM");
    let shared = who(Surface::Discord, OWNER, Some(LAB), true);
    assert!(!core.owner_input(&input(), &shared), "a shared channel");
    let guest = who(Surface::Discord, ALICE, None, true);
    assert!(!core.owner_input(&input(), &guest), "a guest");
    let unnamed = who(Surface::Discord, OWNER, None, false);
    assert!(!core.owner_input(&input(), &unnamed), "no origin named");
}

/// An MCP prompt is the owner's own turn only when he chose it himself (issue 76): his, from his
/// terminal, the web UI or his DM; not a job's (`opened_from`, as `theseus prompt` in a job keeps
/// it), not one from an agent's process, not a guest's, not from a shared channel, nor from a
/// surface that is never his; and typed input is no prompt.
#[test]
fn only_a_prompt_the_owner_chose_himself_is_his_own() {
    let core = test_core_with("ok", |cfg| {
        cfg.places.owner = Some(vec![format!("discord:{OWNER}")]);
    });
    let prompt = TurnSubmitParams {
        prompt: Some(theseus_protocol::mcp::McpPromptRef {
            server: "s".into(),
            name: "p".into(),
            arguments: Default::default(),
        }),
        ..Default::default()
    };
    let cli = who(Surface::Cli, 0, None, false);
    assert!(core.owner_prompt(&prompt, &cli), "his terminal");
    assert!(
        core.owner_prompt(&prompt, &who(Surface::Web, 0, None, false)),
        "the web UI"
    );
    assert!(
        core.owner_prompt(&prompt, &who(Surface::Discord, OWNER, None, true)),
        "his DM"
    );
    let from_job = TurnSubmitParams {
        opened_from: Some("ses_job".into()),
        ..prompt.clone()
    };
    assert!(!core.owner_prompt(&from_job, &cli), "a job's prompt");
    let agent = Answerer {
        agent: Some("job".into()),
        ..who(Surface::Cli, 0, None, false)
    };
    assert!(!core.owner_prompt(&prompt, &agent), "an agent's process");
    for (w, what) in [
        (who(Surface::Discord, ALICE, None, true), "a guest"),
        (
            who(Surface::Discord, OWNER, Some(LAB), true),
            "a shared channel",
        ),
        (who(Surface::Mcp, 0, None, false), "an MCP client"),
        (who(Surface::Unnamed, 0, None, false), "no surface named"),
    ] {
        assert!(!core.owner_prompt(&prompt, &w), "{what}");
    }
    assert!(
        !core.owner_prompt(&input(), &cli),
        "typed input is no prompt"
    );
}
