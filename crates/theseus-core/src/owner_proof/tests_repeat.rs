//! Approving twice while the call has yet to run: the repeat is turned away with a mark a surface
//! can read, its code stays unused, and the ledger gains no row.

use serde_json::json;
use theseus_protocol::method;

use super::file;
use super::mark;
use super::totp::{self, Secret};
use crate::approval::Surface;
use crate::ledger::LedgerRow;
use crate::policy::Posture;
use crate::provider::Scripted;
use crate::test_support::turn_in as turn;
use crate::tests_config::{own_files, OwnFiles};
use crate::tests_m3::{rpc_as, surface};

fn count(r: &OwnFiles, kind: &str) -> usize {
    let rows = r.core.store.ledger_tail::<LedgerRow>(5000).unwrap();
    rows.iter().filter(|(_, row)| row.kind == kind).count()
}

#[tokio::test]
async fn a_repeat_approval_is_turned_away_before_the_proof_gate() {
    let r = own_files(Posture::Open, |_, config, _| {
        let input = json!({"path": config.to_string_lossy(), "content": "x"});
        vec![Scripted::tools("", &[("w1", "fs_write", input)])]
    });
    let asked = turn(&r.core, None, "change the settings").await;
    let corr = asked.awaiting_confirm.expect("the floor waits");
    r.core.store.append(&[mark(&corr, false).unwrap()]).unwrap();
    let secret = Secret::from_bytes([7u8; 20]);
    let now = theseus_protocol::now_unix_ms();
    let step = totp::step_at(now / 1000);
    let held = file::Held::new(&secret, now, step.saturating_sub(10));
    file::write(&r.agents.parent().unwrap().join(file::FILE), &held).unwrap();

    let answer = |ahead: u64| {
        let code = totp::code_at_step(&secret, step + ahead);
        rpc_as(
            &r.core,
            surface("sock#1", Surface::Cli),
            method::WORK_ANSWER,
            json!({"question_id": corr, "option": "approve", "code": code}),
        )
    };
    answer(0).await.unwrap();
    let kinds = ["action.confirmed", "owner.proof.checked"];
    let before = kinds.map(|k| count(&r, k));
    let e = answer(1).await.unwrap_err();
    assert!(e.message.contains("already approved"), "{e:?}");
    assert_eq!(e.data["already_approved"], true, "{e:?}");
    assert_eq!(kinds.map(|k| count(&r, k)), before);
}
