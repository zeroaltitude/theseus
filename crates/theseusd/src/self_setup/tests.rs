//! The setup against a made-up root: a bare repository, and the stand-in for GitHub. Rust and the proof build are not
//! here (a machine of its own proves those); what is asked, written, kept and taken away is.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::steps::{git_says, unsent};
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
    "# my own words\n[server]\nstate_dir = \"STATE\"\n\n[self]\n# off for now\nmode = \"off\"\n\n[secrets]\nanthropic_api_key = \"env:MODEL\"\n";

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
        use std::os::unix::fs::PermissionsExt as _;
        let own = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(dir.path().join("key"), own).unwrap();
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
        assert_ne!(s.go(&mut p, f, false).await.unwrap(), 2, "{}", p.told);
        p
    }
}

/// A machine that is large enough, whatever the test runs on.
const LARGE: Machine = Machine {
    cores: 8,
    memory_gb: 64,
    free_gb: 500,
};

fn step<'a>(p: &'a Plan, id: &str) -> &'a Step {
    p.steps
        .iter()
        .find(|s| s.name == id)
        .unwrap_or_else(|| panic!("no step {id}: {:?}", p.steps))
}

/// A look changes nothing: no file, no request but reads. It is the same plan in words and as JSON, holds no key, and
/// what is the person's own is marked so, with the words for them.
#[tokio::test]
async fn a_look_shows_everything_and_changes_nothing() {
    let y = Yard::new().await;
    let before = y.text();
    let args = y.args();
    let s = Setup::open(&args, y.named()).unwrap();
    let p = s.look(false, &LARGE).await.unwrap().plan();
    for (id, does) in [
        (
            "key",
            "signed in to GitHub as sailor (the key can do public_repo)",
        ),
        (
            "fork",
            "a fork of ship/yard in your account, as sailor/yard",
        ),
        ("clone", "a clone of the shared Theseus in "),
        ("proof", "a proof: one build and the short tests"),
        ("settings", "contribute.fork = \"sailor/yard\""),
    ] {
        assert!(step(&p, id).does.contains(does), "{id}: {:?}", step(&p, id));
    }
    assert_eq!(step(&p, "key").state, State::Done);
    assert_eq!(step(&p, "fork").state, State::ToDo);
    let text = p.text() + &serde_json::to_string(&p).unwrap();
    assert!(!text.contains(KEY));

    // Without a key: the key is the person's, and nothing else of theirs comes first.
    let args = SelfSetupArgs {
        key: None,
        ..y.args()
    };
    let s = Setup::open(&args, y.named()).unwrap();
    let f = s.look(false, &LARGE).await.unwrap();
    let p = f.plan();
    let key = step(&p, "key");
    assert_eq!(key.state, State::Yours);
    assert_eq!(key.run.as_deref(), Some("theseus self setup"));
    assert!(key
        .say
        .as_ref()
        .unwrap()
        .contains("No agent makes, sees or passes it on"));
    assert!(
        !blocked(&f.steps),
        "the clone, Rust and the proof do not wait for it"
    );

    for json in [false, true] {
        let args = SelfSetupArgs {
            plan: true,
            json,
            ..y.args()
        };
        let (code, p) = y.run(&args, &[]).await;
        assert_eq!((code, p.asked.len()), (0, 0));
        if json {
            serde_json::from_str::<Plan>(&p.told).unwrap();
        }
    }
    assert_eq!(y.text(), before);
    assert!(!y.state().exists());
    assert!(y.hub.st().asked.iter().all(|a| a.starts_with("GET ")));
}

/// `--apply` does the plan it was given and no other: one that moved on is refused, and nothing is changed.
#[tokio::test]
async fn doing_a_plan_that_moved_on_changes_nothing() {
    let y = Yard::new().await;
    let before = y.text();
    let args = SelfSetupArgs {
        apply: Some("0123456789abcdef".into()),
        ..y.args()
    };
    let (code, p) = y.run(&args, &["y", "y"]).await;
    assert_eq!((code, p.asked.len()), (2, 0));
    assert!(p.told.contains("not the plan any more"), "{}", p.told);
    assert!(y.text() == before && !y.state().exists());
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
    let f = s.look(false, &LARGE).await.unwrap();
    assert!(
        !f.todo.contains(&Part::Fork) && !f.todo.contains(&Part::Clone),
        "{:?}",
        f.steps
    );
    assert!(!f.todo.contains(&Part::Settings), "{:?}", f.steps);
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
    // With no question asked, the work that was sent nowhere is the person's to give up.
    let look = SelfSetupArgs {
        plan: true,
        json: true,
        ..away.clone()
    };
    let (_, p) = y.run(&look, &[]).await;
    let plan: Plan = serde_json::from_str(&p.told).unwrap();
    assert!(step(&plan, "unsent").does.contains("self/20261014-mast"));
    let (code, p) = y
        .run(
            &SelfSetupArgs {
                apply: Some(plan.id),
                ..away.clone()
            },
            &[],
        )
        .await;
    assert_eq!(code, 3, "{}", p.told);
    assert!(p.told.contains("theseus self setup --remove") && clone.exists());
    let (code, p) = y.run(&away, &["y", "y"]).await;
    assert_eq!(code, 0, "{}", p.told);
    assert!(
        p.told.contains("self.mode was changed since, so it stays"),
        "{}",
        p.told
    );
    assert!(y.text().contains("mode = \"off\"") && !y.text().contains("fork"));
}

/// What a refused push of a project's main tells a person to do: with `repo` out of the settings, the setup makes a fork.
#[tokio::test]
async fn a_checkout_taken_out_of_the_settings_leaves_a_whole_setup_to_do() {
    let y = Yard::new().await;
    let own = y
        .text()
        .replace("mode = \"off\"", "mode = \"act\"\nrepo = \"/yard\"");
    std::fs::write(&y.config, &own).unwrap();
    let look = SelfSetupArgs {
        plan: true,
        json: true,
        ..y.args()
    };
    let has = |p: Person, name: &str| {
        let plan: Plan = serde_json::from_str(&p.told).unwrap();
        plan.steps.iter().any(|s| s.name == name)
    };
    assert!(has(y.run(&look, &[]).await.1, "joined"));
    std::fs::write(&y.config, own.replace("repo = \"/yard\"\n", "")).unwrap();
    // Whatever this machine has room for: on a large one, a fork is what is planned.
    assert!(!has(y.run(&look, &[]).await.1, "joined"));
    let s = Setup::open(&look, y.named()).unwrap();
    let plan = s.look(false, &LARGE).await.unwrap().plan();
    assert!(plan.steps.iter().any(|s| s.name == "fork"));
}

/// The maintainer's install: told what the three questions are there, and nothing is asked or changed.
#[tokio::test]
async fn an_install_that_joins_the_root_has_nothing_to_set_up() {
    let y = Yard::new().await;
    let own =
        "[self]\nmode = \"act\"\nrepo = \"/srv/ship\"\nremote = \"origin\"\ninstall = \"auto\"\n[secrets]\nanthropic_api_key = \"env:MODEL\"\n";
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
        blocked(&f.steps)
            && f.steps[0]
                .step
                .does
                .contains("given to every program Theseus starts"),
        "{:?}",
        f.steps
    );

    y.hub.st().scopes = Some("repo, delete_repo".into());
    let args = y.args();
    let s = Setup::open(&args, y.named()).unwrap();
    let mut f = Found::default();
    s.look_at_github(&mut f, false).await.unwrap();
    assert!(
        f.steps[0]
            .step
            .does
            .contains("MORE than it needs: repo, delete_repo"),
        "{:?}",
        f.steps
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
    let f = s.look(false, &LARGE).await.unwrap();
    assert!(blocked(&f.steps));
    let p = f.plan();
    assert!(step(&p, "fork").does.contains("is no fork of ship/yard"));
    assert!(step(&p, "clone").does.contains("it is not touched"));
    assert_eq!(
        std::fs::read_to_string(dir.join("letter.txt")).unwrap(),
        "keep me"
    );
}

/// What stands where the setup works and is not its own stays: a folder of the old name, a list that does not read, and
/// a config that was changed while it ran.
#[tokio::test]
async fn it_writes_over_nothing_it_did_not_make() {
    let y = Yard::new().await;
    let args = y.args();
    let theirs = y.state().join("self/.source.part");
    std::fs::create_dir_all(&theirs).unwrap();
    std::fs::write(theirs.join("letter.txt"), "keep me").unwrap();
    y.parts(&args, &[Part::Fork, Part::Clone]).await;
    assert!(theirs.join("letter.txt").exists());
    let made = Made::read(&y.state()).unwrap();
    assert!(made.clone.is_some() && made.scratch.is_empty());

    let mut s = Setup::open(&args, y.named()).unwrap();
    let mut f = Found::default();
    s.look_at_github(&mut f, false).await.unwrap();
    std::fs::write(&y.config, format!("{}# one more word\n", y.text())).unwrap();
    let mut p = Person::default();
    let e = s.settings(&mut p, &f, false).unwrap_err();
    assert!(
        format!("{e:#}").contains("was changed while this ran"),
        "{e:#}"
    );
    assert!(y.text().ends_with("# one more word\n") && !y.text().contains("fork"));

    // A folder that came to a scratch folder's name is not that folder.
    let mut s = Setup::open(&args, y.named()).unwrap();
    let theirs = y.dir.path().join("theirs");
    std::fs::create_dir(&theirs).unwrap();
    s.made.scratch.push(Scratch {
        at: theirs.clone(),
        inode: 1,
        device: 1,
    });
    s.sweep().unwrap();
    assert!(theirs.exists() && s.made.scratch.is_empty());

    let list = y.state().join("self/setup.json");
    std::fs::write(&list, "not a list").unwrap();
    let e = Setup::open(&args, y.named()).err().unwrap();
    assert!(format!("{e:#}").contains("does not read"), "{e:#}");
    assert_eq!(std::fs::read_to_string(&list).unwrap(), "not a list");
    std::fs::write(&list, "{}").unwrap();
    assert!(
        Setup::open(&args, y.named()).is_err(),
        "a list of something else"
    );
}

/// A key is sent to GitHub or to a stand-in on this machine, never to an address somebody typed.
#[tokio::test]
async fn a_key_goes_to_no_other_address() {
    let y = Yard::new().await;
    let args = SelfSetupArgs {
        endpoint: Some("https://api.github.example".into()),
        ..y.args()
    };
    let e = Setup::open(&args, y.named()).err().unwrap();
    assert!(
        format!("{e:#}").contains("not a stand-in on this machine"),
        "{e:#}"
    );
}

/// A real key is never sent to a stand-in, whoever named it.
#[tokio::test]
async fn a_stand_in_is_sent_no_real_key() {
    let y = Yard::new().await;
    std::fs::write(y.dir.path().join("key"), "ghp_a_key_that_is_not_made_up").unwrap();
    let args = y.args();
    let s = Setup::open(&args, y.named()).unwrap();
    let mut f = Found::default();
    let e = s.look_at_github(&mut f, false).await.unwrap_err();
    assert!(
        format!("{e:#}").contains("this one was sent nowhere"),
        "{e:#}"
    );
    assert!(y.hub.st().asked.is_empty());
}

/// Work that a branch list does not show is work all the same.
#[tokio::test]
async fn a_commit_of_no_branch_and_an_ignored_file_are_work() {
    let y = Yard::new().await;
    let args = y.args();
    y.parts(&args, &[Part::Fork, Part::Clone, Part::Settings])
        .await;
    let clone = y.state().join("self/source");
    // What the proof's tests leave behind is nobody's work; anything else is, in `target` too.
    std::fs::write(clone.join(".git/info/exclude"), "notes.txt\n/target\n").unwrap();
    let report = clone.join("target/nextest/default");
    std::fs::create_dir_all(&report).unwrap();
    std::fs::write(report.join("junit.xml"), "<testsuites/>").unwrap();
    assert!(unsent(&clone).is_empty());
    std::fs::write(clone.join("target/fix.patch"), "mine").unwrap();
    assert!(!unsent(&clone).is_empty());
    std::fs::remove_file(clone.join("target/fix.patch")).unwrap();
    std::fs::write(clone.join("notes.txt"), "mine").unwrap();
    git(&clone, &["checkout", "-q", "--detach"]);
    git(&clone, &["commit", "-q", "--allow-empty", "-m", "a try"]);
    let look = SelfSetupArgs {
        plan: true,
        json: true,
        remove: true,
        ..y.args()
    };
    let (_, p) = y.run(&look, &[]).await;
    let plan: Plan = serde_json::from_str(&p.told).unwrap();
    let does = &step(&plan, "unsent").does;
    assert!(
        does.contains("ignored files") && does.contains("commits of its own"),
        "{does}"
    );
}

/// A Theseus that is not running cannot say whether self-improvement was let loose: its settings wait.
#[tokio::test]
async fn settings_wait_while_the_switch_is_not_known() {
    let y = Yard::new().await;
    let args = y.args();
    std::fs::create_dir_all(y.state().join("store")).unwrap();
    let s = Setup::open(&args, y.named()).unwrap();
    let f = s.look(false, &LARGE).await.unwrap();
    assert!(!f.todo.contains(&Part::Settings) && f.todo.contains(&Part::Clone));
    let own = f.plan();
    assert_eq!(step(&own, "settings").state, State::Yours);
}

/// A fix is read by a second model before it counts, so a setup that finds one model names another: a profile there is,
/// else one it adds, of the same provider; and where it can do neither, it says whose step that is.
#[tokio::test]
async fn a_second_model_is_seen_to_or_asked_for() {
    let cases = [
        ("", Some(("reviewer", true))),
        ("[profiles.first]\nmodel = \"claude-sonnet-5-6\"\n[profiles.opus]\nmodel = \"claude-opus-5-6\"\n", Some(("opus", false))),
        ("[profiles.yard]\nprovider = \"yard\"\nmodel = \"claude-opus-5-6\"\n[providers.yard]\napi_base = \"https://yard.invalid\"\napi_key_secret = \"anthropic_api_key\"\n", Some(("reviewer", true))),
        ("[model]\napi_base = \"https://proxy.invalid\"\n", None),
        // The profile that builds is the one that is live, whatever the default is.
        ("[model]\nlive = \"opus\"\n[profiles.opus]\nmodel = \"claude-opus-5-6\"\n", Some(("default", false))),
        // A name in use keeps its provider: the fix goes to no provider the person does not build with.
        ("[profiles.reviewer]\nprovider = \"yard\"\nmodel = \"claude-opus-5-6\"\n[providers.yard]\napi_base = \"https://yard.invalid\"\napi_key_secret = \"anthropic_api_key\"\n", Some(("reviewer-2", true))),
    ];
    for (more, want) in cases {
        let y = Yard::new().await;
        let was = y.text() + more;
        std::fs::write(&y.config, &was).unwrap();
        let args = y.args();
        y.parts(&args, &[Part::Fork, Part::Clone, Part::Settings])
            .await;
        let now = y.text();
        let (cfg, _) = Config::parse(&now).unwrap();
        let named = cfg.self_improve.reviewer_profile.as_deref();
        assert_eq!(named, want.map(|w| w.0), "{more}");
        assert_eq!(
            named.is_some_and(|n| now.contains(&format!("[profiles.{n}]"))
                && !was.contains(&format!("[profiles.{n}]"))),
            want.is_some_and(|w| w.1),
            "{now}"
        );
        let look = SelfSetupArgs {
            plan: true,
            json: true,
            ..y.args()
        };
        let (_, p) = y.run(&look, &[]).await;
        let plan: Plan = serde_json::from_str(&p.told).unwrap();
        assert_eq!(
            plan.steps.iter().any(|s| s.name == "reviewer"),
            want.is_none()
        );
        assert_eq!(
            step(&plan, "settings").state,
            State::Done,
            "a second look asks for nothing"
        );
        // Nobody is asked to start what could let no fix through.
        assert_eq!(plan.steps.iter().any(|s| s.name == "start"), want.is_some());
        // And it goes as it came.
        let back = SelfSetupArgs {
            remove: true,
            ..y.args()
        };
        y.run(&back, &["y", "y"]).await;
        assert_eq!(y.text(), was, "{more}");
    }
}

/// A config that said nothing of self-improvement says nothing of it again, byte for byte.
#[tokio::test]
async fn a_small_config_comes_back_as_it_was() {
    let y = Yard::new().await;
    let state = y.state();
    let was = format!(
        "# mine\n[server]\nstate_dir = \"{}\"\n[secrets]\nanthropic_api_key = \"env:MODEL\"\n",
        state.display()
    );
    std::fs::write(&y.config, &was).unwrap();
    let args = y.args();
    y.parts(&args, &[Part::Fork, Part::Clone, Part::Settings])
        .await;
    assert!(y.text().contains("[self]") && y.text().contains("[contribute]"));
    let back = SelfSetupArgs {
        remove: true,
        ..y.args()
    };
    y.run(&back, &["y", "y"]).await;
    assert_eq!(y.text(), was);
}

/// A reviewer the person names is theirs, also where the setup had named another before.
#[tokio::test]
async fn the_persons_own_reviewer_is_left_alone() {
    let y = Yard::new().await;
    let args = y.args();
    y.parts(&args, &[Part::Fork, Part::Clone, Part::Settings])
        .await;
    let own = y.text().replace(
        "reviewer_profile = \"reviewer\"",
        "reviewer_profile = \"mine\"",
    ) + "\n[profiles.mine]\nmodel = \"claude-fable-5-2\"\n";
    std::fs::write(&y.config, &own).unwrap();
    let s = Setup::open(&args, y.named()).unwrap();
    assert_eq!(s.reviewer(), reviewer::Reviewer::There);
    // One that is the model which builds reads nothing: the setup says so and changes nothing.
    std::fs::write(
        &y.config,
        own.replace("claude-fable-5-2", "claude-sonnet-5-6"),
    )
    .unwrap();
    let s = Setup::open(&args, y.named()).unwrap();
    assert_eq!(s.reviewer(), reviewer::Reviewer::None);
}

/// A reviewer at another provider is said, not changed; and a profile this setup added that the person has changed
/// since stays whole when the rest goes.
#[tokio::test]
async fn a_reviewer_that_moved_is_said_and_one_that_was_changed_stays_whole() {
    let yard = "[providers.yard]\napi_base = \"https://yard.invalid\"\napi_key_secret = \"anthropic_api_key\"\n";
    let y = Yard::new().await;
    let args = y.args();
    let more = format!("[model]\nlive = \"opus\"\n[profiles.opus]\nprovider = \"anthropic\"\nmodel = \"claude-opus-5-6\"\n{yard}");
    std::fs::write(&y.config, y.text() + &more).unwrap();
    y.parts(&args, &[Part::Fork, Part::Clone, Part::Settings])
        .await;
    assert!(y.text().contains("reviewer_profile = \"default\""));
    // The default profile moves to another provider: that is said, and it is the person's to change.
    let moved = y.text().replace(
        "live = \"opus\"\n",
        "live = \"opus\"\nprovider = \"yard\"\n",
    );
    std::fs::write(&y.config, &moved).unwrap();
    let s = Setup::open(&args, y.named()).unwrap();
    assert_eq!(
        s.reviewer(),
        reviewer::Reviewer::Elsewhere(["default".into(), "yard".into()])
    );
    let look = SelfSetupArgs {
        plan: true,
        json: true,
        ..y.args()
    };
    let (_, p) = y.run(&look, &[]).await;
    let plan: Plan = serde_json::from_str(&p.told).unwrap();
    assert!(step(&plan, "reviewer").does.contains("at yard"));
    assert_eq!(y.text(), moved);

    let y = Yard::new().await;
    let args = y.args();
    y.parts(&args, &[Part::Fork, Part::Clone, Part::Settings])
        .await;
    let own = y.text().replace(
        "model = \"claude-opus-5-6\"",
        "model = \"claude-fable-5-2\"",
    );
    std::fs::write(&y.config, &own).unwrap();
    let away = SelfSetupArgs {
        remove: true,
        ..y.args()
    };
    let (_, p) = y.run(&away, &["y", "y"]).await;
    assert!(p.told.contains("profiles.reviewer"), "{}", p.told);
    let now = y.text();
    assert!(
        now.contains("provider = \"anthropic\"") && now.contains("claude-fable-5-2"),
        "{now}"
    );
    assert!(!now.contains("reviewer_profile"), "{now}");
}

/// Before he starts it he is told what it may cost: the lines that tell him, and where it stops, by the multiple his settings
/// name; and that nothing stops it where they name none.
#[tokio::test]
async fn the_start_says_the_lines_and_the_real_stop() {
    let cases: [(&str, &str, &[&str]); 4] = [
        (
            "",
            "",
            &[
                "$10.00",
                "$30.00",
                "stops at $100",
                "$300 a day",
                "10 times",
            ],
        ),
        (
            "[kernel]\nspend_limit_hard_multiple = 5\n",
            "[self.budget]\nbranch_usd = 100.0\nday_usd = 300.0\n",
            &["$100", "$300", "stops at $500", "$1500 a day", "5 times"],
        ),
        (
            "[kernel]\nspend_limit_hard_multiple = 1\n",
            "",
            &["stops at $10.00", "$30.00 a day"],
        ),
        (
            "[kernel]\nspend_limit_hard_multiple = 0\n",
            "",
            &["$10.00", "$30.00", "no hard stop"],
        ),
    ];
    for (kernel, budget, want) in cases {
        let y = Yard::new().await;
        let more = format!("[model]\nlive = \"opus\"\n[profiles.opus]\nmodel = \"claude-opus-5-6\"\n{kernel}{budget}");
        std::fs::write(&y.config, y.text() + &more).unwrap();
        y.parts(&y.args(), &[Part::Fork, Part::Clone, Part::Settings])
            .await;
        let look = SelfSetupArgs {
            plan: true,
            json: true,
            ..y.args()
        };
        let (_, p) = y.run(&look, &[]).await;
        let plan: Plan = serde_json::from_str(&p.told).unwrap();
        let said = serde_json::to_string(step(&plan, "start")).unwrap();
        for w in want {
            assert!(said.contains(w), "{kernel}: {w}: {said}");
        }
        assert_eq!(said.contains("stops at"), !kernel.contains("= 0"), "{said}");
    }
}
