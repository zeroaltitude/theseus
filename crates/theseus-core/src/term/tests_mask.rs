//! A terminal's program under the light mask (2026-12-05): what the runtime's
//! `Sandbox::mask` names is covered in its view, typed commands included, and
//! the rest of the machine is as at L0.

use std::sync::Arc;

use serde_json::json;

use super::tests::{call, id_of, read_until};
use super::*;

const STORE: &str = "STORE-CANARY-41b7";
const TOKEN: &str = "TOKEN-CANARY-d20e";

/// A terminal registry under the mask of a sandbox whose floor is `floor`.
fn masked(floor: &[std::path::PathBuf]) -> Arc<Terms> {
    let path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into());
    let sandbox = Arc::new(crate::sandbox::Sandbox::new(
        &Default::default(),
        &[],
        floor,
    ));
    Arc::new(
        Terms::new(vec![("PATH".into(), path), ("HOME".into(), "/tmp".into())]).masked_by(sandbox),
    )
}

/// A terminal's program, and what it is typed, cannot read or list a path of
/// the floor, nor write one; a file beside it reads as at L0. The terminal's
/// working directory inside a hidden directory is the cover too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_terminals_program_sees_nothing_the_mask_hides() {
    let d = tempfile::tempdir().unwrap();
    let base = d.path().canonicalize().unwrap();
    let store = base.join("store");
    std::fs::create_dir(&store).unwrap();
    std::fs::write(store.join("secret"), STORE).unwrap();
    let token = base.join("token");
    std::fs::write(&token, TOKEN).unwrap();
    std::fs::write(base.join("open.txt"), "OPEN-TEXT").unwrap();
    let terms = masked(&[store.clone(), token.clone()]);
    let (o, _) = call(&terms, "s1", OPEN, json!({"argv": ["sh"]}), &base).await;
    let sh = id_of(&o);
    let typed = format!(
        "cat {t}; ls -A {s}; cat {s}/secret; echo x >> {t} || echo refused-$((2+3)); \
         cat {b}/open.txt; echo; echo the-$((1+1))-end\n",
        t = token.display(),
        s = store.display(),
        b = base.display(),
    );
    call(
        &terms,
        "s1",
        SEND,
        json!({"terminal": sh, "text": typed}),
        &base,
    )
    .await;
    // Each marker is computed by the shell, so the line it was typed in is not it.
    let screen = read_until(&terms, "s1", &sh, "the-2-end", &base).await;
    assert!(
        !screen.contains(STORE) && !screen.contains(TOKEN),
        "{screen}"
    );
    assert!(screen.contains("refused-5"), "{screen}");
    assert!(screen.contains("OPEN-TEXT"), "{screen}");
    assert_eq!(std::fs::read_to_string(&token).unwrap(), TOKEN);
    // Opened IN the hidden directory: it is the empty cover there.
    let (o, _) = call(
        &terms,
        "s1",
        OPEN,
        json!({"argv": ["sh", "-c", "ls -A; cat secret; echo in-store-done; sleep 30"], "cwd": store}),
        &base,
    )
    .await;
    let inside = id_of(&o);
    let screen = read_until(&terms, "s1", &inside, "in-store-done", &base).await;
    assert!(!screen.contains(STORE), "{screen}");
    terms.close_session("s1", BY_SESSION_END);
}

/// A Rex server's socket the settings name (issue 83) is out of every masked program's reach, as
/// Rex's and herdr's own directories are (`sandbox::multiplexers`): the runtime's mask covers the
/// socket's directory whole, so a shell command cannot type into the owner's panes around the Rex
/// tools, even through a server that starts after the program does (the directory does not exist
/// until the runtime makes it, and the socket is bound once the shell runs). Without the mask the
/// same command sees the socket, so the test is not empty.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_terminals_program_cannot_reach_a_rex_servers_socket() {
    let d = tempfile::tempdir().unwrap();
    let base = d.path().canonicalize().unwrap();
    // Not there yet: the runtime makes it, so the mask covers it before any server does.
    let sock = base.join("rex-lab").join("server.sock");
    let mut rex = crate::config::rex::RexConfig::default();
    rex.servers.insert(
        "lab".into(),
        crate::config::rex::RexServer {
            server: sock.display().to_string(),
            watch: true,
        },
    );
    let sandbox = Arc::new(crate::sandbox::Sandbox::new(&Default::default(), &[], &[]));
    crate::rex::hide_sockets(&rex, &sandbox);
    let hide = sandbox.mask().hide;
    assert!(hide.contains(&base.join("rex-lab")), "{hide:?}");
    let made = std::fs::metadata(base.join("rex-lab")).expect("the directory is made");
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&made.permissions()) & 0o777,
        0o700
    );
    for m in crate::sandbox::multiplexers() {
        assert!(hide.contains(&m), "{m:?}: {hide:?}");
    }
    let path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into());
    let env = vec![("PATH".into(), path), ("HOME".into(), "/tmp".into())];
    let probe = format!(
        "if test -S {s}; then echo reach-$((1+1)); else echo none-$((1+1)); fi\n",
        s = sock.display()
    );
    let mut server = None;
    for (terms, want) in [
        (
            Arc::new(Terms::new(env.clone()).masked_by(sandbox)),
            "none-2",
        ),
        (Arc::new(Terms::new(env)), "reach-2"),
    ] {
        let (o, _) = call(&terms, "s1", OPEN, json!({"argv": ["sh"]}), &base).await;
        let sh = id_of(&o);
        // The server starts after the masked shell did.
        if server.is_none() {
            server = Some(std::os::unix::net::UnixListener::bind(&sock).unwrap());
        }
        let typed = json!({"terminal": sh, "text": probe});
        call(&terms, "s1", SEND, typed, &base).await;
        let screen = read_until(&terms, "s1", &sh, want, &base).await;
        assert!(screen.contains(want), "{screen}");
        terms.close_session("s1", BY_SESSION_END);
    }
}
