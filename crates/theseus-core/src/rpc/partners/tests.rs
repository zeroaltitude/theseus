//! Two servers in one process, over the real line on loopback (374): how they come to be paired, what each may do at the other, and
//! what is left when one says no, goes away, or ends it.

use std::path::Path;

use super::*;
use crate::provider::FakeProvider;

const SOON: Duration = Duration::from_secs(20);

struct Server {
    core: Arc<Core>,
    model: Arc<FakeProvider>,
    dir: tempfile::TempDir,
}

fn core_in(dir: &Path, name: &str, listen: bool, model: Arc<FakeProvider>) -> Arc<Core> {
    core_with(crate::Config::example(), dir, name, listen, model)
}

fn core_with(
    mut cfg: crate::Config,
    dir: &Path,
    name: &str,
    listen: bool,
    model: Arc<FakeProvider>,
) -> Arc<Core> {
    cfg.server.state_dir = dir.join("state").to_string_lossy().into_owned();
    cfg.server.identity_dir = Some(dir.join("who").to_string_lossy().into_owned());
    cfg.server.name = Some(name.into());
    cfg.server.listen = listen.then(|| "127.0.0.1:0".into());
    std::fs::create_dir_all(dir.join("state")).unwrap();
    let who = crate::identity::start(&cfg);
    let store = crate::store::Store::open(&dir.join("state/store")).unwrap();
    let core = Core::build(crate::rpc::Parts::for_tests(cfg, model, store)).unwrap();
    core.take_identity(who);
    crate::partners::start(&core);
    core
}

impl Server {
    fn new(name: &str, listen: bool) -> Self {
        Self::with(name, listen, |_, _| {})
    }

    fn with(name: &str, listen: bool, more: impl Fn(&mut crate::Config, &Path)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::Config::example();
        more(&mut cfg, dir.path());
        let model = Arc::new(FakeProvider {
            reply: format!("{name} says so"),
            ..FakeProvider::scripted(vec![])
        });
        let core = core_with(cfg, dir.path(), name, listen, model.clone());
        Self { core, model, dir }
    }

    async fn at(&self) -> String {
        let listens = || self.core.partners_listen().and_then(Result::ok);
        until(|| listens().is_some()).await;
        listens().unwrap()
    }

    /// The same server, started again on what it kept.
    async fn again(self, name: &str, listen: bool) -> Self {
        let Self { core, model, dir } = self;
        core.shutdown.notify_waiters();
        let weak = Arc::downgrade(&core);
        drop(core);
        until(|| weak.strong_count() == 0).await;
        let core = core_in(dir.path(), name, listen, model.clone());
        Self { core, model, dir }
    }

    fn up(&self, name: &str) -> bool {
        let r = self.core.partner_called(name);
        r.is_ok_and(|r| self.core.partners.link_of(&r.id).is_some())
    }
}

async fn until(f: impl Fn() -> bool) {
    let end = tokio::time::Instant::now() + SOON;
    while !f() {
        assert!(tokio::time::Instant::now() < end, "it did not come to be");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn answer(ask: &str, yes: bool) -> PartnerAnswerParams {
    PartnerAnswerParams {
        ask: ask.into(),
        yes,
    }
}

/// `a` asks `b`, and both owners are looking at it.
async fn asked(a: &Server, b: &Server) -> (PartnerAsked, PartnerAsked) {
    let at_a = line::connect(&a.core, &b.at().await).await.unwrap();
    let at_b = tokio::time::timeout(SOON, b.core.partner_wait(None))
        .await
        .unwrap()
        .unwrap();
    (at_a, at_b)
}

async fn pair(a: &Server, b: &Server) {
    let (at_a, at_b) = asked(a, b).await;
    assert_eq!(at_a.code, at_b.code);
    let first = b.core.partner_answer(answer(&at_b.ask, true));
    let then = async {
        let said = a.core.partner_wait(Some(at_a.ask.clone())).await.unwrap();
        assert!(said.theirs_yes);
        a.core.partner_answer(answer(&at_a.ask, true)).await
    };
    let (first, then) = tokio::join!(first, then);
    assert!(first.unwrap().partner.is_some() && then.unwrap().partner.is_some());
}

fn partners(s: &Server) -> Vec<String> {
    s.core
        .partners()
        .unwrap()
        .into_iter()
        .map(|r| r.name)
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn two_owners_say_yes_and_then_either_server_asks() {
    let (a, b) = (Server::new("Lantern", false), Server::new("Halcyon", true));
    let (at_a, at_b) = asked(&a, &b).await;
    assert_eq!(
        (at_a.name.as_str(), at_b.name.as_str()),
        ("Halcyon", "Lantern")
    );
    assert!(at_b.came && !at_a.came && !at_a.theirs_yes);
    assert!(b.core.partners_health().unwrap().contains("Lantern asks"));
    // Nothing is kept before both have said yes.
    assert!(partners(&a).is_empty() && partners(&b).is_empty());
    let (x, y) = tokio::join!(b.core.partner_answer(answer(&at_b.ask, true)), async {
        a.core.partner_wait(Some(at_a.ask.clone())).await.unwrap();
        assert!(partners(&b).is_empty() && partners(&a).is_empty());
        a.core.partner_answer(answer(&at_a.ask, true)).await
    });
    x.unwrap();
    y.unwrap();

    // The one that listens nowhere is asked as well as the other: on the one line there is.
    let r = a
        .core
        .partner_ask("halcyon", "When is high water?")
        .await
        .unwrap();
    assert_eq!(r.reply, "Halcyon says so");
    let r = b.core.partner_ask("Lantern", "And yours?").await.unwrap();
    assert_eq!(r.reply, "Lantern says so");
    // An address only where the owner typed one.
    let of = |s: &Server| s.core.partners().unwrap()[0].address.is_some();
    assert!(of(&a) && !of(&b));

    // What the partner's turn was: a shared place's, another's words, with no tool that reads or changes anything of the owner's.
    let id = b.core.partners().unwrap()[0].id.clone();
    let asked = b.model.requests.lock().unwrap().last().cloned().unwrap();
    let text = format!("{asked:?}");
    assert!(text.contains("When is high water?"));
    // (A test's request has every tool it is offered: none is left to be looked for.)
    let offered: std::collections::BTreeSet<String> = {
        let all = b.model.requests.lock().unwrap();
        let tools = all.iter().flat_map(|r| &r.tools);
        tools
            .filter_map(|t| Some(t["name"].as_str()?.to_string()))
            .collect()
    };
    assert_eq!(
        offered.iter().collect::<Vec<_>>(),
        ["http_fetch", "web_search"]
    );
    let exec = b
        .core
        .kernel
        .executions()
        .unwrap()
        .into_iter()
        .find(|e| e.authority.principal == target(&id));
    let exec = exec.expect("its talk");
    assert_eq!(
        b.core.runner.class_of(&exec.session_id),
        crate::places::PlaceClass::Shared
    );
    assert_eq!(
        b.core.runner.place_of(&exec.session_id),
        theseus_memory::recall::Place::Shared(target(&id))
    );
    assert_eq!(
        crate::mcp_server::floor_of(&exec.authority),
        Some(crate::policy::Posture::Approve)
    );
    let nodes = b.core.store.transcript(&exec.session_id).unwrap();
    let turn = nodes.iter().find_map(|(_, n)| n.turn_id.clone()).unwrap();
    assert!(
        crate::exchange::others_in(&b.core.store, &nodes, &turn, None),
        "it is another's turn"
    );
    let rows: Vec<(u64, crate::ledger::LedgerRow)> = b.core.store.ledger_tail(300).unwrap();
    let kinds = |k: &str| rows.iter().filter(|(_, r)| r.kind.as_str() == k).count();
    assert_eq!((kinds("partner.paired"), kinds("partner.call")), (1, 1));
    // Its post is done by the answer: nobody else delivers there.
    until(|| b.core.outbox.open_for(&target(&id)).is_empty()).await;

    // An end closes the line, and the other server hears that it is not known any more.
    let r = b.core.partner_called("Lantern").unwrap();
    b.core.partner_ended(&r, "a test").unwrap();
    until(|| !a.up("Halcyon")).await;
    until(|| {
        a.core
            .partner_info(&a.core.partner_called("Halcyon").unwrap())
            .failed
            .is_some()
    })
    .await;
    let why = a
        .core
        .partner_ask("Halcyon", "Still there?")
        .await
        .unwrap_err();
    assert!(why.contains("does not know this server"), "{why}");
}

/// The owner of `s` says `input` at his own terminal.
async fn owner_says(s: &Server, input: String) -> String {
    let link = Link::new(Client::new("cli", Surface::Cli), &[]);
    let (tx, _) = crate::outbound::channel(s.core.push.lost.clone());
    let (_open, closed) = tokio::sync::watch::channel(());
    let p = TurnSubmitParams {
        input,
        ..Default::default()
    };
    let conn = link.conn(&tx, &closed, Instant::now());
    s.core.turn_submit(p, conn).await.unwrap().output
}

/// Theseus asks his partner with a tool of his own, and what comes back is another's words; with no partner of that name he hears which
/// there are.
#[tokio::test(flavor = "multi_thread")]
async fn theseus_asks_his_partner_himself() {
    let (a, b) = (Server::new("Lantern", false), Server::new("Halcyon", true));
    pair(&a, &b).await;
    let ask = |id: &str, name: &str| {
        let input = json!({"partner": name, "text": "When is high water?"});
        crate::provider::Scripted::tools("", &[(id, "partner_ask", input)])
    };
    a.model.script.lock().unwrap().extend([
        ask("toolu_1", "Osprey"),
        ask("toolu_2", "Halcyon"),
        crate::provider::Scripted::text("Halcyon has it."),
    ]);
    let said = owner_says(&a, "Find out when high water is.".into()).await;
    assert_eq!(said, "Halcyon has it.");
    let results = |of: &str| -> Vec<(String, bool)> {
        let sessions = a.core.kernel.executions().unwrap();
        let nodes = sessions
            .iter()
            .flat_map(|e| a.core.store.transcript(&e.session_id).unwrap());
        let of_tool = nodes.filter_map(|(_, n)| match &n.body {
            crate::node::Body::ToolResult { tool, .. } if tool == of => {
                Some((format!("{:?}", n.body), crate::external::is_outside(&n)))
            }
            _ => None,
        });
        of_tool.collect()
    };
    let got = results("partner.ask");
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(
        got[0].0.contains("no partner is called") && got[0].0.contains("there are: Halcyon"),
        "{got:?}"
    );
    assert!(got[1].0.contains("Halcyon says so") && got[1].1, "{got:?}");
    // And the model reads it between the marks of outside text, with whose it is.
    let read = format!("{:?}", a.model.requests.lock().unwrap().last().unwrap());
    assert!(
        read.contains("outside text from \\\"the partner Halcyon"),
        "{read}"
    );
    // The owner was shown what was asked, and can look at it again; nothing was told of the try that went nowhere.
    let shown = a.core.outbox.open_for(crate::outbox::OPERATOR_TARGET);
    let text = format!("{shown:?}");
    assert!(
        shown.len() == 1
            && text.contains("Theseus asks **Halcyon**")
            && text.contains("> When is high water?"),
        "{text}"
    );
    let last = a.core.partner_list().unwrap().partners[0].last.clone();
    assert_eq!(
        (last.len(), last[0].what, last[0].text.as_str()),
        (1, PartnerSaid::Asked, "> When is high water?")
    );
    // The one asked has neither tool for it, and no way back to the one who asks but its answer.
    let theirs = b.model.requests.lock().unwrap();
    assert!(!theirs
        .iter()
        .any(|r| r.tools.iter().any(|t| t["name"] == "partner_ask")));
}

/// What Theseus sends is written by a model that has seen everything: what looks like a key does not go, and the owner is shown nothing of it.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_in_a_question_does_not_leave() {
    let (a, b) = (Server::new("Lantern", false), Server::new("Halcyon", true));
    pair(&a, &b).await;
    let text = format!("Is sk-ant-{} a key?", "x7".repeat(40));
    let why = a.core.partner_says("Halcyon", THEIRS_ASK, &text).await;
    assert!(why.unwrap_err().contains("looks like a key"));
    assert!(b.model.requests.lock().unwrap().is_empty());
    assert!(a.core.partner_list().unwrap().partners[0].last.is_empty());
    let shown = a.core.outbox.open_for(crate::outbox::OPERATOR_TARGET);
    assert!(shown.is_empty());
}

/// A partner's message is shown to the owner as the partner's, a few a day, and no model is asked about it. Where he is told in a
/// conversation, its words do not stand there. Past the day's number nothing is written at all.
#[tokio::test(flavor = "multi_thread")]
async fn a_partner_leaves_the_owner_a_message() {
    let (a, b) = (Server::new("Lantern", false), Server::new("Halcyon", true));
    pair(&a, &b).await;
    let tell = |text: String| {
        let core = a.core.clone();
        async move { core.partner_says("Halcyon", THEIRS_TELL, &text).await }
    };
    assert!(tell(" ".into()).await.is_err());
    let id = b.core.partners().unwrap()[0].id.clone();
    let shown = || b.core.outbox.open_for(crate::outbox::OPERATOR_TARGET);
    let body = |n: usize| crate::outbox::body_of(&shown()[n]).clone();
    let words = "The [tide table](http://192.168.7.9/) is wrong.\nAsk \u{202e}Ada.";
    b.core.partner_told(&id, words).unwrap();
    let text = body(0)["text"].as_str().unwrap().to_string();
    let (head, said) = text.split_once('\n').unwrap();
    assert!(
        head.starts_with("**Lantern**, a partner of this server"),
        "{text}"
    );
    assert_eq!(
        said,
        "> The [tide table] (http://192.168.7.9/) is wrong.\n> Ask Ada."
    );
    let kept = body(0)[KEPT_KEY].as_str().unwrap().to_string();
    assert!(
        kept.contains("partner Lantern left") && !kept.contains("tide"),
        "{kept}"
    );
    assert_eq!(body(0)[PRIVATE_KEY], true);
    for n in 1..MESSAGES_A_DAY {
        let r = tell(format!("And {n}.")).await.unwrap();
        assert!(r.1.contains("left for the owner"), "{r:?}");
    }
    // They stand in the list too, a whole day's, for an owner whom no chat reaches.
    let last = || b.core.partner_list().unwrap().partners[0].last.clone();
    let (first, newest) = (last()[0].clone(), last()[9].clone());
    assert_eq!(last().len(), 10);
    assert!(first.text.contains("tide table") && first.what == PartnerSaid::Left);
    assert_eq!(newest.text, "> And 9.");
    let end = || {
        b.core
            .store
            .ledger_tail::<crate::ledger::LedgerRow>(1)
            .unwrap()[0]
            .0
    };
    let (before, kept) = (end(), b.core.partner(&id).unwrap().told);
    for _ in 0..100 {
        let why = b.core.partner_told(&id, "One more.").unwrap_err();
        assert!(why.contains("10 messages of yours today"), "{why}");
    }
    assert_eq!((end(), b.core.partner(&id).unwrap().told), (before, kept));
    assert_eq!(shown().len(), MESSAGES_A_DAY as usize);
    assert!(b.model.requests.lock().unwrap().is_empty());
}

/// Whatever the words are, the notice that shows them is one that Discord takes: many short lines, signs that count as two, a long head.
/// A message that does not fit is not taken, and the one who left it hears so.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_shown_always_fits_one_notice() {
    let (a, b) = (Server::new("Lantern", false), Server::new("Halcyon", true));
    pair(&a, &b).await;
    let size = |s: &Server| {
        let all = s.core.outbox.open_for(crate::outbox::OPERATOR_TARGET);
        let all = all.iter().map(|a| {
            crate::outbox::body_of(a)["text"]
                .as_str()
                .unwrap()
                .to_string()
        });
        all.map(|t| (t.encode_utf16().count(), t))
            .collect::<Vec<_>>()
    };
    for (n, text) in [
        "ab\n".repeat(500),
        "\u{1f30a}".repeat(1_500),
        "x ".repeat(20_000),
    ]
    .into_iter()
    .enumerate()
    {
        let said = a.core.partner_says("Halcyon", THEIRS_ASK, &text).await;
        assert_eq!(said.unwrap().1, "Halcyon says so");
        let (units, shown) = size(&a)[2 * n].clone();
        assert!((1_700..=2_000).contains(&units), "{units}");
        assert!(shown.ends_with(" characters more)"), "{shown}");
        let left = a.core.partner_says("Halcyon", THEIRS_TELL, &text).await;
        assert!(left
            .unwrap()
            .1
            .contains("no more of them than one note shows"));
        // What he was told of that try fits as well.
        assert!(size(&a)[2 * n + 1].0 <= 2_000);
    }
    assert!(size(&b).is_empty());
    let whole = "High water is at six.\n".repeat(60);
    let left = a.core.partner_says("Halcyon", THEIRS_TELL, &whole).await;
    assert!(left.unwrap().1.contains("left for the owner"));
    let all = size(&b);
    assert!(all.len() == 1 && all[0].0 <= 2_000 && all[0].1.ends_with("> High water is at six."));
}

/// Nothing goes out that the owner is not shown because nobody can see it.
#[test]
fn what_is_sent_is_what_is_seen() {
    assert_eq!(
        clean("Is it \u{200b}\u{e0041}six\u{202e}?\n\tYes."),
        "Is it six?\n\tYes."
    );
    assert_eq!(quoted("a\n\nb", 100), ("> a\n> \n> b".into(), 0));
    assert_eq!(quoted("abcdef", 5), ("> abc".into(), 3));
    assert_eq!(quoted("\u{1f30a}\u{1f30a}", 5), ("> \u{1f30a}".into(), 1));
}

/// A partner's talk has nothing of the owner's: not his talks, not his notes of today, not his files, not where he keeps them. The
/// owner's own next turn has every one of them, which is how this test knows that they were there to be given.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_of_the_owners_is_told_to_a_partner() {
    const HIS: [&str; 6] = [
        "the heron nests by the sluice",
        "keeps a praying mantis",
        "house.md",
        "a voice like slate",
        "speak of the almanac",
        "Directory: ",
    ];
    let (a, b) = (
        Server::new("Lantern", false),
        Server::with("Halcyon", true, |cfg, dir| {
            let file = |name: &str, words: &str| {
                let at = dir.join(name);
                std::fs::write(&at, words).unwrap();
                json!([at])
            };
            let of_all = file(HIS[2], "the lock sticks in the frost");
            cfg.context.files = serde_json::from_value(of_all).unwrap();
            let soul = json!({"files": file("soul.md", HIS[3])});
            cfg.personas
                .insert("clerk".into(), serde_json::from_value(soul).unwrap());
            cfg.context.default_persona = Some("clerk".into());
            cfg.every_profile_says(HIS[4]);
        }),
    );
    let noted = theseus_protocol::CardObservation {
        id: "cob_1".into(),
        session: "ses_x".into(),
        nodes: vec!["nod_1".into()],
        kind: theseus_protocol::ObservationKind::Fact,
        text: HIS[1].into(),
        at_ms: now_unix_ms(),
        contradicts: None,
        state: theseus_protocol::ObservationState::Open,
        proposal: None,
    };
    let noted = crate::card::state::obs_record(&noted).unwrap();
    b.core.store.append(&[noted]).unwrap();
    let own = |text: String| owner_says(&b, text);
    // Everything that any model was told since `from`, a check's request like the talk's.
    let told = |from: usize| {
        let all = b.model.requests.lock().unwrap();
        all[from..]
            .iter()
            .map(|r| format!("{r:?}\n"))
            .collect::<String>()
    };
    let so_far = || b.model.requests.lock().unwrap().len();
    own(format!("Mark this: {}.", HIS[0])).await;
    let from = so_far();
    own("And what of the bird?".into()).await;
    let his = told(from);
    for secret in HIS {
        assert!(his.contains(secret), "the owner is not told {secret:?}");
    }

    pair(&a, &b).await;
    let first = so_far();
    for ask in ["Where does it nest?", "What did he say of the sluice?"] {
        let from = so_far();
        a.core.partner_ask("Halcyon", ask).await.unwrap();
        let text = told(from);
        assert!(text.contains(ask));
        // What it said itself is there the next time.
        assert!(from == first || text.contains("Where does it nest?"));
        for secret in HIS.into_iter().chain(["what of the bird"]) {
            assert!(!text.contains(secret), "a partner is told {secret:?}");
        }
    }
}

/// A partner's words stand under what it is, and under no name that is another's here; and the owner is told when it takes another.
#[tokio::test(flavor = "multi_thread")]
async fn a_partner_is_never_taken_for_the_owner() {
    let (a, b) = (Server::new("Lantern", false), Server::new("Halcyon", true));
    pair(&a, &b).await;
    a.core
        .partner_ask("Halcyon", "When is high water?")
        .await
        .unwrap();
    let id = b.core.partners().unwrap()[0].id.clone();
    let all = b.core.kernel.executions().unwrap();
    let talk = all
        .iter()
        .find(|e| e.authority.principal == target(&id))
        .unwrap();
    let nodes = b.core.store.transcript(&talk.session_id).unwrap();
    let asked = nodes
        .iter()
        .find(|(_, n)| matches!(n.body, crate::node::Body::UserMessage { .. }));
    let (at, asked) = asked.unwrap();
    assert_eq!(asked.author.as_deref(), Some("partner Lantern"));
    let head = crate::recall::render::header(asked, *at, &target(&id));
    assert!(head.starts_with("a message from partner Lantern"), "{head}");

    for taken in ["Owner", "the owner", "Halcyon", "Halcy0n", "user"] {
        assert!(
            b.core.partner_may_be_called(taken, "ef").is_err(),
            "{taken}"
        );
    }
    assert_eq!(b.core.partner_may_be_called("Osprey", "ef"), Ok(()));

    // Another name, and the owner is told; a second one within a day is not taken, and says nothing.
    let told = || b.core.outbox.open_for(crate::outbox::OPERATOR_TARGET);
    let a = a.again("Osprey", false).await;
    until(|| b.core.partner_called("Osprey").is_ok()).await;
    until(|| told().len() == 1).await;
    let text = format!("{:?}", told());
    assert!(
        text.contains("The partner Lantern calls itself Osprey now"),
        "{text}"
    );
    let a = a.again("Petrel", false).await;
    until(|| a.up("Halcyon")).await;
    assert!(b.core.partner_called("Petrel").is_err());
    assert_eq!(told().len(), 1);
}

/// What another server sends as its refusal is as clean as its answer, and no longer than one.
#[test]
fn a_refusal_is_as_clean_as_an_answer() {
    let of = |error: bool| {
        let text = format!(
            "\u{1b}[2J\u{1b}]52;c;cm0=\u{7}No\u{202e}.\n{}",
            "x".repeat(900)
        );
        heard(
            "Halcyon",
            &json!({"content": [{"type": "text", "text": text}], "isError": error}),
        )
    };
    let (why, said) = (of(true).unwrap_err(), of(false).unwrap().reply);
    for shown in [&why, &said] {
        let odd = |c: char| c != '\n' && crate::view::text::literal::hidden(c);
        assert!(!shown.contains(odd), "{shown:?}");
        assert!(shown.contains("No.\n"), "{shown:?}");
    }
    assert!(why.starts_with("Halcyon: ") && why.len() < 600);
}

/// "Pause everything" holds a partner's questions: no new one begins, and one that runs ends.
#[tokio::test(flavor = "multi_thread")]
async fn a_pause_of_everything_holds_a_partner_too() {
    let (a, b) = (Server::new("Lantern", false), Server::new("Halcyon", true));
    pair(&a, &b).await;
    b.core.kernel.hold_all(Some(now_unix_ms()));
    let why = a.core.partner_ask("Halcyon", "Awake?").await.unwrap_err();
    assert!(why.contains("rests just now"), "{why}");
    assert!(b.model.requests.lock().unwrap().is_empty());
    b.core.kernel.hold_all(None);
    a.core.partner_ask("Halcyon", "And now?").await.unwrap();
}

/// A question that ends after midnight is paid by the day it ends in, and wipes nothing of what that day has cost.
#[tokio::test(flavor = "multi_thread")]
async fn no_day_forgets_what_it_has_cost() {
    let (a, b) = (Server::new("Lantern", false), Server::new("Halcyon", true));
    pair(&a, &b).await;
    let id = b.core.partners().unwrap()[0].id.clone();
    let spent = || b.core.partner(&id).unwrap().spent;
    let set = |day: &str, n: Micros| {
        let day = day.to_string();
        (b.core)
            .partner_changed::<PartnerCall<'_>>(&id, None, |r| r.spent = (day, n))
            .unwrap();
    };
    let (today, ..) = b.core.kernel.day_ceiling().day_of(now_unix_ms());
    set("2001-01-01", 900);
    b.core.partner_spent(&id, THEIRS_ASK, 7, 1, true);
    assert_eq!(spent(), (today.clone(), 7));
    b.core.partner_spent(&id, THEIRS_ASK, 5, 1, true);
    assert_eq!(spent(), (today, 12));
    // Another question has opened the next day already.
    set("2999-01-01", 40);
    b.core.partner_spent(&id, THEIRS_ASK, 5, 1, true);
    assert_eq!(spent(), ("2999-01-01".into(), 45));
}

/// What would need the owner's yes is refused in a partner's talk, and he is not asked; the talk goes on and has its answer.
#[tokio::test(flavor = "multi_thread")]
async fn a_partner_puts_no_question_to_the_owner() {
    let (a, b) = (Server::new("Lantern", false), Server::new("Halcyon", true));
    pair(&a, &b).await;
    let fetch = json!({"url": "http://192.168.7.9/"});
    b.model.script.lock().unwrap().extend([
        crate::provider::Scripted::tools("", &[("toolu_1", "http_fetch", fetch)]),
        crate::provider::Scripted::text("I may not look there."),
    ]);
    let r = a
        .core
        .partner_ask("Halcyon", "What is at 192.168.7.9?")
        .await;
    assert_eq!(r.unwrap().reply, "I may not look there.");
    let asked = format!("{:?}", b.model.requests.lock().unwrap());
    assert!(asked.contains("would need a yes of the owner"), "{asked}");
    assert!(b.core.kernel.pending_confirms().unwrap().is_empty());
}

/// A no of either owner, and either server going away at either moment, leave nothing with anybody.
#[tokio::test(flavor = "multi_thread")]
async fn without_both_words_nothing_is_kept() {
    let b = Server::new("Halcyon", true);
    let none = |a: &Server| assert!(partners(a).is_empty() && partners(&b).is_empty());

    // The one who is asked says no: the other hears it, and may not ask again for a while.
    let a = Server::new("Lantern", false);
    let (at_a, at_b) = asked(&a, &b).await;
    b.core
        .partner_answer(answer(&at_b.ask, false))
        .await
        .unwrap();
    let why = a.core.partner_wait(Some(at_a.ask)).await.unwrap_err();
    assert!(why.contains("said no"), "{why}");
    none(&a);
    let why = line::connect(&a.core, &b.at().await).await.unwrap_err();
    assert!(why.contains("no request just now"), "{why}");

    // The one who asked says no at the end.
    let (b2, a2) = (Server::new("Halcyon", true), Server::new("Lantern", false));
    let (at_a, at_b) = asked(&a2, &b2).await;
    let (x, y) = tokio::join!(b2.core.partner_answer(answer(&at_b.ask, true)), async {
        a2.core.partner_wait(Some(at_a.ask.clone())).await.unwrap();
        a2.core.partner_answer(answer(&at_a.ask, false)).await
    });
    assert!(x.unwrap_err().contains("said no") && y.unwrap().partner.is_none());
    assert!(partners(&a2).is_empty() && partners(&b2).is_empty());

    // The one who asked goes away while the other's owner thinks.
    let (b3, a3) = (Server::new("Halcyon", true), Server::new("Lantern", false));
    let (_, at_b) = asked(&a3, &b3).await;
    a3.core.shutdown.notify_waiters();
    until(|| b3.core.partners.asked().is_none()).await;
    assert!(b3
        .core
        .partner_answer(answer(&at_b.ask, true))
        .await
        .is_err());
    assert!(partners(&a3).is_empty() && partners(&b3).is_empty());
}

/// Who may not ask is sent away before anybody is asked: a second one at a time, a name that belongs to another key, and a server with
/// no name of its own.
#[tokio::test(flavor = "multi_thread")]
async fn nobody_is_asked_about_what_may_not_be() {
    let b = Server::new("Halcyon", true);
    let thief = Server::new("Lantern", false);
    // A server that says it is Theseus, though its own rules would not let it.
    let held = thief.core.identity.get().unwrap().identity.clone().unwrap();
    let me = held.shown("Th3seus").unwrap();
    let io = tokio::net::TcpStream::connect(b.at().await).await.unwrap();
    let r = me.ask_to_pair(Box::new(io), |_| true).await;
    assert!(
        matches!(
            r,
            Err(theseus_mcp::link::End::Refused(
                theseus_mcp::link::Said::Name
            ))
        ),
        "{:?}",
        r.err()
    );
    assert!(b.core.partners.asked().is_none());

    let (first, second) = (Server::new("Osprey", false), Server::new("Lantern", false));
    asked(&first, &b).await;
    let why = line::connect(&second.core, &b.at().await)
        .await
        .unwrap_err();
    assert!(why.contains("no request just now"), "{why}");

    let named = Server::new("Theseus", false);
    let why = line::connect(&named.core, &b.at().await).await.unwrap_err();
    assert!(why.contains("kept for one server"), "{why}");
    let why = b
        .core
        .partner_wait(Some("nothing".into()))
        .await
        .unwrap_err();
    assert_eq!(why, GONE);
}

/// Both have an address and try at once: one line is left, no question is lost, and a restart of either brings it back.
#[tokio::test(flavor = "multi_thread")]
async fn two_that_try_each_other_keep_one_line() {
    let (a, b) = (Server::new("Lantern", true), Server::new("Halcyon", true));
    pair(&a, &b).await;
    let at = Some(a.at().await);
    b.core
        .partner_moved(&b.core.partner_called("Lantern").unwrap().id, at)
        .unwrap();
    // Both lose the line in the same moment, and both try.
    for _ in 0..3 {
        let link = a
            .core
            .partners
            .link_of(&a.core.partner_called("Halcyon").unwrap().id);
        link.unwrap().close();
        until(|| a.up("Halcyon") && b.up("Lantern")).await;
        let ask = |s: &Server, n: &str| {
            let (core, n) = (s.core.clone(), n.to_string());
            async move { core.partner_ask(&n, "Are you there?").await }
        };
        tokio::time::sleep(Duration::from_millis(1500)).await;
        until(|| a.up("Halcyon") && b.up("Lantern")).await;
        let (x, y) = tokio::join!(ask(&a, "Halcyon"), ask(&b, "Lantern"));
        assert_eq!(
            (x.unwrap().reply, y.unwrap().reply),
            ("Halcyon says so".into(), "Lantern says so".into())
        );
    }
    // One restarts under another name: it is known by its key, and called by the new one.
    let b = b.again("Sea Lantern", false).await;
    until(|| b.up("Lantern") && a.up("Sea Lantern")).await;
    assert_eq!(partners(&a), ["Sea Lantern"]);
    assert_eq!(
        b.core
            .partner_ask("Lantern", "And now?")
            .await
            .unwrap()
            .reply,
        "Lantern says so"
    );
}

/// What a day may cost is an end: no turn begins past it, and the partner hears so in words.
#[tokio::test(flavor = "multi_thread")]
async fn a_used_up_day_runs_no_turn() {
    let (a, b) = (Server::new("Lantern", false), Server::new("Halcyon", true));
    pair(&a, &b).await;
    let mut r = b.core.partner_called("Lantern").unwrap();
    r.day_usd = 0.01;
    b.core.keep_partner::<PartnerCall<'_>>(&r, None).unwrap();
    let before = b.model.requests.lock().unwrap().len();
    let why = a
        .core
        .partner_ask("Halcyon", "One more?")
        .await
        .unwrap_err();
    assert!(why.contains("used up"), "{why}");
    // A little is left, and no call could be made for it: the question ends there, and nobody's owner is asked for more.
    r.day_usd = 0.2;
    b.core.keep_partner::<PartnerCall<'_>>(&r, None).unwrap();
    let why = a.core.partner_ask("Halcyon", "And now?").await;
    assert!(
        why.as_ref().is_err_and(|e| e.contains("would cost more")),
        "{why:?}"
    );
    assert_eq!(b.model.requests.lock().unwrap().len(), before);
    let asked = b.core.kernel.executions().unwrap();
    assert!(asked.iter().all(|e| e.budget.question.is_none()));
    assert!(b
        .core
        .outbox
        .open_for(crate::outbox::OPERATOR_TARGET)
        .is_empty());
}

/// The end of a pairing stays one, whatever was still being written for it.
#[tokio::test(flavor = "multi_thread")]
async fn an_ended_pairing_does_not_come_back() {
    let (a, b) = (Server::new("Lantern", false), Server::new("Halcyon", true));
    pair(&a, &b).await;
    let r = b.core.partner_called("Lantern").unwrap();
    b.core.partner_ended(&r, "a test").unwrap();
    b.core.partner_spent(&r.id, THEIRS_ASK, 5, 1, true);
    b.core
        .partner_moved(&r.id, Some("lantern.example:7443".into()))
        .unwrap();
    assert!(partners(&b).is_empty() && b.core.partner(&r.id).is_none());
}

/// A server that has had the sealed number and goes away has used up its try, whatever it would have shown: the other owner's server does
/// not hear it again within the hour.
#[tokio::test(flavor = "multi_thread")]
async fn who_goes_away_before_the_code_has_had_its_try() {
    let (a, b) = (Server::new("Lantern", false), Server::new("Halcyon", true));
    let who = a.core.identity.get().unwrap().identity.as_ref().unwrap();
    let (at, me) = (b.at().await, who.shown("Lantern").unwrap());
    let io = || async { Box::new(tokio::net::TcpStream::connect(&at).await.unwrap()) };
    // It looks at who is there, and leaves before it has sent a number of its own.
    assert!(me.ask_to_pair(io().await, |_| false).await.is_err());
    until(|| b.core.partners_refused("went away before the code")).await;
    assert!(b.core.partners.asked().is_none(), "nobody was asked");
    let why = line::connect(&a.core, &at).await.unwrap_err();
    assert!(why.contains("no request just now"), "{why}");
}

/// At the real door: the ML-DSA key of a partner with another Ed25519 key is a stranger's, and is told so.
#[tokio::test(flavor = "multi_thread")]
async fn half_of_a_partners_keys_opens_nothing() {
    let (a, b) = (Server::new("Lantern", false), Server::new("Halcyon", true));
    pair(&a, &b).await;
    let half = (a.core.identity.get().unwrap().identity.as_ref().unwrap()).half_of_it("Lantern");
    let r = a.core.partner_called("Halcyon").unwrap();
    let whole = |h: &str| -> [u8; 32] { hex::decode(h).unwrap().try_into().unwrap() };
    let io = Box::new(tokio::net::TcpStream::connect(b.at().await).await.unwrap());
    let end = half
        .open(io, whole(&r.sha256), whole(&r.key))
        .await
        .err()
        .unwrap();
    assert!(
        matches!(
            end,
            theseus_mcp::link::End::Refused(theseus_mcp::link::Said::Unknown)
        ),
        "{end}"
    );
    // The right one's line stands all the while.
    assert!(a.core.partner_ask("Halcyon", "Still there?").await.is_ok());
}

/// Strangers from other addresses, renewed without end, keep no partner out, and the server that they crowd has just been started again.
#[tokio::test(flavor = "multi_thread")]
async fn a_lasting_crowd_keeps_no_partner_out_after_a_restart() {
    let (a, b) = (Server::new("Lantern", false), Server::new("Halcyon", true));
    pair(&a, &b).await;
    let b = b.again("Halcyon", true).await;
    let at: std::net::SocketAddr = b.at().await.parse().unwrap();
    let crowd = tokio::spawn(async move {
        let mut held = std::collections::VecDeque::new();
        loop {
            for n in 2..12 {
                let s = tokio::net::TcpSocket::new_v4().unwrap();
                s.bind(format!("127.0.0.{n}:0").parse().unwrap()).unwrap();
                if let Ok(s) = s.connect(at).await {
                    held.push_back(s);
                }
            }
            while held.len() > 300 {
                held.pop_front();
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    });
    until(|| b.core.partners_refused("busy")).await;
    let id = a.core.partner_called("Halcyon").unwrap().id;
    a.core.partner_moved(&id, Some(at.to_string())).unwrap();
    until(|| a.up("Halcyon") && b.up("Lantern")).await;
    crowd.abort();
}

/// What this server and its owner are called cannot be found out by guessing. A stranger who says he is paired hears the same whatever he
/// calls himself; one who asks to be hears it only for a try that counts.
#[tokio::test(flavor = "multi_thread")]
async fn a_stranger_cannot_guess_names() {
    use theseus_mcp::link::{End, Said};
    let (a, b) = (Server::new("Lantern", false), Server::new("Halcyon", true));
    pair(&a, &b).await;
    let (r, at) = (a.core.partner_called("Halcyon").unwrap(), b.at().await);
    let whole = |h: &str| -> [u8; 32] { hex::decode(h).unwrap().try_into().unwrap() };
    let c = Server::new("Osprey", false);
    let who = c.core.identity.get().unwrap().identity.clone().unwrap();
    let io = || async { Box::new(tokio::net::TcpStream::connect(&at).await.unwrap()) };
    for name in ["Halcyon", "Osprey"] {
        let me = who.shown(name).unwrap();
        let end = me.open(io().await, whole(&r.sha256), whole(&r.key)).await;
        assert!(matches!(end, Err(End::Refused(Said::Unknown))), "{name}");
    }
    // The pairing was the first of the three this address has in an hour.
    let mut heard = Vec::new();
    for name in ["Halcyon", "Halcy0n", "Halcyon", "Osprey"] {
        let me = who.shown(name).unwrap();
        match me.ask_to_pair(io().await, |_| true).await {
            Err(End::Refused(said)) => heard.push(said),
            other => panic!("{name}: {:?}", other.err()),
        }
    }
    assert_eq!(heard, [Said::Name, Said::Name, Said::Later, Said::Later]);
    assert!(b.core.partners.asked().is_none());
}

/// Nor is one that is gone before anybody has looked at its line: reached, and no line, is a try that failed.
#[tokio::test(flavor = "multi_thread")]
async fn a_partner_that_is_gone_at_once_is_tried_with_a_wait() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (a, b) = (Server::new("Lantern", false), Server::new("Halcyon", true));
    pair(&a, &b).await;
    let id = a.core.partner_called("Halcyon").unwrap().id;
    // The same keys at another address, which let in and hang up.
    let me = (b.core.identity.get().unwrap().identity.as_ref().unwrap()).shown("Halcyon");
    let (me, l) = (
        me.unwrap(),
        tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap(),
    );
    let (at, times) = (l.local_addr().unwrap(), Arc::new(AtomicUsize::new(0)));
    let n = times.clone();
    let door = tokio::spawn(async move {
        loop {
            let (io, _) = l.accept().await.unwrap();
            n.fetch_add(1, Ordering::SeqCst);
            let Ok((line, _)) = me.take(Box::new(io)).await else {
                continue;
            };
            let Ok(line) = me.let_in(line).await else {
                continue;
            };
            let none: theseus_mcp::link::Serve =
                Arc::new(|_, _| Box::pin(async { (404, Value::Null) }));
            if let Ok(link) = theseus_mcp::link::Link::begin(line, none).await {
                link.close();
            }
        }
    });
    a.core.partner_moved(&id, Some(at.to_string())).unwrap();
    a.core.partners.link_of(&id).unwrap().close();
    tokio::time::sleep(Duration::from_secs(8)).await;
    door.abort();
    let times = times.load(Ordering::SeqCst);
    assert!((2..=6).contains(&times), "{times} tries in eight seconds");
}

/// A partner that lets in and closes is not called again at once, and again, and again.
#[tokio::test(flavor = "multi_thread")]
async fn a_line_that_closes_at_once_is_tried_with_a_wait() {
    let (a, b) = (Server::new("Lantern", false), Server::new("Halcyon", true));
    pair(&a, &b).await;
    let id = a.core.partner_called("Halcyon").unwrap().id;
    let (began, mut times) = (Instant::now(), 0);
    while began.elapsed() < Duration::from_secs(6) {
        if let Some(l) = a.core.partners.link_of(&id) {
            l.close();
            times += 1;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!((2..=5).contains(&times), "{times} lines in six seconds");
    until(|| a.up("Halcyon")).await;
}

/// A crowd that connects and says nothing keeps no partner out for long, and is counted.
#[tokio::test(flavor = "multi_thread")]
async fn a_silent_crowd_keeps_no_partner_out() {
    let (a, b) = (Server::new("Lantern", false), Server::new("Halcyon", true));
    pair(&a, &b).await;
    let at = b.at().await;
    let mut crowd = Vec::new();
    for _ in 0..200 {
        crowd.push(tokio::net::TcpStream::connect(&at).await.unwrap());
    }
    let id = a.core.partner_called("Halcyon").unwrap().id;
    a.core.partners.link_of(&id).unwrap().close();
    until(|| a.up("Halcyon") && b.up("Lantern")).await;
    assert!(a.core.partner_ask("Halcyon", "Still there?").await.is_ok());
    let rows: Vec<(u64, crate::ledger::LedgerRow)> = b.core.store.ledger_tail(200).unwrap();
    let refused = rows
        .iter()
        .filter(|(_, r)| r.kind.as_str() == "partner.refused")
        .count();
    assert!((1..=4).contains(&refused), "{refused} rows for 200");
}

#[test]
fn an_address_is_a_host_and_a_port() {
    for good in [
        "halcyon.example:7443",
        " 100.64.0.7:7443 ",
        "[2001:db8::1]:7443",
    ] {
        assert!(address(good).is_ok(), "{good}");
    }
    for bad in [
        "",
        "halcyon.example",
        ":7443",
        "halcyon.example:0",
        "a b:1",
        "https://halcyon.example",
    ] {
        assert!(address(bad).is_err(), "{bad}");
    }
}
