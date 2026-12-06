//! The authenticator's file and the gate: a call that is given it as a path
//! waits for the owner at every posture and is never one a self session may go
//! ahead with (`fails_open`), exactly as a call given the config file does
//! (`tests_floor_shapes`). A command that names it in its text is the posture's:
//! the floor reads no command line (the owner, 2026-12-05). At L1, and in every
//! shell child under the mask, the file is not in the job's view at all
//! (`toolrun::guarded`'s own test).

use serde_json::{json, Value};

use crate::policy::Posture;
use crate::tests_config::{own_files, OwnFiles};

/// A call's decision, as the gate makes it: whether the floor held it, whether
/// a self session could have gone ahead anyway, and the reason.
fn decide(r: &OwnFiles, tool: &str, input: Value) -> (bool, bool, String) {
    let rt = &r.core.tools;
    let t = rt.registry.get(tool).unwrap().clone();
    let pl = t.plan(&input, &rt.ctx).unwrap();
    let d = rt.policy.decide_with(t.as_ref(), &pl, None);
    (d.floor, rt.policy.fails_open(&pl), d.reason)
}

/// `fs.read` and `fs.write` given the file are held at the floor, at `open`,
/// with nothing a self session can slip past; a command naming it in any shape
/// is not the floor's.
#[tokio::test]
async fn a_call_naming_the_authenticators_file_is_held_in_every_shape() {
    let r = own_files(Posture::Open, |_, _, _| vec![]);
    let state = r.agents.parent().unwrap().to_path_buf();
    for name in ["owner-proof.json", "owner-proof.json.new"] {
        let path = state.join(name);
        std::fs::write(&path, "not a secret: a stand-in\n").unwrap();
        let p = path.to_string_lossy().into_owned();
        let shapes: Vec<(&str, &str, Value)> = vec![
            ("fs.read", "fs.read", json!({"path": &p})),
            ("fs.write", "fs.write", json!({"path": &p, "content": "x"})),
        ];
        for (shape, tool, input) in shapes {
            let (floor, fails_open, reason) = decide(&r, tool, input);
            assert!(floor, "{shape} names {name} and is not held: {reason}");
            assert!(
                !fails_open,
                "{shape} names {name} and a self session goes ahead: {reason}"
            );
        }
        for input in [
            json!({"argv": ["cat", &p]}),
            json!({"command": format!("cat {p} | head -1")}),
            json!({"steps": [{"argv": ["cat", &p]}]}),
        ] {
            let (floor, _, reason) = decide(&r, "proc.run", input);
            assert!(!floor, "a command naming {name} is the floor's: {reason}");
        }
    }
    // The control: a file beside it that is not on the floor is not held, so
    // the test above does not pass because every call in the state dir waits.
    let other = state.join("notes.txt").to_string_lossy().into_owned();
    std::fs::write(&other, "a quiet harbour\n").unwrap();
    let (floor, _, reason) = decide(&r, "fs.read", json!({"path": other}));
    assert!(
        !floor,
        "an ordinary file in the state dir is held: {reason}"
    );
}
