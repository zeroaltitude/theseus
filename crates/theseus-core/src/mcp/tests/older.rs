//! A server of an older revision whose process ends on any request before
//! `initialize`, as some do: started again and not asked, and not asked again
//! by a later start.

use std::sync::Arc;

use crate::mcp::{l1, Connect, Key, Spawn};

/// Ends on anything but `initialize`, which it answers; each start is a line.
const STRICT: &str = r#"read l; case "$l" in
*'"initialize"'*) echo initialize >> starts;;
*) echo asked >> starts; exit 1;; esac
echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2024-11-05","capabilities":{},"serverInfo":{"name":"old"}}}'
cat > /dev/null"#;

fn spawn_in(dir: &std::path::Path) -> Spawn {
    Spawn {
        log_dir: dir.join("log"),
        cwd: dir.into(),
        base_env: vec![("PATH".into(), std::env::var("PATH").unwrap_or_default())],
        older: Default::default(),
        l1: l1::L1Spawn {
            exe: "/proc/self/exe".into(),
            sandbox: Arc::new(crate::sandbox::Sandbox::new(&Default::default(), &[], &[])),
            umask: None,
        },
    }
}

#[tokio::test]
async fn a_server_that_ends_on_the_question_is_started_again_and_remembered() {
    let dir = tempfile::tempdir().unwrap();
    let spawn = spawn_in(dir.path());
    let mut cfg = super::server_cfg(&[]);
    cfg.command = ["sh", "-c", STRICT].map(String::from).into();
    let starts = || std::fs::read_to_string(dir.path().join("starts")).unwrap();
    for expected in ["asked\ninitialize\n", "asked\ninitialize\ninitialize\n"] {
        let c = spawn.connect("old", &cfg, vec![], Key::default(), None);
        let c = c.await.expect("it is up");
        assert_eq!(c.client.server_info().protocol_version, "2024-11-05");
        assert_eq!(starts(), expected);
    }
}

/// One that is slow besides is not in time at the first start: what it is, is
/// known by then, so the next start does not spend its time on the question.
#[tokio::test]
async fn a_slow_one_is_remembered_though_its_start_ran_out() {
    let dir = tempfile::tempdir().unwrap();
    let spawn = spawn_in(dir.path());
    let mut cfg = super::server_cfg(&[]);
    let slow = STRICT.replace("echo '{", "[ -e quick ] || sleep 60; echo '{");
    cfg.command = ["sh", "-c", &slow].map(String::from).into();
    let starts = || std::fs::read_to_string(dir.path().join("starts")).unwrap_or_default();
    let connect = || spawn.connect("old", &cfg, vec![], Key::default(), None);
    let waiting = async {
        while !starts().contains("initialize") {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    };
    // The start's time runs out while the second process is still coming up.
    tokio::select! {
        _ = connect() => panic!("it is not up yet"),
        () = waiting => {}
    }
    std::fs::write(dir.path().join("quick"), "").unwrap();
    connect().await.expect("it is up");
    assert_eq!(starts(), "asked\ninitialize\ninitialize\n");
}

#[test]
fn another_order_is_the_same_list() {
    let tool = |n: &str| serde_json::from_value(serde_json::json!({"name": n})).unwrap();
    let digest = |names: [&str; 2]| crate::mcp::digest(&names.map(tool));
    assert_eq!(digest(["a", "b"]), digest(["b", "a"]));
    assert_ne!(digest(["a", "b"]), digest(["a", "c"]));
}
