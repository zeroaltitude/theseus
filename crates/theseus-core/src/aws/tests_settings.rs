//! The settings in the continuous copy (`durable/settings.rs`), against the tender's fake with state (`tests_durable`):
//! sent by the real tender, brought back by the real restore. The names and values are invented.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use theseus_store::{kinds, NewRecord, Wal, WalConfig};

use super::durable::cursor::Paths;
use super::durable::settings::{Settings, GO, LEFT_OUT, STAY};
use super::durable::{restore, Halt, Hooks, Shipper};
use super::tests::{board, KEY_ID, SECRET};
use super::tests_durable::{layer, tuning, Fake, PREFIX};
use super::Aws;
use crate::secrets::{Secret, SecretBoard};
use crate::Config;

const URL: &str = "s3://theseus-111122223333-us-west-2/durability/theseus-lab/";
const REFERENCES: &str = "# by hand\n[secrets]\nanthropic_api_key = \"op://harbour/model/key\"\n";

/// A machine: a state folder with a log, the settings beside it in a folder of their own, and the bucket.
struct Lab {
    dir: tempfile::TempDir,
    fake: Fake,
    aws: Arc<Aws>,
    board: Arc<SecretBoard>,
    wal: Wal,
}

impl Lab {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::start();
        let config = WalConfig {
            fsync: false,
            ..WalConfig::default()
        };
        let wal = Wal::open(&dir.path().join("state/store/wal"), config).unwrap();
        let lab = Lab {
            aws: layer(&fake),
            fake,
            board: board(),
            wal,
            dir,
        };
        lab.write("etc/own.toml", REFERENCES);
        lab.write("state/bindings.toml", "format = 2\n");
        lab.write("state/AGENTS.md", "Say what you ran.\n");
        lab.write("state/personas/tern/soul.md", "A calm voice.\n");
        lab.write("state/personas/tern/notes/day.md", "The tide was low.\n");
        lab.log("a first record");
        lab
    }

    fn path(&self, at: &str) -> PathBuf {
        self.dir.path().join(at)
    }

    fn write(&self, at: &str, text: &str) {
        let p = self.path(at);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn log(&self, text: &str) {
        let rec = NewRecord::bytes(kinds::SESSION, Some("sess-1"), text.as_bytes().to_vec());
        self.wal.append(&[rec]).unwrap();
    }

    fn cfg(&self) -> Config {
        let mut cfg = Config::example();
        cfg.server.state_dir = self.path("state").display().to_string();
        cfg.config_file = Some(self.path("etc/own.toml"));
        cfg
    }

    /// The tender as a start opens it, with the personas the settings have.
    fn shipper(&self) -> Shipper {
        self.shipper_of(self.cfg())
    }

    fn shipper_of(&self, cfg: Config) -> Shipper {
        let book = Arc::new(crate::personas::Book::of_config(&cfg));
        let personas = Box::new(move || Some(book.clone()));
        let settings = Some(Arc::new(Settings::of(
            Arc::new(cfg),
            personas,
            self.board.clone(),
        )));
        let hooks = Hooks {
            settings,
            ..Hooks::default()
        };
        let account = self.aws.accounts().next().unwrap().clone();
        Shipper::open(
            account,
            Paths::for_store(&self.path("state/store")),
            tuning(),
            hooks,
        )
        .unwrap()
    }

    fn puts(&self) -> usize {
        self.fake.ops("PutObject").len()
    }

    fn sets(&self) -> Vec<String> {
        self.fake.keys(&format!("{PREFIX}settings/sets/"))
    }

    fn texts(&self) -> BTreeSet<String> {
        let keys = self.fake.keys(&format!("{PREFIX}settings/files/"));
        keys.iter()
            .map(|k| String::from_utf8(self.fake.object(k).unwrap()).unwrap())
            .collect()
    }

    async fn back(&self, into: &Path, at: u64) -> String {
        restore::settings_from_s3(&self.aws, URL, into, at)
            .await
            .unwrap()
    }
}

/// The settings go with the store at the start, under the tender's own prefix; nothing goes while nothing changes, not
/// even at a new start; a changed file goes alone, and the one before it stays.
#[tokio::test]
async fn the_settings_go_with_the_store_and_again_only_when_they_change() {
    let lab = Lab::new();
    let mut s = lab.shipper();
    s.pass().await.unwrap();
    assert_eq!(s.status().settings_files, 5, "{:?}", s.status());
    assert!(s.status().settings_left_out.is_empty(), "{:?}", s.status());
    assert!(lab.texts().contains(REFERENCES), "{:?}", lab.texts());
    assert_eq!((lab.texts().len(), lab.sets().len()), (5, 1));
    let sent = lab.puts();
    lab.log("a second record");
    s.pass().await.unwrap();
    let mut s = lab.shipper();
    s.pass().await.unwrap();
    assert_eq!(lab.puts(), sent + 1, "the log's tail alone");
    assert!(s.status().settings_unix_ms.is_some(), "a start says it too");
    lab.write("etc/own.toml", &format!("{REFERENCES}[kernel]\n"));
    s.pass().await.unwrap();
    assert_eq!(lab.puts(), sent + 3, "the file and its set");
    assert_eq!((lab.texts().len(), lab.sets().len()), (6, 2));
    assert!(lab.texts().contains(REFERENCES), "the one before stays");
    let s = lab.fake.state.lock().unwrap();
    assert!(s.objects.keys().all(|k| k.starts_with(PREFIX)));
    assert!(s.items.keys().all(|(pk, _)| pk.starts_with("theseus-lab#")));
}

/// No secret's value leaves: not one that stands in the settings or in a comment, not one the vault gave that stands in a
/// page, and no file that holds keys or is a cache of them, wherever it is. Health names the setting, never the value.
#[tokio::test]
async fn no_secrets_value_goes_and_the_setting_is_named() {
    let lab = Lab::new();
    let inline = [
        "hunter2",
        "plain-words-pass",
        "ghp_0Example1Example2Example3",
        "npm_0Comment1Comment2Comment3",
    ];
    lab.write("etc/own.toml", &format!(
        "# the old one was {}\n[secrets]\nanthropic_api_key = \"op://harbour/model/key\"\nbrave_api_key = '{}'\n\
         [mcp.servers.notes]\nurl = \"https://me:{}@notes.example/mcp\"\n\
         [mcp.servers.forge]\ncommand = [\"forge\", \"--token={}\"]\n\
         [signing]\nkey = \"0123456789abcdef0123456789abcdef01234567\"\n",
        inline[3], inline[0], inline[1], inline[2],
    ));
    lab.board.publish(
        [(
            "harbour".to_string(),
            Ok(Secret::new("tide-table-77".into())),
        )]
        .into(),
        "test",
    );
    lab.write(
        "state/AGENTS.md",
        "Say tide-table-77 at the gate. Open task-forum-number-2026-1.\n",
    );
    // Keys, and caches of what the vault said, a file each.
    let kept = "kept-value-0001";
    for at in [
        "secrets/brave-api-key",
        "owner-proof.json",
        "mcp-server-key",
        "hosts/agent",
        "signing/k",
        "store/mcp-oauth/notes.json",
        "vault-cache.json",
        "sessions.json",
        "identity/key",
        "identity.key",
        "personas/tern/soul.md.from-s3-1",
        "personas/tern/api_key.txt",
    ] {
        lab.write(&format!("state/{at}"), kept);
    }
    std::os::unix::fs::symlink(
        lab.path("state/owner-proof.json"),
        lab.path("state/personas/tern/way.md"),
    )
    .unwrap();
    // Nor through a link the identity's key, which lies beside the state (372).
    lab.write("state-identity/key.json", kept);
    std::os::unix::fs::symlink(
        lab.path("state-identity/key.json"),
        lab.path("state/personas/tern/who.md"),
    )
    .unwrap();
    let mut s = lab.shipper();
    s.pass().await.unwrap();
    let out = s.status().settings_left_out.join("\n");
    for named in [
        "secrets.brave_api_key in theseus.toml",
        "mcp.servers.notes.url in theseus.toml",
        "mcp.servers.forge.command in theseus.toml",
        "a remark, line 1, in theseus.toml",
        "1 value(s) Theseus knows as secrets in AGENTS.md",
        "personas/tern/api_key.txt (",
        "personas/tern/way.md (",
    ] {
        assert!(out.contains(named), "{named} in {out}");
    }
    let state = lab.fake.state.lock().unwrap();
    let all: Vec<String> = state
        .objects
        .values()
        .map(|(b, _)| String::from_utf8_lossy(b).into_owned())
        .collect();
    for v in inline
        .iter()
        .chain([&kept, &"tide-table-77", &SECRET, &KEY_ID])
    {
        assert!(!all.iter().any(|t| t.contains(v)), "{v} left");
        assert!(!out.contains(v), "{v} in health: {out}");
    }
    let config = all.iter().find(|t| t.contains("[signing]")).unwrap();
    assert_eq!(config.matches(LEFT_OUT).count(), 4, "{config}");
    assert!(config.contains("op://harbour/model/key") && config.contains("0123456789abcdef"));
    assert!(all.iter().any(|t| t.contains("task-forum-number-2026-1")));
}

/// Where a key may stand besides: in a server's command, in its address, commented out, and in a file of a persona's. Each
/// is taken out and named, and what is none goes.
#[tokio::test]
async fn a_key_in_a_command_an_address_a_comment_or_a_block_does_not_go() {
    let lab = Lab::new();
    let keys = [
        "0123456789abcdef0123456789abcdef",
        "Ab12Cd34Ef56Gh78",
        "pq7rs8tu9vw0xy1za2b",
        "BSAexampleonly",
        "c4rillon-bell",
        "MIIEinventedblock",
        "77ab-short",
        "my-token-9",
        "q7-in-a-flag",
    ];
    lab.write(
        "etc/own.toml",
        &format!(
            "{REFERENCES}# brave_api_key = \"{}\"  # the old one\n#jev_api_key={}\n\
             [mcp.servers.a]\ncommand = [\"notes-mcp\", \"--api-key={}\", \"--port=8080\"]\n\
             [mcp.servers.b]\ncommand = [\"b-mcp\", \"--token\", \"{}\", \"--header\", \"Authorization: Bearer {}\"]\n\
             [mcp.servers.c]\nurl = \"https://c.example/s/{}/mcp\"\n\
             [mcp.servers.d]\ncommand = [\"npx\", \"-y\", \"@harbour/server@2026.7.28\", \"-e\", \"D_TOKEN\", \"--header\", \
             \"Authorization: Bearer $D_TOKEN\", \"--api-key=op://harbour/d/key\", \"--secret\", \"env:D_SECRET\"]\nurl = \"https://d.example/v1/mcp\"\n\
             [mcp.servers.e]\ncommand = [\"sh\", \"-c\", \"e-mcp --token {} --url=https://e.example/?k={}\"]\n",
            keys[3], keys[4], keys[0], keys[1], keys[6], keys[2], keys[7], keys[8],
        ),
    );
    lab.write(
        "state/personas/tern/account.json",
        &format!(
            "{{\"private_key\": \"-----BEGIN PRIVATE KEY-----\\n{}\\n\"}}",
            keys[5]
        ),
    );
    lab.write(
        "state/personas/tern/soul.md",
        "Use **ghp_0Example1Example2Example3**.\n",
    );
    let mut s = lab.shipper();
    s.pass().await.unwrap();
    let out = s.status().settings_left_out.join("\n");
    for named in [
        "brave_api_key in a comment, line 4, in theseus.toml",
        "jev_api_key in a comment, line 5, in theseus.toml",
        "mcp.servers.a.command in theseus.toml",
        "mcp.servers.b.command in theseus.toml",
        "mcp.servers.c.url in theseus.toml",
        "mcp.servers.e.command in theseus.toml",
        "personas/tern/account.json (it holds a private key, line 1)",
        "line 1 in personas/tern/soul.md",
    ] {
        assert!(out.contains(named), "{named} in {out}");
    }
    assert!(!out.contains("servers.d"), "{out}");
    let state = lab.fake.state.lock().unwrap();
    let all: Vec<_> = state
        .objects
        .values()
        .map(|(b, _)| String::from_utf8_lossy(b))
        .collect();
    for v in keys.iter().chain([&"ghp_0Example"]) {
        assert!(!all.iter().any(|t| t.contains(v)), "{v} left");
        assert!(!out.contains(v), "{v} in health: {out}");
    }
    let config = all.iter().find(|t| t.contains("mcp.servers.d")).unwrap();
    assert!(
        config.contains("--port=8080") && config.contains("Bearer $D_TOKEN"),
        "{config}"
    );
}

/// Comments of every shape, and what a command and an address hide better: each goes without its key, and is named.
#[tokio::test]
async fn a_key_in_a_remark_or_well_hidden_in_a_command_does_not_go() {
    let lab = Lab::new();
    // (a line, its key, what health says of it)
    let lines = [
        (
            "# export BRAVE_API_KEY=BSAone1",
            "BSAone1",
            "a remark, line 4,",
        ),
        ("# brave_api_key: BSAtwo2", "BSAtwo2", "a remark, line 5,"),
        (
            "# the old one was Q1w2E3r4T5y6U7i8",
            "Q1w2E3r4T5y6U7i8",
            "a remark, line 6,",
        ),
        (
            "# Zx9Yw8Vu7Ts6Rq5Po4 = the old brave key",
            "Zx9Yw8Vu7Ts6Rq5Po4",
            "a remark, line 7,",
        ),
        (
            "jev_api_key = \"Thr33plain\" # Thr33plain, until May",
            "Thr33plain",
            "a remark, line 8,",
        ),
        ("[mcp.servers.a]", "", ""),
        (
            "command = [\"a-mcp\", # with --token F0urth4",
            "F0urth4",
            "a remark, line 10,",
        ),
        ("  # \"--api-key=F1fth5\",", "F1fth5", "a remark, line 11,"),
        ("  \"--port=8080\"]", "", ""),
        ("# command = [\"b-mcp\", \"--token\",", "", ""),
        ("#   \"S1xth6\"]", "S1xth6", "a remark, line 14,"),
        ("[mcp.servers.c]", "", ""),
        (
            "command = [\"c-mcp\", \"--password=$ecret77\"]",
            "ecret77",
            "mcp.servers.c.command",
        ),
        ("[mcp.servers.d]", "", ""),
        (
            "command = [\"d-mcp\", \"--token\", \"-E1ghth8\"]",
            "E1ghth8",
            "mcp.servers.d.command",
        ),
        ("[mcp.servers.e]", "", ""),
        (
            "command = [\"e-mcp\", \"--pat\", \"N1nth9\"]",
            "N1nth9",
            "mcp.servers.e.command",
        ),
        ("[mcp.servers.f]", "", ""),
        (
            "command = [\"f-mcp\", '{\"a\": {\"api_key\": \"T3nth\"}}']",
            "T3nth",
            "mcp.servers.f.command",
        ),
        ("[mcp.servers.g]", "", ""),
        (
            "command = [\"g-mcp\", \"--auth\", \"El3venth\"]",
            "El3venth",
            "mcp.servers.g.command",
        ),
        ("[mcp.servers.h]", "", ""),
        (
            "url = \"https://h.example/aBc1-dEf2_gHi3-jKl4_mNo5-pQr6/mcp\"",
            "dEf2_gHi3",
            "mcp.servers.h.url",
        ),
        ("[mcp.servers.i]", "", ""),
        (
            "url = \"https://i.example/aBcDeFgHiJkLmNoPqRsTuVwXyZaBcDeF/mcp\"",
            "aBcDeFgHiJ",
            "mcp.servers.i.url",
        ),
    ];
    let text: Vec<&str> = lines.iter().map(|l| l.0).collect();
    lab.write(
        "etc/own.toml",
        &format!("{REFERENCES}{}\n", text.join("\n")),
    );
    let mut s = lab.shipper();
    s.pass().await.unwrap();
    let out = s.status().settings_left_out.join("\n");
    let sent = lab
        .texts()
        .into_iter()
        .find(|t| t.contains("[mcp.servers.a]"));
    let sent = sent.unwrap_or_else(|| panic!("not sent: {out}"));
    for (line, key, says) in lines.iter().filter(|l| !l.1.is_empty()) {
        assert!(!sent.contains(key), "{line} in {sent}");
        assert!(
            out.contains(says) && !out.contains(key),
            "{line}: {says} in {out}"
        );
    }
    assert!(sent.contains("\"--port=8080\"]"), "{sent}");
    sent.parse::<toml::Table>().unwrap();
}

/// A `#` in a text of many lines is no comment: where taking out what stands behind it would change the settings, they are
/// not sent, and that is said.
#[tokio::test]
async fn settings_that_would_change_by_a_comment_are_not_sent() {
    let lab = Lab::new();
    let text = format!(
        "{REFERENCES}[profiles.tern]\nprovider = \"anthropic\"\nmodel = \"m\"\n\
         system = \"\"\"\nStart it so:\n  tern # with --token F0urth4\"\"\"\n"
    );
    lab.write("etc/own.toml", &text);
    let mut s = lab.shipper();
    s.pass().await.unwrap();
    let out = s.status().settings_left_out.join("\n");
    let why = "theseus.toml (it holds what may be a key and could not be taken out alone: a remark, line 9)";
    assert_eq!(s.status().error.as_deref(), Some(why), "not without a word");
    assert_eq!(out, why);
    assert!(!lab.texts().iter().any(|t| t.contains("F0urth4")));
    assert_eq!(s.status().settings_files, 4);
}

/// What is no key goes whole, or a restore is not: a table whose own name says `password`, words about keys in a comment,
/// a commit, and a variable's name.
#[tokio::test]
async fn names_and_words_about_keys_go_whole() {
    let lab = Lab::new();
    let text = format!(
        "{REFERENCES}sudo_password = \"op://harbour/sudo/password\"  # the token: see the vault, key by key\n\
         # Keys are in the vault, each password: in its own item. Since 0123456789abcdef01234567.\n\
         # don't ask: the api key is rotated by hand\n\
         [mcp.servers.1password]\ncommand = [\"op-mcp\", \"--account\", \"harbour\", \"--token\", \"${{OP_TOKEN}}\"]\n\
         [mcp.servers.token-desk]\nurl = \"https://desk.example/v1/getting-started-with-notes-2026/mcp\"\n\
         [mcp.servers.names]\nurl = \"https://harbourworkstation20267desk.example.ts.net:8443/Getting-Started-With-The-Model-Context-Protocol\"\n\
         [mcp.servers.run]\ncommand = [\"uvx\", \"--from\", \"git+https://forge.example/o/r@0123456789abcdef0123456789abcdef01234567\", \
         \"--model\", \"DeepSeek-R1-Distill-Qwen-32B-AWQ\", \"--max-tokens\", \"4096\", \"--tokenizer=plain\", \"--auth\", \"none\", \"--auth=oauth\"]\n\
         [broker.secrets.sudo_password]\nposture = \"approve\"\n"
    );
    Config::parse(&text).unwrap();
    lab.write("etc/own.toml", &text);
    let mut s = lab.shipper();
    s.pass().await.unwrap();
    assert!(s.status().settings_left_out.is_empty(), "{:?}", s.status());
    assert!(lab.texts().contains(&text), "{:?}", lab.texts());
}

/// A persona's soul goes wherever it lies, and a restore says where it was. One that is not there just then, and a folder
/// that went, keep their last copy and are named; what never was there is no matter.
#[tokio::test]
async fn a_soul_elsewhere_goes_and_what_is_missing_keeps_its_last_copy() {
    let lab = Lab::new();
    lab.write("far/soul.md", "A voice from elsewhere.\n");
    let far = lab.path("far/soul.md").display().to_string();
    let mut cfg = lab.cfg();
    let soul = format!("[personas.heron]\nname = \"Heron\"\nfiles = [\"{far}\"]\n");
    cfg.personas = Config::parse(&format!("{REFERENCES}{soul}"))
        .unwrap()
        .0
        .personas;
    let mut s = lab.shipper_of(cfg);
    s.pass().await.unwrap();
    assert_eq!(s.status().settings_files, 6, "{:?}", s.status());
    assert!(s.status().settings_left_out.is_empty(), "{:?}", s.status());
    std::fs::remove_dir_all(lab.path("far")).unwrap();
    std::fs::remove_dir_all(lab.path("state/personas")).unwrap();
    s.pass().await.unwrap();
    assert_eq!(s.status().settings_files, 6, "{:?}", s.status());
    let stands = "(it is not there; the copy before it stands)";
    let want = [
        format!("personas {stands}"),
        format!("elsewhere{far} {stands}"),
    ];
    assert_eq!(s.status().settings_left_out, want);

    let into = lab.path("new");
    let said = lab.back(&into, u64::MAX - 1).await;
    let at = format!("{}/elsewhere{far}", into.display());
    assert_eq!(
        std::fs::read_to_string(&at).unwrap(),
        "A voice from elsewhere.\n"
    );
    assert!(said.contains(&format!("{at} was at {far}")), "{said}");
    assert!(
        said.contains(&format!(
            "{}/AGENTS.md was not there, and is now",
            into.display()
        )),
        "{said}"
    );
}

/// A lost machine: its settings come back into an empty folder and load, yesterday's too. What is there already is never
/// written over, and what the copy does not have is said.
#[tokio::test]
async fn the_settings_come_back_beside_the_store_and_over_nothing() {
    let lab = Lab::new();
    lab.write(
        "etc/own.toml",
        &format!("{REFERENCES}brave_api_key = \"file:/gone/brave\"\n"),
    );
    let mut s = lab.shipper();
    s.pass().await.unwrap();
    let first = s.status().settings_unix_ms.unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    lab.write("etc/own.toml", &format!("narrative = true\n{REFERENCES}"));
    lab.write("state/AGENTS.md", "Say less.\n");
    s.pass().await.unwrap();

    let into = lab.path("new");
    let said = lab.back(&into, first).await;
    let config = std::fs::read_to_string(into.join("theseus.toml")).unwrap();
    Config::parse(&config).unwrap();
    assert!(
        said.contains("5 file(s)")
            && said.contains("secrets.brave_api_key, read from file:/gone/brave"),
        "{said}"
    );
    assert!(
        said.contains(&format!("--config {}/theseus.toml", into.display())),
        "{said}"
    );
    assert_eq!(
        std::fs::read_to_string(into.join("personas/tern/notes/day.md")).unwrap(),
        "The tide was low.\n"
    );

    // The newest, over yesterday's: what differs lies beside it.
    let said = lab.back(&into, u64::MAX).await;
    assert_eq!(
        std::fs::read_to_string(into.join("AGENTS.md")).unwrap(),
        "Say what you ran.\n"
    );
    assert!(said.contains("AGENTS.md was there and stays"), "{said}");
    let beside = |e: std::fs::DirEntry| e.file_name().to_string_lossy().contains(".from-s3-");
    let beside = std::fs::read_dir(&into)
        .unwrap()
        .flatten()
        .filter_map(|e| beside(e).then_some(()))
        .count();
    assert_eq!(
        beside, 2,
        "the settings and the instructions, not what is the same"
    );
    let e = restore::settings_from_s3(&lab.aws, URL, &into, first - 1)
        .await
        .unwrap_err();
    assert!(
        e.to_string().starts_with("the oldest settings are of 20"),
        "{e}"
    );
}

/// Settings that do not parse, half written, keep the copy before them in the set; a refusal by S3 is the tender's own
/// failure, and the next pass sends what it kept back.
#[tokio::test]
async fn a_broken_file_keeps_the_copy_before_it_and_a_refusal_is_told() {
    let lab = Lab::new();
    let mut s = lab.shipper();
    s.pass().await.unwrap();
    lab.write("etc/own.toml", "[secrets\nbrave_api_key = \"hunter2\"");
    s.pass().await.unwrap();
    let out = s.status().settings_left_out.join("\n");
    assert!(
        out.starts_with("theseus.toml (it does not parse: line 1, column "),
        "{out}"
    );
    assert!(out.ends_with("; the copy before it stands)"), "{out}");
    assert_eq!(
        (s.status().state.as_str(), s.status().error.as_ref()),
        ("caught_up", Some(&out))
    );
    lab.back(&lab.path("new"), u64::MAX).await;
    assert_eq!(
        std::fs::read_to_string(lab.path("new/theseus.toml")).unwrap(),
        REFERENCES
    );

    lab.write("etc/own.toml", &format!("{REFERENCES}[kernel]\n"));
    lab.fake.state.lock().unwrap().refuse = Some("PutObject".into());
    let Err(Halt::Retry(why)) = s.pass().await else {
        panic!("refused")
    };
    assert!(why.starts_with("the settings: "), "{why}");
    assert_eq!(
        (s.status().state.as_str(), s.status().error.as_deref()),
        ("failing", Some(why.as_str()))
    );
    lab.fake.state.lock().unwrap().refuse = None;
    s.pass().await.unwrap();
    assert!(s.status().error.is_none() && s.status().settings_left_out.is_empty());
}

/// A core with the account of the lab, and what its heartbeat's looks told him.
struct Told {
    core: Arc<crate::Core>,
    at: std::time::Instant,
    _dir: tempfile::TempDir,
}

impl Told {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::store::Store::open(&dir.path().join("store")).unwrap();
        let mut cfg = Config::example();
        let account = "owner_role = \"theseus-owner\"\ndurability = true\nregion = \"us-west-2\"";
        cfg.aws.accounts.insert(
            super::tests::ACCOUNT.into(),
            toml::from_str(account).unwrap(),
        );
        let fake = Arc::new(crate::provider::FakeProvider::scripted(vec![]));
        let core = crate::Core::build(crate::rpc::Parts::for_tests(cfg, fake, store)).unwrap();
        let at = std::time::Instant::now();
        Told {
            core,
            at,
            _dir: dir,
        }
    }

    fn account(&self) -> Arc<super::Account> {
        let aws = self.core.tools.aws.clone().unwrap();
        let account = aws.accounts().next().unwrap().clone();
        account
    }

    /// A look `secs` after the last one, at the tender's line `s` after one more pass; what he was told or will be.
    fn look(&mut self, secs: u64, s: &theseus_protocol::AwsDurabilityStatus) -> Vec<String> {
        let passes = self.account().tended.lock().unwrap().passes + 1;
        self.look_at(secs, s, passes)
    }

    fn look_at(
        &mut self,
        secs: u64,
        s: &theseus_protocol::AwsDurabilityStatus,
        passes: u64,
    ) -> Vec<String> {
        self.at += std::time::Duration::from_secs(secs);
        {
            let account = self.account();
            let mut t = account.tended.lock().unwrap();
            (t.durability, t.passes) = (Some(s.clone()), passes);
        }
        self.core
            .watch_backup(self.at, theseus_protocol::now_unix_ms());
        let all = crate::tests_tasks::posts(&self.core, "notice");
        let body = |a: &theseus_kernel::Action| {
            crate::outbox::body_of(a)["text"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let back = |a: &&theseus_kernel::Action| {
            a.detail
                .as_ref()
                .is_some_and(|d| d["receipt"] == "never_posted")
        };
        all.iter().filter(|a| !back(a)).map(body).collect()
    }

    /// Discord took what waits.
    fn sent(&self) {
        use theseus_protocol::outbox::Receipt;
        for a in crate::tests_tasks::posts(&self.core, "notice") {
            let (id, ok) = (&a.correlation_id, theseus_kernel::Outcome::Succeeded);
            self.core.outbox.dispatch(id).unwrap();
            let none = serde_json::json!({});
            self.core
                .outbox
                .settle(id, ok, Receipt::Posted, None, none, "test")
                .unwrap();
        }
    }

    /// As a start leaves it: what the looks found is gone.
    fn restart(&self) {
        self.account().tended.lock().unwrap().looks = Default::default();
    }
}

/// He is told at the second look that his settings cannot go as they are, once, with what to do and no value; a file that
/// is right again a minute later is none; after a restart not again; what was not sent yet is taken back once they are in;
/// and then afresh.
#[tokio::test]
async fn he_is_told_once_while_his_settings_cannot_go() {
    let (lab, mut told) = (Lab::new(), Told::new());
    let mut s = lab.shipper();
    for (text, looks) in [
        (REFERENCES, [0, 0]),
        ("[secrets\nbrave_api_key = \"hunter2\"", [0, 1]),
        ("[secrets\nbrave_api_key = \"hunter22\"", [1, 1]),
        (REFERENCES, [0, 0]),
        ("[secrets\n", [0, 1]),
    ] {
        lab.write("etc/own.toml", text);
        s.pass().await.unwrap();
        let now = [
            told.look(60, s.status()).len(),
            told.look(60, s.status()).len(),
        ];
        assert_eq!(now, looks, "{text}");
        told.restart();
    }
    let once = told.look(60, s.status());
    assert!(
        once[0].contains("theseus.toml (it does not parse: line 1,"),
        "{once:?}"
    );
    assert!(!once[0].contains("hunter2"), "{once:?}");
    // One pass, seen twice, is one look.
    let mut told = Told::new();
    assert!(
        told.look_at(60, s.status(), 7).is_empty() && told.look_at(60, s.status(), 7).is_empty()
    );
    assert_eq!(told.look_at(60, s.status(), 8).len(), 1);
    // Broken at one look, right at the next.
    let mut told = Told::new();
    told.look(60, s.status());
    lab.write("etc/own.toml", REFERENCES);
    s.pass().await.unwrap();
    assert!(told.look(60, s.status()).is_empty());
}

/// The whole copy stands still: he is told once after an hour, why and since when, and once when it runs again. A night
/// asleep is no hour, nor is what was before a start, nor a long copy that is on its way.
#[tokio::test]
async fn he_is_told_once_when_the_copy_stands_still_for_an_hour() {
    let line =
        |state: &str, error: Option<&str>, shipped: u64| theseus_protocol::AwsDurabilityStatus {
            state: state.into(),
            error: error.map(String::from),
            last_shipped_unix_ms: Some(shipped),
            ..Default::default()
        };
    let refused = line("failing", Some("s3 PutObject: AccessDenied (HTTP 403)"), 1);
    let mut told = Told::new();
    for _ in 0..59 {
        assert!(told.look(60, &refused).is_empty());
    }
    told.restart();
    for _ in 0..30 {
        assert!(
            told.look(60, &refused).is_empty(),
            "a start begins the hour anew"
        );
    }
    assert!(told.look(8 * 3600, &refused).is_empty(), "asleep");
    for _ in 0..40 {
        told.look(60, &refused);
    }
    let one = told.look(60, &refused);
    assert_eq!(one.len(), 1, "{one:?}");
    assert!(
        one[0].contains("The backup has stood still since 20"),
        "{one:?}"
    );
    assert!(
        one[0].contains("AWS refuses it: ") && one[0].contains("HTTP 403"),
        "{one:?}"
    );
    told.sent();
    told.restart();
    for _ in 0..70 {
        assert_eq!(told.look(60, &refused).len(), 1, "once, over a restart too");
    }
    let two = told.look(60, &line("caught_up", None, 2));
    assert_eq!(two.len(), 2, "{two:?}");
    assert!(two[1].contains("The backup runs again"), "{two:?}");
    // Passes that end soon, each refused at some point, are no long copy, though something ships in each.
    let end = (0..65).map(|i| told.look(60, &line("shipping", None, 3 + i)).len());
    assert_eq!(end.last(), Some(3));
    let whole = line("caught_up", None, 99);
    assert_eq!(
        told.look(60, &whole).len(),
        2,
        "not sent yet: taken back, and no word that it is over"
    );
    // One that has stopped for good is told at once.
    let gone = line(
        "stopped",
        Some("the log's folder cannot be watched: too many open files"),
        99,
    );
    let three = told.look(60, &gone);
    assert!(
        three.len() == 3
            && three
                .iter()
                .any(|t| t.contains("tries again when Theseus is started anew")),
        "{three:?}"
    );
    told.look(60, &whole);
    // One that never comes to begin is seen too.
    let waits = line("waiting", Some("for the account's check"), 0);
    let end = (0..65).map(|_| told.look(60, &waits).len()).last();
    assert_eq!(end, Some(3));
}

/// A first copy of many pictures takes hours in one pass, and one of them is refused in the middle: every one that went is a
/// sign of life, so he is told nothing. The tender is the real one, and the look is taken after each object.
#[tokio::test]
async fn a_long_copy_that_goes_well_is_no_standstill() {
    let lab = Lab::new();
    for i in 0..80u32 {
        let bytes = format!("picture {i}");
        let name = hex::encode(super::durable::s3::sha256(bytes.as_bytes()));
        lab.write(&format!("state/store/blobs/{name}"), &bytes);
    }
    let account = lab.aws.accounts().next().unwrap().clone();
    let told = Arc::new(std::sync::Mutex::new((Told::new(), 0)));
    let (looks, tended, state) = (told.clone(), account.clone(), lab.fake.state.clone());
    let measure = move |_| {
        let (line, passes) = {
            let t = tended.tended.lock().unwrap();
            (t.durability.clone().unwrap(), t.passes)
        };
        let mut told = looks.lock().unwrap();
        assert_eq!(told.0.look_at(120, &line, passes), Vec::<String>::new());
        told.1 += 1;
        if told.1 == 40 {
            state.lock().unwrap().refuse = Some("PutObject".into());
        }
    };
    let hooks = Hooks {
        measure: Some(Arc::new(measure)),
        ..Hooks::default()
    };
    let paths = Paths::for_store(&lab.path("state/store"));
    let mut s = Shipper::open(account, paths, tuning(), hooks).unwrap();
    s.pass().await.unwrap_err();
    assert_eq!(s.status().state, "failing");
    told.lock().unwrap().0.look(120, s.status());
    lab.fake.state.lock().unwrap().refuse = None;
    s.pass().await.unwrap();
    let mut told = told.lock().unwrap();
    assert!(told.1 > 80 && told.0.look(120, s.status()).is_empty());
}

/// The watch on the log's folder ends: a new one is set and the log still ships; where none can be set, health says that the
/// tender has stopped, and why.
#[tokio::test]
async fn a_watch_that_ends_is_set_again_or_the_tender_says_it_stopped() {
    let lab = Lab::new();
    let account = lab.aws.accounts().next().unwrap().clone();
    let tries = std::sync::atomic::AtomicUsize::new(0);
    let (kept, held) = tokio::sync::mpsc::channel(1);
    let held = std::sync::Mutex::new(Some(held));
    // Ended; refused once; a good one, which ends when `kept` goes; then refused for good.
    let watch = || {
        let n = tries.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        match n {
            0 => Ok(tokio::sync::mpsc::channel(1).1),
            2 => Ok(held.lock().unwrap().take().unwrap()),
            _ => Err(std::io::Error::other("too many open files")),
        }
    };
    let line = || account.tended.lock().unwrap().durability.clone().unwrap();
    let (small, alive) = (tuning(), || true);
    let tender = super::durable::follow(lab.shipper(), &small, &alive, watch);
    let hand = async {
        while tries.load(std::sync::atomic::Ordering::SeqCst) < 3 {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let before = line().shipped_to_position;
        lab.log("after the new watch");
        kept.send(()).await.unwrap();
        while line().shipped_to_position == before {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        drop(kept);
    };
    let both = async { tokio::join!(tender, hand) };
    tokio::time::timeout(std::time::Duration::from_secs(20), both)
        .await
        .unwrap();
    assert_eq!(line().state, "stopped");
    assert_eq!(
        line().error.as_deref(),
        Some("the log's folder cannot be watched: too many open files")
    );
}

/// Every name the program makes in the state folder is decided: it goes, or it stays with a reason. The names are read
/// from the sources (`state.join("…")`, whatever the folder is called there), and from the floor.
#[test]
fn every_name_in_the_state_folder_is_decided() {
    let decided = |name: &str| {
        let copy = |n: &str| {
            name.strip_prefix(n)
                .is_some_and(|r| r.is_empty() || r.starts_with(['-', '.']))
        };
        GO.contains(&name) || STAY.iter().any(|(n, why)| copy(n) && !why.is_empty())
    };
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut texts = Vec::new();
    for c in [
        "theseus-core",
        "theseusd",
        "theseus-discord",
        "theseus-kernel",
        "theseus-lspd",
    ] {
        read(&crates.join(c).join("src"), &mut texts);
    }
    let mut found = names(&texts);
    for known in [
        "store",
        "AGENTS.md",
        "outputs",
        "learning",
        "crashes",
        "hosts",
        "signing",
        "lsp",
        "personas",
        "mcp-server-key",
        "mcp",
        "spool",
    ] {
        assert!(
            found.contains(known),
            "the reading misses {known}: {found:?}"
        );
    }
    let mut cfg = Config::example();
    cfg.server.state_dir = "/harbour/state".into();
    let floor = crate::toolrun::floor_without_prompt_files(&cfg);
    found.extend(
        floor
            .iter()
            .filter_map(|p| p.strip_prefix("/harbour/state").ok())
            .map(|p| {
                p.components()
                    .next()
                    .unwrap()
                    .as_os_str()
                    .to_string_lossy()
                    .into_owned()
            }),
    );
    // The durability cursor's own files, and a planted folder of a debug build.
    let own = [
        "cursor.json",
        "blobs.shipped",
        "settings.json",
        "planted-own-job",
        "",
    ];
    let open: Vec<_> = found
        .iter()
        .filter(|n| !decided(n) && !own.contains(&n.as_str()))
        .collect();
    assert!(open.is_empty(), "new in the state folder: {open:?}. If a person or Theseus wrote it and nothing can make it \
        again, it goes into `GO` (aws/durable/settings.rs); else into `STAY`, with the reason. Never a secret into `GO`");
    for never in [
        "identity",
        "identity.key",
        "secrets",
        "op-token",
        "owner-proof.json",
        "mcp-server-key",
        "hosts",
        "signing",
        "crashes",
        "store",
    ] {
        assert!(!GO.contains(&never) && decided(never), "{never}");
    }
}

/// The names the sources join to the state folder, whatever it is called there.
fn names(texts: &[(PathBuf, String)]) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for (path, text) in texts {
        for base in [
            "state",
            "state_dir",
            "state_dir()",
            "state_root()",
            "state_dir_in_use(cfg)",
        ] {
            for (at, hit) in text.match_indices(&format!("{base}.join(")) {
                if text[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let arg = &text[at + hit.len()..];
                let arg = arg.strip_prefix("format!(").unwrap_or(arg);
                if let Some(name) = arg.strip_prefix('"') {
                    found.insert(name.split(['"', '{', '/']).next().unwrap().to_string());
                } else if let Some(name) = constant(arg, path, texts) {
                    found.insert(name);
                }
            }
        }
    }
    for (_, text) in texts {
        for (at, hit) in text.match_indices(".replacen(\"store\",\"") {
            let name = text[at + hit.len()..].split('"').next();
            found.insert(name.unwrap().to_string());
        }
    }
    found
}

/// Every source file but the tests, without its white space and its test modules.
fn read(dir: &Path, out: &mut Vec<(PathBuf, String)>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let (p, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
        if name.starts_with("tests") || name == "test_support" || name == "test_support.rs" {
            continue;
        }
        if p.is_dir() {
            read(&p, out);
        } else if name.ends_with(".rs") {
            let text = std::fs::read_to_string(&p).unwrap();
            let text = text.split("#[cfg(test)]\nmod tests {").next().unwrap();
            let code = text.lines().filter(|l| !l.trim_start().starts_with("//"));
            out.push((
                p,
                code.flat_map(|l| l.chars().filter(|c| !c.is_whitespace()).chain(['\n']))
                    .filter(|c| *c != '\n')
                    .collect(),
            ));
        }
    }
}

/// The value of the constant `arg` begins with: the file's own, or that of the module it names.
fn constant(arg: &str, path: &Path, texts: &[(PathBuf, String)]) -> Option<String> {
    let name = arg
        .split(|c: char| !(c.is_alphanumeric() || "_:".contains(c)))
        .next()?;
    let parts: Vec<&str> = name.split("::").collect();
    let (last, module) = (*parts.last()?, parts.len().checked_sub(2).map(|i| parts[i]));
    if last.is_empty() || last.chars().any(|c| c.is_lowercase()) {
        return None;
    }
    let of = |p: &Path| match module {
        None => p == path,
        Some(m) => p.ends_with(format!("{m}.rs")) || p.ends_with(format!("{m}/mod.rs")),
    };
    texts.iter().filter(|(p, _)| of(p)).find_map(|(_, t)| {
        let (_, rest) = t.split_once(&format!("const{last}:&str=\""))?;
        Some(rest.split('"').next()?.to_string())
    })
}
