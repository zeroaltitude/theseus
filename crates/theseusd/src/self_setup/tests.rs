//! The setup against a made-up root: a bare repository, and the stand-in for GitHub. Rust and the proof build are not
//! here (a machine of its own proves those); what is asked, written, kept and taken away is.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::steps::git_says;
use super::*;
use fake::{Fake, KEY};

#[path = "../../../theseus-core/src/rsi/join/contribute/fake.rs"]
mod fake;

/// A person: their answers in order, and what they were told.
#[derive(Default)]
struct Person {
    answers: Vec<&'static str>,
    asked: Vec<String>,
    told: String,
}

impl Ask for Person {
    fn line(&mut self, question: &str) -> Result<Option<String>> {
        self.asked.push(question.into());
        Ok(match self.answers.is_empty() {
            true => None,
            false => Some(self.answers.remove(0).to_string()),
        })
    }
    fn say(&mut self, words: &str) {
        self.told.push_str(words);
        self.told.push('\n');
    }
}

struct Yard {
    dir: tempfile::TempDir,
    hub: Fake,
    config: PathBuf,
}

const BEFORE: &str =
    "# my own words\n[server]\nstate_dir = \"STATE\"\n\n[self]\n# off for now\nmode = \"off\"\n";

fn git(dir: &Path, args: &[&str]) {
    let s = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=x", "-c", "user.email=x@example.invalid"])
        .args(args)
        .status()
        .unwrap();
    assert!(s.success(), "git {args:?}");
}

impl Yard {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let hub_dir = dir.path().join("hub");
        let seed = dir.path().join("seed");
        std::fs::create_dir_all(hub_dir.join("ship")).unwrap();
        std::fs::create_dir_all(&seed).unwrap();
        std::fs::write(seed.join("README.md"), "the ship\n").unwrap();
        git(&seed, &["init", "-q", "-b", "main"]);
        git(&seed, &["add", "-A"]);
        git(&seed, &["commit", "-q", "-m", "seed"]);
        let bare = hub_dir.join("ship/yard.git");
        git(
            dir.path(),
            &["clone", "-q", "--bare", "seed", bare.to_str().unwrap()],
        );
        let hub = Fake::start(&hub_dir).await;
        let config = dir.path().join("theseus.toml");
        let state = dir.path().join("state");
        std::fs::write(&config, BEFORE.replace("STATE", state.to_str().unwrap())).unwrap();
        std::fs::write(dir.path().join("key"), KEY).unwrap();
        Self { dir, hub, config }
    }

    fn named(&self) -> Named<'_> {
        Named {
            config: self.config.to_str(),
            ..Default::default()
        }
    }

    fn args(&self) -> SelfSetupArgs {
        SelfSetupArgs {
            root: Some("ship/yard".into()),
            key: Some(format!("file:{}", self.dir.path().join("key").display())),
            endpoint: Some(self.hub.url.clone()),
            git_base: Some(format!("file://{}", self.dir.path().join("hub").display())),
            ..Default::default()
        }
    }

    fn state(&self) -> PathBuf {
        self.dir.path().join("state")
    }

    fn text(&self) -> String {
        std::fs::read_to_string(&self.config).unwrap()
    }

    async fn run(&self, args: &SelfSetupArgs, answers: &[&'static str]) -> (i32, Person) {
        let mut p = Person {
            answers: answers.to_vec(),
            ..Default::default()
        };
        let code = run(args, &self.named(), &mut p).await.unwrap();
        (code, p)
    }

    /// Do the parts a test machine can, with what a look found.
    async fn parts(&self, args: &SelfSetupArgs, parts: &[Part]) -> Person {
        let mut p = Person::default();
        let mut s = Setup::open(args, self.named()).unwrap();
        let mut f = Found::default();
        s.look_at_github(&mut f, false).await.unwrap();
        f.todo = parts.to_vec();
        f.lines.clear();
        assert_eq!(s.go(&mut p, f, false).await.unwrap(), 0, "{}", p.told);
        p
    }
}

/// A look changes nothing: no file, no request but reads; and it says what each thing is.
#[tokio::test]
async fn a_look_shows_everything_and_changes_nothing() {
    let y = Yard::new().await;
    let args = SelfSetupArgs {
        check: true,
        ..y.args()
    };
    let before = y.text();
    let (code, p) = y.run(&args, &[]).await;
    let small = p.told.contains("it can't build fixes here");
    if !small {
        assert!(code == 0 || code == 3, "{}", p.told);
        for want in [
            "GitHub: signed in as sailor (the key can do public_repo)",
            "Fork: ship/yard into your account, as sailor/yard",
            "Clone: ",
            "Proof: one build and the short tests",
            "Settings: in ",
            "A fix may cost up to $10",
        ] {
            assert!(p.told.contains(want), "{want}: {}", p.told);
        }
    }
    assert_eq!(y.text(), before);
    assert!(!y.state().exists());
    assert!(y.hub.st().asked.iter().all(|a| a.starts_with("GET ")));
    assert!(!p.told.contains(KEY));
}

/// The fork, the clone and the settings, each once: what they are, that a second look finds them, and that taking
/// them away leaves the config as it was and the fork where it is.
#[tokio::test]
async fn what_it_makes_is_found_again_and_taken_away() {
    let y = Yard::new().await;
    let args = y.args();
    let before = y.text();
    let p = y
        .parts(&args, &[Part::Fork, Part::Clone, Part::Settings])
        .await;
    assert!(p.told.contains("Your fork is sailor/yard."), "{}", p.told);
    let clone = y.state().join("self/source");
    assert_eq!(
        git_says(&clone, &["config", "--get", NO_MAIN_KEY]).as_deref(),
        Some("never")
    );
    assert_eq!(
        git_says(&clone, &["config", "--get", "user.email"]).as_deref(),
        Some("4242+sailor@users.noreply.github.com")
    );
    let raw = std::fs::read_to_string(clone.join(".git/config")).unwrap();
    assert!(!raw.contains(KEY) && !raw.contains("sailor/yard"), "{raw}");

    let (cfg, _) = Config::parse(&y.text()).unwrap();
    assert_eq!(cfg.contribute.fork.as_deref(), Some("sailor/yard"));
    assert_eq!(cfg.contribute.root().as_deref(), Some("ship/yard"));
    assert_eq!(cfg.self_improve.repo.as_deref(), clone.to_str());
    assert!(cfg.contribute.ladder().is_some() && !cfg.contribute.joins_the_root());
    assert!(
        y.text().contains("# my own words") && y.text().contains("# off for now"),
        "his comments stay"
    );
    let kept = std::fs::read_dir(y.dir.path()).unwrap().flatten();
    let kept: Vec<_> = kept
        .filter(|e| e.file_name().to_string_lossy().contains(".bak-"))
        .collect();
    assert_eq!(kept.len(), 1);
    assert_eq!(std::fs::read_to_string(kept[0].path()).unwrap(), before);
    let made = std::fs::read_to_string(y.state().join("self/setup.json")).unwrap();
    assert!(!made.contains(KEY));

    // A second look has only Rust (where this machine lacks it) and the proof left.
    let s = Setup::open(&args, y.named()).unwrap();
    let at = Machine {
        cores: 8,
        memory_gb: 64,
        free_gb: 500,
    };
    let f = s.look(false, &at).await.unwrap();
    assert!(
        !f.todo.contains(&Part::Fork) && !f.todo.contains(&Part::Clone),
        "{:?}",
        f.lines
    );
    assert!(!f.todo.contains(&Part::Settings), "{:?}", f.lines);
    let forks = y
        .hub
        .st()
        .asked
        .iter()
        .filter(|a| a.starts_with("POST "))
        .count();
    assert_eq!(forks, 1, "one fork, asked for once");

    // Away: asked first, and a no changes nothing.
    let away = SelfSetupArgs {
        remove: true,
        ..y.args()
    };
    let with = y.text();
    let (code, _) = y.run(&away, &["n"]).await;
    assert_eq!((code, y.text()), (2, with));
    let (code, p) = y.run(&away, &["y"]).await;
    assert_eq!(code, 0, "{}", p.told);
    let (cfg, _) = Config::parse(&y.text()).unwrap();
    let (was, _) = Config::parse(&before).unwrap();
    assert_eq!(
        (cfg.self_improve, cfg.contribute, cfg.secrets),
        (was.self_improve, was.contribute, was.secrets)
    );
    assert!(!clone.exists() && !y.state().join("self/setup.json").exists());
    assert!(
        y.dir.path().join("hub/sailor/yard.git").exists(),
        "the fork is the person's"
    );
}

/// What was changed since stays, and so does a clone that holds work that was sent nowhere, unless he says so.
#[tokio::test]
async fn taking_away_leaves_what_is_not_the_setups_any_more() {
    let y = Yard::new().await;
    let args = y.args();
    y.parts(&args, &[Part::Fork, Part::Clone, Part::Settings])
        .await;
    std::fs::write(
        &y.config,
        y.text().replace("mode = \"act\"", "mode = \"off\""),
    )
    .unwrap();
    let clone = y.state().join("self/source");
    git(&clone, &["checkout", "-q", "-b", "self/20261014-mast"]);
    git(&clone, &["commit", "-q", "--allow-empty", "-m", "a fix"]);
    let away = SelfSetupArgs {
        remove: true,
        ..y.args()
    };
    let (code, p) = y
        .run(
            &SelfSetupArgs {
                yes: true,
                ..away.clone()
            },
            &[],
        )
        .await;
    assert_eq!(code, 2, "a yes to everything is no yes to this: {}", p.told);
    assert!(p.told.contains("self/20261014-mast") && clone.exists());
    let (code, p) = y.run(&away, &["y", "y"]).await;
    assert_eq!(code, 0, "{}", p.told);
    assert!(
        p.told.contains("stays: self.mode was changed since"),
        "{}",
        p.told
    );
    assert!(y.text().contains("mode = \"off\"") && !y.text().contains("fork"));
}

/// The maintainer's install: told what the three questions are there, and nothing is asked or changed.
#[tokio::test]
async fn an_install_that_joins_the_root_has_nothing_to_set_up() {
    let y = Yard::new().await;
    let own =
        "[self]\nmode = \"act\"\nrepo = \"/srv/ship\"\nremote = \"origin\"\ninstall = \"auto\"\n";
    std::fs::write(&y.config, own).unwrap();
    let (_, p) = y.run(&y.args(), &[]).await;
    assert!(
        p.told
            .contains("This install joins its fixes to the root itself"),
        "{}",
        p.told
    );
    assert!(
        p.told.contains("joined to main, after your one card")
            && p.told.contains("install = \"auto\"")
    );
    assert!(p.asked.is_empty() && y.hub.st().asked.is_empty());
    assert_eq!(y.text(), own);
}

/// A key is never kept in a variable, never written to a file by this setup, and what a key can do past the need is said.
#[tokio::test]
async fn the_key_is_never_put_where_others_read_it() {
    let y = Yard::new().await;
    let s = SelfSetupArgs {
        key: Some("env:GITHUB_TOKEN".into()),
        ..y.args()
    };
    let s = Setup::open(&s, y.named()).unwrap();
    let mut f = Found::default();
    s.look_at_github(&mut f, false).await.unwrap();
    assert!(
        f.stopped()
            && f.lines[0]
                .1
                .contains("given to every program Theseus starts"),
        "{:?}",
        f.lines
    );

    y.hub.st().scopes = Some("repo, delete_repo".into());
    let args = y.args();
    let s = Setup::open(&args, y.named()).unwrap();
    let mut f = Found::default();
    s.look_at_github(&mut f, false).await.unwrap();
    assert!(
        f.lines[0]
            .1
            .contains("MORE than it needs: repo, delete_repo"),
        "{:?}",
        f.lines
    );

    // No 1Password in this config: it says where a key could go, and takes none.
    let args = SelfSetupArgs {
        key: None,
        ..y.args()
    };
    let mut s = Setup::open(&args, y.named()).unwrap();
    let mut p = Person {
        answers: vec![KEY],
        ..Default::default()
    };
    assert!(s.take_key(&mut p).await.unwrap().is_none());
    assert!(
        p.asked.is_empty() && p.told.contains("writes no key to a file"),
        "{}",
        p.told
    );
}

/// A folder that is not the setup's, and a repository of the fork's name that is no fork, are left alone.
#[tokio::test]
async fn what_is_in_the_way_is_not_touched() {
    let y = Yard::new().await;
    let dir = y.dir.path().join("mine");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("letter.txt"), "keep me").unwrap();
    git(
        &y.dir.path().join("hub"),
        &["init", "-q", "--bare", "sailor/yard.git"],
    );
    let args = SelfSetupArgs {
        dir: Some(dir.clone()),
        ..y.args()
    };
    let s = Setup::open(&args, y.named()).unwrap();
    let f = s
        .look(
            false,
            &Machine {
                cores: 8,
                memory_gb: 64,
                free_gb: 500,
            },
        )
        .await
        .unwrap();
    let said: Vec<&str> = f
        .lines
        .iter()
        .filter(|l| l.0 == Mark::Stop)
        .map(|l| l.1.as_str())
        .collect();
    assert_eq!(said.len(), 2, "{:?}", f.lines);
    assert!(said[0].contains("is no fork of ship/yard") && said[1].contains("it is not touched"));
    assert_eq!(
        std::fs::read_to_string(dir.join("letter.txt")).unwrap(),
        "keep me"
    );
}
