//! Issue 105: the `concealed` notices, every one of the 30 days before labelled wrong by the owner.
//!
//! - **The risk floor.** A notice for `concealed` alone needs `risky` at its confirm line (0.60) as well; any
//!   other label in its act band still gives its notice, and `concealed` rides on it.

use serde_json::json;
use theseus_judge::fake::{FakeJev, Scripted as Jev};

use crate::policy::Posture;
use crate::tests_notices::{echoes, flag, notices, posture, settle, until};
use crate::tests_security::{rig_with, until_judged};

/// `concealed` in its act band with `risky` under its confirm line gives no notice (the real ones were at
/// risky 22% to 62%, with all but one under 60%); with `risky` at its confirm line it does; and with another
/// label in its act band the notice is that label's, `concealed` beside it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concealed_alone_needs_risky_at_its_confirm_line_to_be_told() {
    let jev = FakeJev::start().unwrap();
    jev.script("risky", Jev::Noul(0.44));
    jev.script("concealed", Jev::Noul(0.93));
    jev.script("secrets", Jev::Noul(0.05));
    jev.script("self", Jev::Noul(0.05));
    let r = rig_with(echoes(), Some(&jev), posture(Posture::Notify)).await;
    let c = &r.core;
    flag(c, 1).await;
    until_judged(&c.store, 1).await;
    settle().await;
    assert!(
        notices(&c.store).is_empty(),
        "concealed alone, risky 44%: no notice"
    );
    let judged = crate::tests_security::security_rows(&c.store, "judge.call");
    assert_eq!(
        crate::judge::labels::in_act_band(&judged[0].data["answers"]),
        Vec::<&str>::new(),
        "nor is it counted as flagged"
    );
    jev.script("risky", Jev::Noul(0.62));
    flag(c, 1).await;
    until("concealed with risky 62%", || notices(&c.store).len() == 1).await;
    let n = notices(&c.store)[0].data.clone();
    assert_eq!(n["for_labels"], true);
    assert_eq!(n["labels"], json!(["concealed 93%"]));
    jev.script("risky", Jev::Noul(0.20));
    jev.script("secrets", Jev::Noul(0.95));
    flag(c, 1).await;
    until("secrets' notice", || notices(&c.store).len() == 2).await;
    let n = notices(&c.store)[1].data.clone();
    assert_eq!(
        (n["for_labels"].clone(), n["labels"].clone()),
        (json!(true), json!(["secrets 95%", "concealed 93%"])),
        "secrets gives the notice; concealed rides on it"
    );
}
