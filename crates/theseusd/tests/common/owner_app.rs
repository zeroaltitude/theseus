//! The owner's authenticator app, stood in for: paired at a terminal as a person does it, and the code it shows now.

use std::path::Path;

use super::Served;

const CODE_PROMPT: &str = "Code from your authenticator app: ";

/// The owner pairs an app and ends the window that pairing opens. `secret` is the file the pairing's secret is kept in.
pub fn pair(s: &Served, cli: &Path, secret: &Path) {
    let xdg = s.path("xdg-state").display().to_string();
    let secret = secret.display().to_string();
    let run = |args: &[&str], steps: &[(&str, &str)]| {
        let mut argv = vec![
            cli.display().to_string(),
            "--socket".into(),
            s.path("sock").display().to_string(),
        ];
        argv.extend(args.iter().map(|a| a.to_string()));
        super::terminal::typed_at_a_terminal(
            &argv,
            &[("XDG_STATE_HOME", &xdg), ("PTY_SECRET_FILE", &secret)],
            steps,
            "",
        )
    };
    let (code, out) = run(&["owner", "proof", "enroll"], &[(CODE_PROMPT, "{code:-1}")]);
    assert_eq!(code, 0, "{out}\n{}", s.log());
    let (code, out) = run(&["owner", "proof", "lock"], &[]);
    assert_eq!(code, 0, "{out}");
}

/// The code the app shows now, from the secret the pairing printed.
pub fn code_now(secret: &Path) -> String {
    use theseus_core::owner_proof::totp::{code_at_step, step_at, Secret};
    let text = std::fs::read_to_string(secret).unwrap();
    let mut bits = 0u32;
    let mut have = 0;
    let mut bytes = Vec::new();
    for c in text.trim().bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'2'..=b'7' => c - b'2' + 26,
            _ => continue,
        };
        bits = (bits << 5) | u32::from(v);
        have += 5;
        if have >= 8 {
            have -= 8;
            bytes.push((bits >> have) as u8);
            bits &= (1 << have) - 1;
        }
    }
    let secret = Secret::from_bytes(bytes.try_into().expect("the secret's length"));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    code_at_step(&secret, step_at(now))
}
