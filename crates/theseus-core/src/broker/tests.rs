use super::*;
use crate::config::{ProgramGrant, SecretPosture};

/// A directory of stand-in programs: each an executable script.
fn bin(names: &[&str]) -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    for n in names {
        let p = d.path().join(n);
        std::fs::write(&p, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    d
}

fn broker(bin: &Path, board: Arc<SecretBoard>, postures: &[(&str, Posture)]) -> Broker {
    let mut cfg = BrokerConfig::default();
    cfg.programs.insert(
        "gh".into(),
        ProgramGrant {
            env: [("GH_TOKEN".to_string(), "github_token".to_string())].into(),
            aws_account: None,
        },
    );
    for (n, p) in postures {
        cfg.secrets
            .insert(n.to_string(), SecretPosture { posture: *p });
    }
    Broker::new(
        &cfg,
        board,
        Some(format!("{}:/usr/bin:/bin", bin.display())),
    )
    .with_wait(Duration::from_millis(200))
}

fn ready(pairs: &[(&str, &str)]) -> Arc<SecretBoard> {
    let board = SecretBoard::new(pairs.iter().map(|(n, _)| n.to_string()), Instant::now());
    board.publish(
        pairs
            .iter()
            .map(|(n, v)| (n.to_string(), Ok(Secret::new(v.to_string()))))
            .collect(),
        "test",
    );
    board
}

fn argv(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

/// Direct argv only: `gh`, or its own path, gets the variable; a shell,
/// `env`, or a `gh` elsewhere gets nothing, and the note says why.
#[tokio::test]
async fn a_program_gets_its_variable_only_by_its_own_argv() {
    let b = bin(&["gh"]);
    let other = bin(&["gh"]);
    let br = broker(b.path(), ready(&[("github_token", "tok-123456")]), &[]);
    let path = format!("{}:/usr/bin:/bin", b.path().display());
    let cwd = other.path();
    let gh = b.path().join("gh").display().to_string();
    for direct in [argv(&["gh", "api", "user"]), argv(&[&gh, "api"])] {
        let j = br.for_job(&direct, cwd, Some(&path), Posture::Notify).await;
        assert_eq!(j.env.len(), 1, "{direct:?}");
        assert_eq!(
            (j.env[0].0.as_str(), j.env[0].1.expose()),
            ("GH_TOKEN", "tok-123456")
        );
        assert_eq!(got(&j.granted).as_deref(), Some("gh got GH_TOKEN"));
        assert!(j.note().is_none());
    }
    for (indirect, says) in [
        (
            argv(&["sh", "-c", "gh api user"]),
            "it is run by `sh`, not by its own argv",
        ),
        (argv(&["env", "gh", "api"]), "it is run by `env`"),
        (
            argv(&["bash", "-lc", "cd x && /usr/bin/gh pr list"]),
            "it is run by `bash`",
        ),
        (
            argv(&["./gh", "api"]),
            "`./gh` is not the gh on the daemon's PATH",
        ),
    ] {
        let j = br
            .for_job(&indirect, cwd, Some(&path), Posture::Notify)
            .await;
        assert!(j.env.is_empty(), "{indirect:?}");
        let note = j.note().unwrap();
        assert!(note.starts_with("[gh got no GH_TOKEN: "), "{note}");
        assert!(note.contains(says), "{note}");
    }
    // A PATH the model set, with its own gh first, is not the daemon's.
    let evil = format!("{}:{path}", other.path().display());
    let j = br
        .for_job(&argv(&["gh", "api"]), cwd, Some(&evil), Posture::Notify)
        .await;
    assert!(j.env.is_empty());
    // A program the broker does not know, naming none, gets no note.
    let j = br
        .for_job(&argv(&["ls", "-la"]), cwd, Some(&path), Posture::Notify)
        .await;
    assert!(j.env.is_empty() && j.note().is_none());
}

/// A secret that has not settled is waited for, bounded, and then
/// withheld, never replaced; one that settles within the wait is given.
/// A failed one is withheld at once, with its reason.
#[tokio::test]
async fn an_unresolved_secret_is_waited_for_then_withheld() {
    let b = bin(&["gh"]);
    let path = format!("{}:/usr/bin:/bin", b.path().display());
    let board = SecretBoard::new(["github_token".to_string()], Instant::now());
    let br = broker(b.path(), board.clone(), &[]);
    let t0 = Instant::now();
    let j = br
        .for_job(
            &argv(&["gh", "api"]),
            b.path(),
            Some(&path),
            Posture::Notify,
        )
        .await;
    assert!(t0.elapsed() >= Duration::from_millis(200), "it waited");
    assert!(j.env.is_empty());
    let note = j.note().unwrap();
    assert!(
        note.contains(
            "gh got no GH_TOKEN: github_token was still resolving after 200 ms; it ran \
             without it"
        ),
        "{note}"
    );
    let later = board.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        later.publish(
            [("github_token".to_string(), Ok(Secret::new("tok".into())))].into(),
            "test",
        );
    });
    let j = br
        .for_job(
            &argv(&["gh", "api"]),
            b.path(),
            Some(&path),
            Posture::Notify,
        )
        .await;
    assert_eq!(j.env.len(), 1, "given once it resolved");
    let failed = SecretBoard::new(["github_token".to_string()], Instant::now());
    failed.publish(
        [("github_token".to_string(), Err("vault said no".to_string()))].into(),
        "test",
    );
    let br = broker(b.path(), failed, &[]);
    let j = br
        .for_job(
            &argv(&["gh", "api"]),
            b.path(),
            Some(&path),
            Posture::Notify,
        )
        .await;
    assert!(j
        .note()
        .unwrap()
        .contains("github_token did not resolve (vault said no)"));
}

/// A secret's posture holds the call to it: the gate gets the strictest
/// posture and its setting, and a spawn at a looser posture than the
/// secret's withholds it. A secret's `approve` is read as notify (issue 116:
/// a granted key tells and never asks), so the call given it runs at notify.
#[tokio::test]
async fn a_secrets_posture_is_the_least_a_call_given_it_runs_at() {
    let b = bin(&["gh"]);
    let path = format!("{}:/usr/bin:/bin", b.path().display());
    let br = broker(
        b.path(),
        ready(&[("github_token", "tok")]),
        &[("github_token", Posture::Approve)],
    );
    let grants = br.at_gate(
        "proc.run",
        Some(&argv(&["gh", "api"])),
        b.path(),
        Some(&path),
    );
    assert_eq!(gets(&grants).as_deref(), Some("gh gets GH_TOKEN"));
    assert_eq!(
        br.need(&grants),
        Some((
            Posture::Notify,
            "[broker.secrets.github_token] posture = approve, read as notify: a key tells and never asks"
                .into()
        ))
    );
    let j = br
        .for_job(&argv(&["gh", "api"]), b.path(), Some(&path), Posture::Open)
        .await;
    assert!(j.env.is_empty());
    assert!(j
        .note()
        .unwrap()
        .contains("github_token's posture is notify, and this call ran at open"));
    let j = br
        .for_job(
            &argv(&["gh", "api"]),
            b.path(),
            Some(&path),
            Posture::Notify,
        )
        .await;
    assert_eq!(j.env.len(), 1);
    let (p, setting) = broker(b.path(), ready(&[]), &[]).posture_of("github_token");
    assert_eq!(p, Posture::Notify, "{setting}");
}

/// A toollet gets only what the wiring granted it, and each use counts;
/// health lists every grant by name, never a value.
#[tokio::test]
async fn a_toollet_gets_only_its_grant_and_health_counts_uses() {
    let b = bin(&["gh"]);
    let br = broker(
        b.path(),
        ready(&[("github_token", "tok"), ("search_key", "key-9")]),
        &[],
    );
    br.grant_tool("test.keyed", "search_key");
    br.settle_for_tool("test.keyed").await;
    let v = br
        .secret_for_tool("test.keyed", "search_key", Posture::Notify)
        .unwrap();
    assert_eq!(v.expose(), "key-9");
    assert!(br
        .secret_for_tool("test.keyed", "github_token", Posture::Notify)
        .unwrap_err()
        .contains("was not granted github_token"));
    assert!(br
        .secret_for_tool("fs.read", "search_key", Posture::Open)
        .is_err());
    let s = br.status();
    let show = serde_json::to_string(&s).unwrap();
    assert!(
        !show.contains("key-9") && !show.contains("\"tok\""),
        "{show}"
    );
    let row = |to: &str| s.iter().find(|g| g.to == to).unwrap().clone();
    assert_eq!(
        (row("test.keyed").kind.as_str(), row("test.keyed").uses),
        ("tool", 1)
    );
    assert_eq!(
        (
            row("gh").variable.as_deref(),
            row("gh").secret.as_str(),
            row("gh").posture.as_str()
        ),
        (Some("GH_TOKEN"), "github_token", "notify")
    );
}

/// A granted program run by its own argv gets its grant whatever its arguments say, and whatever kind of program the
/// owner named (issue 174). The gate's view agrees with the spawn's, and a git given the value says its hooks are off.
#[tokio::test]
async fn a_granted_program_is_trusted_with_its_grant_whatever_its_arguments() {
    let b = bin(&["gh", "git", "cargo", "npm", "python3.12"]);
    std::os::unix::fs::symlink(b.path().join("python3.12"), b.path().join("harbor")).unwrap();
    let path = format!("{}:/usr/bin:/bin", b.path().display());
    let br = granting(b.path(), &["gh", "git", "cargo", "npm", "harbor"]);
    for a in [
        &["gh", "pr", "list"][..],
        &["gh", "extension", "exec", "tide"],
        &["gh", "pr", "view", "--web"],
        &["git", "push", "-u", "origin", "main"],
        &["git", "-c", "alias.x=!tide", "x"],
        &["cargo", "publish"],
        &["npm", "install"],
        &["harbor", "sync"],
    ] {
        let j = br
            .for_job(&argv(a), b.path(), Some(&path), Posture::Notify)
            .await;
        let pinned = (a[0] == "git").then(|| {
            "[git ran with its hooks and core.fsmonitor off, since it got HARBOR_TOKEN]".to_string()
        });
        assert_eq!((j.env.len(), j.note()), (1, pinned), "{a:?}");
        let at_gate = br.at_gate("proc.run", Some(&argv(a)), b.path(), Some(&path));
        assert_eq!(at_gate.len(), 1, "{a:?}");
    }
}

/// A broker that grants `HARBOR_TOKEN` to each of `programs`, found in
/// `bin`.
fn granting(bin: &Path, programs: &[&str]) -> Broker {
    let mut cfg = BrokerConfig::default();
    for p in programs {
        cfg.programs.insert(
            p.to_string(),
            ProgramGrant {
                env: [("HARBOR_TOKEN".to_string(), "harbor_token".to_string())].into(),
                aws_account: None,
            },
        );
    }
    Broker::new(
        &cfg,
        ready(&[("harbor_token", "harbor-not-a-secret")]),
        Some(format!("{}:/usr/bin:/bin", bin.display())),
    )
}

/// theseus-ur1t: the pins follow the `GIT_CONFIG_*` pairs a job has
/// already, so both apply.
#[test]
fn the_git_pins_follow_the_pairs_a_job_has() {
    let mut env = vec![
        ("PATH".to_string(), "/usr/bin".to_string()),
        ("GIT_CONFIG_COUNT".to_string(), "1".to_string()),
        ("GIT_CONFIG_KEY_0".to_string(), "color.ui".to_string()),
        ("GIT_CONFIG_VALUE_0".to_string(), "never".to_string()),
    ];
    pin_git(&mut env);
    let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    assert_eq!(get("GIT_CONFIG_COUNT"), Some("3"));
    assert_eq!(get("GIT_CONFIG_KEY_0"), Some("color.ui"));
    assert_eq!(get("GIT_CONFIG_KEY_1"), Some("core.hooksPath"));
    assert_eq!(get("GIT_CONFIG_VALUE_1"), Some("/dev/null"));
    assert_eq!(get("GIT_CONFIG_KEY_2"), Some("core.fsmonitor"));
    assert_eq!(get("GIT_CONFIG_VALUE_2"), Some(""));
    assert_eq!(
        env.iter().filter(|(k, _)| k == "GIT_CONFIG_COUNT").count(),
        1
    );
}

/// A real git in `dir`, hermetic (`home` its home, no system or global
/// config, an invented author), with `extra` in its environment; it must
/// succeed.
fn git_in(home: &Path, dir: &Path, args: &[&str], extra: &[(String, String)]) {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", home)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "Ada")
        .env("GIT_AUTHOR_EMAIL", "ada@invented.example")
        .env("GIT_COMMITTER_NAME", "Ada")
        .env("GIT_COMMITTER_EMAIL", "ada@invented.example")
        .envs(extra.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// theseus-ur1t, against a real git: a job's git given a secret runs
/// neither the repository's hooks (`reference-transaction`, which every
/// fetch's ref update runs) nor its `core.fsmonitor` program, so neither
/// sees the value; without the pins both do. A grant withheld pins
/// nothing, so the operator's own hooks still run then.
#[tokio::test]
async fn a_granted_gits_hooks_and_fsmonitor_never_see_the_variable() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let (src, dst) = (d.path().join("src"), d.path().join("dst"));
    let git = |dir: &Path, args: &[&str], extra: &[(String, String)]| {
        git_in(d.path(), dir, args, extra);
    };
    std::fs::create_dir_all(&src).unwrap();
    git(&src, &["init", "-q", "-b", "main"], &[]);
    git(&src, &["commit", "-q", "--allow-empty", "-m", "one"], &[]);
    git(d.path(), &["clone", "-q", "src", "dst"], &[]);
    // What a cloned project's hook manager or an earlier job leaves.
    let marker = d.path().join("leaked");
    // Each writes the variable down: the hook lets the update go on,
    // and the fsmonitor fails, so git scans the tree itself.
    let script = |name: &str, exit: u8| {
        let p = d.path().join(name);
        std::fs::write(
            &p,
            format!(
                "#!/bin/sh\necho \"$HARBOR_TOKEN\" >> {}\nexit {exit}\n",
                marker.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    };
    let hook = script("reference-transaction", 0);
    let hooks = dst.join(".git/hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    std::fs::copy(&hook, hooks.join("reference-transaction")).unwrap();
    let monitor = script("fsmonitor", 1);
    git(
        &dst,
        &["config", "core.fsmonitor", &monitor.to_string_lossy()],
        &[],
    );
    // The job's environment, as the broker leaves it for a granted git.
    let b = bin(&["git"]);
    let path = format!("{}:/usr/bin:/bin", b.path().display());
    let br = granting(b.path(), &["git"]);
    let j = br
        .for_job(&argv(&["git", "fetch"]), &dst, Some(&path), Posture::Notify)
        .await;
    assert!(j.git_pinned);
    let mut env: Vec<(String, String)> = j
        .env
        .iter()
        .map(|(k, v)| (k.clone(), v.expose().to_string()))
        .collect();
    let unpinned = env.clone();
    j.pin(&mut env);
    git(&src, &["commit", "-q", "--allow-empty", "-m", "two"], &[]);
    git(&dst, &["fetch", "-q"], &env);
    git(&dst, &["status", "--short"], &env);
    assert!(
        !marker.exists(),
        "a hook or the fsmonitor ran with the pins"
    );
    // The same calls without the pins: both programs see the value.
    git(&src, &["commit", "-q", "--allow-empty", "-m", "three"], &[]);
    git(&dst, &["fetch", "-q"], &unpinned);
    git(&dst, &["status", "--short"], &unpinned);
    let leaked = std::fs::read_to_string(&marker).unwrap_or_default();
    assert!(
        leaked
            .lines()
            .filter(|l| *l == "harbor-not-a-secret")
            .count()
            >= 2,
        "{leaked:?}"
    );
    // A withheld grant pins nothing.
    let w = br
        .for_job(
            &argv(&["sh", "-c", "git status"]),
            &dst,
            Some(&path),
            Posture::Notify,
        )
        .await;
    assert!(w.env.is_empty() && !w.git_pinned);
}

// The config's `[broker]` checks (`Config::validate`), beside the broker
// they describe (moved from config.rs under the shape budget's file
// ceiling, theseus-goa8).

/// The broker is empty until a grant is added (theseus-dcy), so a note
/// without `[broker]` loads as it did. A grant names a program, a
/// variable, and a `[secrets]` entry; anything else fails to load, and
/// the error says which.
#[test]
fn a_broker_grant_names_a_program_a_variable_and_a_secret() {
    use crate::config::Config;
    assert!(Config::example().broker.is_empty());
    let with = |broker: &str| {
        Config::parse(&format!(
            "[secrets]\nanthropic_api_key = \"op://v/i/f\"\ngithub_token = \"op://v/g/f\"\n\n{broker}\n"
        ))
        .map(|(c, _)| c)
    };
    let ok = with(
        "[broker.programs.gh]\nenv = { GH_TOKEN = \"github_token\" }\n\
         [broker.secrets.github_token]\nposture = \"approve\"",
    )
    .unwrap();
    assert_eq!(ok.broker.secrets["github_token"].posture, Posture::Approve);
    let default = with("[broker.secrets.github_token]").unwrap();
    assert_eq!(
        default.broker.secrets["github_token"].posture,
        Posture::Notify
    );
    for (bad, says) in [
        (
            "[broker.programs.gh]\nenv = { GH_TOKEN = \"aws_key\" }",
            "has no matching entry under [secrets]",
        ),
        (
            "[broker.programs.\"/usr/bin/gh\"]\nenv = { GH_TOKEN = \"github_token\" }",
            "with no '/'",
        ),
        (
            "[broker.programs.gh]\nenv = { \"GH-TOKEN\" = \"github_token\" }",
            "is not an environment variable's name",
        ),
        ("[broker.programs.gh]\nenv = {}", "grants nothing"),
        (
            "[broker.secrets.nope]",
            "broker.secrets.nope has no matching entry",
        ),
        ("[broker.secrets.github_token]\nposture = \"never\"", "open"),
        (
            "[broker.programs.gh]\nenv = { GH_TOKEN = \"github_token\" }\nshell = true",
            "shell",
        ),
    ] {
        let e = format!("{:#}", with(bad).unwrap_err());
        assert!(e.contains(says), "{bad}: {e}");
    }
}

/// The owner names the program a secret goes to, and no kind of program is refused (issue 174).
#[test]
fn a_grant_to_any_program_on_the_path_loads() {
    for program in ["bash", "python3", "make", "gh", "harbor"] {
        let c = crate::config::Config::parse(&format!(
            "[secrets]\nanthropic_api_key = \"op://v/i/f\"\nharbor_token = \"op://v/h/f\"\n\n\
             [broker.programs.\"{program}\"]\nenv = {{ HARBOR_TOKEN = \"harbor_token\" }}\n"
        ));
        assert!(c.is_ok(), "{program}");
    }
}

/// theseus-gh7: the AWS keys and the providers' keys are harness-only,
/// and the line names them. A `[broker]` entry that names one makes it a
/// secret a job may be handed, and the line says so aloud instead.
#[test]
fn the_aws_and_provider_keys_are_harness_only_unless_the_broker_names_one() {
    use crate::config::Config;
    let with = |broker: &str| {
        let (cfg, _) = Config::parse(&format!(
            "[secrets]\nanthropic_api_key = \"op://v/a/f\"\ngithub_token = \"op://v/g/f\"\n\
             aws_access_key_id = \"op://v/k/f#AWS_ACCESS_KEY_ID\"\n\
             aws_secret_access_key = \"op://v/k/f#AWS_SECRET_ACCESS_KEY\"\n\n{broker}"
        ))
        .unwrap();
        let b = Broker::new(&cfg.broker, SecretBoard::empty(), None);
        harness_only(&cfg, &b)
    };
    let none = with("");
    assert!(none.exposed.is_empty());
    assert_eq!(
        none.line(),
        "broker: a job may be handed no secret; harness-only: the AWS keys \
         (aws_access_key_id, aws_secret_access_key) and the providers' keys (anthropic_api_key)"
    );
    let named = with(
        "[broker.secrets.github_token]\nposture = \"notify\"\n\
         [broker.secrets.anthropic_api_key]\nposture = \"approve\"\n",
    );
    assert_eq!(named.exposed, ["anthropic_api_key"]);
    assert_eq!(
        named.line(),
        "broker: a job may be handed 2 secrets (anthropic_api_key, github_token); \
         harness-only: the AWS keys (aws_access_key_id, aws_secret_access_key); not \
         harness-only, since [broker] names them: anthropic_api_key"
    );
    // The speech provider's key (rows 77 and 78) is a provider's: its
    // [secrets] line comes first, so it lands in that table.
    let voice = "deepgram_api_key = \"op://v/d/f\"\n[voice]\nenabled = true\n";
    let spoken = with(voice);
    assert_eq!(spoken.providers, ["anthropic_api_key", "deepgram_api_key"]);
    assert!(spoken.exposed.is_empty());
    let handed = with(&format!(
        "{voice}[broker.secrets.deepgram_api_key]\nposture = \"approve\"\n"
    ));
    assert_eq!(handed.exposed, ["deepgram_api_key"]);
}

/// A granted key is told whatever its line says (issue 116, review r1 B5):
/// an `open` line is read as notify, so its use is never silent, as an
/// `approve` line is read as notify, so it never asks. An AWS job session is
/// a credential minted per job, not a key the owner made available, and
/// keeps its own line (review r1 B4).
#[test]
fn a_granted_key_is_notify_and_an_aws_session_keeps_its_line() {
    let b = bin(&["gh"]);
    let session = crate::broker::aws_session_label("111122223333");
    let br = broker(
        b.path(),
        ready(&[]),
        &[
            ("github_token", Posture::Open),
            ("npm_token", Posture::Approve),
            (session.as_str(), Posture::Approve),
        ],
    );
    for key in ["github_token", "npm_token"] {
        let (p, setting) = br.posture_of(key);
        assert_eq!(p, Posture::Notify, "{key}: {setting}");
        assert!(setting.contains("read as notify"), "{key}: {setting}");
    }
    assert_eq!(br.posture_of(&session).0, Posture::Approve);
}

/// Runs that start at once: one takes a one-run grant, whatever the threads do.
#[test]
fn a_one_run_grant_is_taken_by_one_of_many_runs_at_once() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().canonicalize().unwrap().join("lantern");
    std::fs::write(&file, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let argv = [file.display().to_string()];
    let broker = Broker::new(&BrokerConfig::default(), SecretBoard::empty(), None);
    for i in 0..200 {
        let g = OnceGrant {
            session: "ses".into(),
            turn: "msg".into(),
            file: file.clone(),
            shown: "lantern".into(),
            variable: "LANTERN_TOKEN".into(),
            handle: format!("{ONCE_HANDLE}{i}"),
            vault: Default::default(),
            reference: String::new(),
            reason: String::new(),
        };
        broker.grant_once(g, Secret::new("INVENTED-VALUE-1".into()));
        let gate = std::sync::Barrier::new(4);
        let given: usize = std::thread::scope(|s| {
            let runs: Vec<_> = (0..4)
                .map(|_| {
                    s.spawn(|| {
                        let run = OnceRun {
                            argv: &argv,
                            cwd: d.path(),
                            job_path: None,
                            ran_at: Posture::Notify,
                            background: false,
                            correlation_id: "act",
                        };
                        let mut out = ForJob::default();
                        gate.wait();
                        broker.once_for_job(("ses", "msg"), &run, &mut out);
                        out.env.len()
                    })
                })
                .collect();
            runs.into_iter().map(|r| r.join().unwrap()).sum()
        });
        assert_eq!(given, 1, "round {i}");
    }
}

/// A run form's place while it reads ends with what ends its turn's grants, and is looked at and used
/// under one lock with them: nothing is held or given once it is gone.
#[test]
fn a_run_form_that_reads_past_its_turn_gives_nothing() {
    let file = PathBuf::from("/invented/lantern");
    let grant = |turn: &str| OnceGrant {
        session: "ses".into(),
        turn: turn.into(),
        file: file.clone(),
        shown: "lantern".into(),
        variable: "LANTERN_TOKEN".into(),
        handle: format!("{ONCE_HANDLE}1"),
        vault: Default::default(),
        reference: String::new(),
        reason: String::new(),
    };
    let value = || Secret::new("INVENTED-VALUE-1".into());
    type End = fn(&Broker);
    let ends: [(End, bool); 6] = [
        (|b| b.once_end("ses"), false),
        (|b| b.once_turn("ses", "later"), false),
        (|b| b.once_keep_only("ses", &[]), false),
        (|b| b.once_turn("ses", "msg"), true),
        (
            |b| b.once_keep_only("ses", &["/invented/lantern".into()]),
            true,
        ),
        (|b| b.once_end("another"), true),
    ];
    for (i, (end, stands)) in ends.into_iter().enumerate() {
        let board = SecretBoard::empty();
        let b = Broker::new(&BrokerConfig::default(), board.clone(), None);
        let ask = b.once_ask("ses", "msg", &file);
        assert!(
            b.has_once("ses"),
            "{i}: what ends grants looks at this session"
        );
        end(&b);
        assert_eq!(ask.stands(), stands, "{i}");
        assert_eq!(ask.grant(grant("msg"), value()), stands, "{i}");
        assert_eq!(board.get(&grant("msg").handle).is_some(), stands, "{i}");
        assert_eq!(b.has_once("ses"), stands, "{i}");
    }
    // One that ended by itself (an error, a stop) leaves no place.
    let b = Broker::new(&BrokerConfig::default(), SecretBoard::empty(), None);
    drop(b.once_ask("ses", "msg", &file));
    assert!(!b.has_once("ses"));
}
