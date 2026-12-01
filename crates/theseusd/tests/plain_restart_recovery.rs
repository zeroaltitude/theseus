//! A supervisor must refuse ambiguous recovery in the selected state directory,
//! not activate staged settings or roll them back on a plain restart.
mod common;

use common::Served;
use serde_json::json;
use std::time::{Duration, Instant};
use theseus_core::config_change::restart::{marker_path, CHANGE_ENV};

fn refused(stage: &str, why: &str) {
    let mut daemon = Served::spawn_with(
        |root| {
            let marker = marker_path(&root.join("state"));
            let dir = marker.parent().unwrap();
            std::fs::create_dir_all(dir).unwrap();
            let copy = dir.join("previous-0001.toml");
            let before = "# reviewed\n";
            std::fs::write(&copy, before).unwrap();
            let sha = theseus_core::config_copy::sha256(before);
            let record = json!({
                "id":"act_restart", "file":root.join("config.toml"), "previous":copy,
                "previous_sha256":sha, "digest_before":sha, "digest_after":sha,
                "paths":[], "session_id":"ses_example", "approved_by":"cli", "via":"cli",
                "requested_ms":1, "stage":stage, "restart_only":true
            });
            std::fs::write(
                marker,
                if stage == "corrupt" {
                    "{".into()
                } else {
                    record.to_string()
                },
            )
            .unwrap();
        },
        |_| {},
        |cmd| {
            cmd.env_remove(CHANGE_ENV);
        },
    );
    let deadline = Instant::now() + Duration::from_secs(25);
    let status = loop {
        if let Some(status) = daemon.daemon.try_wait() {
            break status;
        }
        assert!(
            Instant::now() < deadline,
            "daemon did not refuse: {}",
            daemon.log()
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(!status.success());
    assert!(daemon.log().contains(why), "{}", daemon.log());
    assert!(!daemon.path("sock").exists());
    assert!(marker_path(&daemon.path("state")).exists());
    assert_ne!(
        std::fs::read_to_string(daemon.path("config.toml")).unwrap(),
        "# reviewed\n"
    );
}

#[test]
fn a_second_start_does_not_activate_a_staged_file_after_a_plain_restart_died() {
    refused("started", "plain restart never confirmed");
}

#[test]
fn an_unreadable_receipt_is_not_a_normal_start() {
    refused("corrupt", "cannot read the pending restart record");
}
