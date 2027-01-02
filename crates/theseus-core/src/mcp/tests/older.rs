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

#[tokio::test]
async fn a_server_that_ends_on_the_question_is_started_again_and_remembered() {
    let dir = tempfile::tempdir().unwrap();
    let spawn = Spawn {
        log_dir: dir.path().join("log"),
        cwd: dir.path().into(),
        base_env: vec![("PATH".into(), std::env::var("PATH").unwrap_or_default())],
        older: Default::default(),
        l1: l1::L1Spawn {
            exe: "/proc/self/exe".into(),
            sandbox: Arc::new(crate::sandbox::Sandbox::new(&Default::default(), &[], &[])),
            umask: None,
        },
    };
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
