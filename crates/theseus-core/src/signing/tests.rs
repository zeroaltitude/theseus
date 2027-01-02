//! The signing door against a stand-in agent that records every line it is sent (issue 79, line 4):
//! a job can sign through it with the configured key, and no other request of the agent's protocol
//! reaches the agent, however it is spelled; the agent's own inquiry is cancelled at the door and
//! never reaches the job. The real gpg-agent and a real masked `git commit -S` are
//! `tests_signing.rs`'s.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use futures_util::future::BoxFuture;
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};

use super::door::{read_line, Desk, Door, OWN_OPTION};
use super::filter::{
    exposes, listed, Filter, Refused, Verdict, ANOTHER, GETINFO_PASSED, GETINFO_WORDS,
    KEYINFO_WORDS, LINE_MAX, SCD_WORDS,
};
use super::{parts_of, Parts};

const SIGN: &str = "AAAABBBBCCCCDDDDEEEEFFFF0000111122223333";
const ENCRYPT: &str = "4444555566667777888899990000AAAABBBBCCCC";
const OTHER: &str = "9999888877776666555544443333222211110000";

fn parts() -> Parts {
    Parts {
        all: vec![SIGN.into(), ENCRYPT.into()],
        sign: vec![SIGN.into()],
        held: vec![SIGN.into()],
    }
}

/// Every request of gpg-agent's protocol (2.2's and 2.4's `HELP`) that is not on the allow list,
/// each as a job could send it, with what a real call would carry after it.
fn refused_requests() -> Vec<String> {
    let g = SIGN;
    [
        format!("GET_PASSPHRASE --no-ask {g} X X X"),
        format!("GET_PASSPHRASE --data --repeat=0 -- {g} X X X"),
        format!("PRESET_PASSPHRASE {g} -1 414243444546474849"),
        format!("PRESET_PASSPHRASE --inquire {g} -1"),
        format!("CLEAR_PASSPHRASE {g}"),
        format!("EXPORT_KEY {g}"),
        format!("EXPORT_KEY --openpgp {g}"),
        "IMPORT_KEY".into(),
        format!("READKEY {g}"),
        "PKDECRYPT".into(),
        format!("SETKEY {g}"),
        "GENKEY".into(),
        format!("PASSWD {g}"),
        format!("DELETE_KEY --force {g}"),
        "KEYWRAP_KEY --export".into(),
        "KEYWRAP_KEY --import".into(),
        format!("KEYTOCARD {g} D2760001240100000006000000000000 OPENPGP.1"),
        "LEARN --send".into(),
        "SCD SERIALNO".into(),
        "SCD GETATTR KEY-FPR".into(),
        "GETVAL x".into(),
        "PUTVAL x 414243".into(),
        "GET_SECRET x".into(),
        "PUT_SECRET x".into(),
        "GET_CONFIRMATION hello".into(),
        "LISTTRUSTED".into(),
        format!("MARKTRUSTED {g} S"),
        format!("ISTRUSTED {g}"),
        "KILLAGENT".into(),
        "RELOADAGENT".into(),
        "UPDATESTARTUPTTY".into(),
        "GETEVENTCOUNTER".into(),
        "GETINFO std_session_env".into(),
        "GETINFO std_startup_env".into(),
        "GETINFO socket_name".into(),
        "GETINFO pid".into(),
        "KEYINFO --list".into(),
        format!("KEYINFO --data {g}"),
        format!("KEYINFO --ssh-list {g}"),
        "HAVEKEY --list=x".into(),
        format!("HAVEKEY --info {g}"),
        "SETHASH --hash=sha256 00".into(),
        "SETHASH --inquire 8".into(),
        format!("SETHASH 8 {}", "Z".repeat(64)),
        "PKSIGN -- cachenonce".into(),
        "PKSIGN --hash=sha256".into(),
        format!("SIGKEY {OTHER}"),
        format!("SIGKEY {ENCRYPT}"),
        "AGENT_ID".into(),
        "D 414243".into(),
        "END".into(),
        "CAN".into(),
        "SSH_ADD".into(),
        format!("get_passphrase --no-ask {g} X X X"),
        format!("Get_Passphrase --no-ask {g} X X X"),
        format!("preset_passphrase {g} -1 41"),
    ]
    .into_iter()
    .collect()
}

#[test]
fn every_other_request_of_the_agents_protocol_is_refused_however_it_is_spelled() {
    let p = parts();
    for line in refused_requests() {
        let mut f = Filter::new(&p);
        match f.judge(line.as_bytes()) {
            Verdict::Refuse(_) => {}
            v => panic!("{line:?} was not refused: {v:?}"),
        }
    }
    let bad = [
        format!(" GET_PASSPHRASE --no-ask {SIGN} X X X"),
        "\tRESET".to_string(),
        "RESET\r".to_string(),
        format!("SIGKEY\t{SIGN}"),
        format!("SIGKEY {SIGN}\0"),
        "GETINFO\u{7f} version".to_string(),
        format!("SETKEYDESC {}", "x".repeat(LINE_MAX)),
        "RESET extra".into(),
        "PKSIGN".into(),
    ];
    for line in bad {
        let mut f = Filter::new(&p);
        assert!(
            matches!(f.judge(line.as_bytes()), Verdict::Refuse(_)),
            "{line:?}"
        );
    }
}

#[test]
fn what_signing_needs_passes_made_again_and_options_stay_at_the_door() {
    let p = parts();
    let mut f = Filter::new(&p);
    let pass = |v: Verdict| match v {
        Verdict::Pass(l) => String::from_utf8(l).unwrap(),
        v => panic!("{v:?}"),
    };
    assert_eq!(f.judge(b""), Verdict::Quiet);
    assert_eq!(f.judge(b"# a comment"), Verdict::Quiet);
    assert_eq!(f.judge(b"OPTION pinentry-mode=loopback"), Verdict::Ok);
    assert_eq!(f.judge(b"OPTION putenv=DISPLAY=:0"), Verdict::Ok);
    assert_eq!(f.judge(b"NOP"), Verdict::Ok);
    assert_eq!(pass(f.judge(b"reset")), "RESET");
    assert_eq!(pass(f.judge(b"GETINFO version")), "GETINFO version");
    let low = SIGN.to_ascii_lowercase();
    assert_eq!(
        pass(f.judge(format!("havekey  {low} {OTHER} {ENCRYPT}").as_bytes())),
        format!("HAVEKEY {SIGN} {ENCRYPT}")
    );
    assert_eq!(
        f.judge(format!("HAVEKEY {OTHER}").as_bytes()),
        Verdict::NoKey
    );
    assert_eq!(
        f.judge(b"HAVEKEY --list=1000"),
        Verdict::Listed(vec![SIGN.into(), ENCRYPT.into()])
    );
    assert_eq!(
        pass(f.judge(format!("KEYINFO {low}").as_bytes())),
        format!("KEYINFO {SIGN}")
    );
    assert_eq!(
        f.judge(format!("KEYINFO {OTHER}").as_bytes()),
        Verdict::NoKey
    );
    // No part chosen: nothing to sign with.
    assert!(matches!(f.judge(b"PKSIGN"), Verdict::Refuse(_)));
    assert_eq!(
        pass(f.judge(format!("SIGKEY {low}").as_bytes())),
        format!("SIGKEY {SIGN}")
    );
    assert_eq!(
        pass(f.judge(b"SETKEYDESC Please+enter+the+passphrase%0A")),
        "SETKEYDESC Please+enter+the+passphrase%0A"
    );
    assert_eq!(pass(f.judge(b"SETHASH 10 ab12")), "SETHASH 10 AB12");
    assert_eq!(f.judge(b"PKSIGN"), Verdict::Sign(SIGN.into()));
    // A RESET forgets the part chosen.
    assert_eq!(pass(f.judge(b"RESET")), "RESET");
    assert!(matches!(f.judge(b"PKSIGN"), Verdict::Refuse(_)));
    assert_eq!(f.judge(b"BYE"), Verdict::Bye);
}

#[test]
fn a_listing_is_the_agents_own_form_of_the_keys_parts_and_nothing_else() {
    let lines = listed(&[SIGN.into(), ENCRYPT.into()]);
    assert_eq!(lines.len(), 1);
    let line = &lines[0];
    assert!(line.starts_with("D %AA%AA%BB%BB"), "{line}");
    assert_eq!(line.len(), 2 + 2 * 20 * 3);
    let many: Vec<String> = (0..40).map(|i| format!("{i:040X}")).collect();
    for l in listed(&many) {
        assert!(l.len() <= LINE_MAX, "{}", l.len());
    }
}

/// `gpg --with-colons --with-keygrip --list-secret-keys` as 2.2 and 2.4 print it: the key's own
/// parts, by their own usage (lower case), and not another key's.
#[test]
fn a_keys_parts_are_read_off_gpgs_listing() {
    let fpr = "0123456789ABCDEF0123456789ABCDEF01234567";
    let listing = format!(
        "sec:u:255:22:89ABCDEF01234567:1:::u:::scESC:::+:::ed25519:::0:\n\
         fpr:::::::::{fpr}:\n\
         grp:::::::::{SIGN}:\n\
         uid:u::::1::AB::Test Signer <signer@example.invalid>::::::::::0:\n\
         ssb:u:255:18:1111222233334444:1::::::e:::+:::cv25519::\n\
         fpr:::::::::1111111111111111111111111111111122223333:\n\
         grp:::::::::{ENCRYPT}:\n\
         sec:u:255:22:5555666677778888:1:::u:::scESC:::+:::ed25519:::0:\n\
         fpr:::::::::FFFFEEEEDDDDCCCCBBBBAAAA9999888877776666:\n\
         grp:::::::::{OTHER}:\n"
    );
    let p = parts_of(&listing, &fpr.to_ascii_lowercase()).unwrap();
    assert_eq!(p, parts());
    assert_eq!(
        parts_of(&listing, "00000000000000000000000000000000000000AA"),
        None
    );

    // The primary kept elsewhere (`sec#`, field 15 `#`) and a signing subkey held, and one on a
    // card (its serial): both held parts prove the home, the offline primary not (review l9fix r3).
    let listing = format!(
        "sec:u:255:22:89ABCDEF01234567:1:::u:::scESC:::#:::ed25519:::0:\n\
         fpr:::::::::{fpr}:\n\
         grp:::::::::{SIGN}:\n\
         ssb:u:255:22:1111222233334444:1::::::s:::+:::ed25519::\n\
         fpr:::::::::1111111111111111111111111111111122223333:\n\
         grp:::::::::{OTHER}:\n\
         ssb:u:255:22:2222333344445555:1::::::s:::D2760001240100000006:::ed25519::\n\
         fpr:::::::::2222222222222222222222222222222233334444:\n\
         grp:::::::::{ENCRYPT}:\n"
    );
    let p = parts_of(&listing, fpr).unwrap();
    assert_eq!(p.sign, vec![SIGN.to_string(), OTHER.into(), ENCRYPT.into()]);
    assert_eq!(p.held, vec![OTHER.to_string(), ENCRYPT.into()]);
}

#[tokio::test]
async fn a_line_over_the_limit_or_cut_off_ends_the_read() {
    let mut ok = BufReader::new(&b"RESET\nNOP\n"[..]);
    let mut buf = Vec::new();
    assert!(read_line(&mut ok, &mut buf).await.unwrap());
    assert_eq!(buf, b"RESET");
    assert!(read_line(&mut ok, &mut buf).await.unwrap());
    assert!(!read_line(&mut ok, &mut buf).await.unwrap());
    let long = format!("{}\n", "x".repeat(LINE_MAX + 1));
    let mut r = BufReader::new(long.as_bytes());
    assert!(read_line(&mut r, &mut buf).await.is_err());
    let mut cut = BufReader::new(&b"RESET"[..]);
    assert!(read_line(&mut cut, &mut buf).await.is_err());
}

/// What the stand-in agent was sent, every line, and what it answers to `PKSIGN`.
#[derive(Default)]
struct Heard {
    lines: Mutex<Vec<String>>,
}

/// A stand-in agent at `path`: it greets, records every line, answers `PKSIGN` with a signature,
/// or, when `inquire` is set, with an inquiry for a passphrase (cancelled, it says so), `KEYINFO`
/// with a status line, `GETINFO version` with data, and anything else with OK.
fn stand_in_agent(path: &Path, heard: Arc<Heard>, inquire: bool) {
    let listener = UnixListener::bind(path).unwrap();
    tokio::spawn(async move {
        while let Ok((s, _)) = listener.accept().await {
            let heard = heard.clone();
            tokio::spawn(async move {
                let (r, mut w) = s.into_split();
                let mut r = BufReader::new(r);
                w.write_all(b"OK stand-in agent\n").await.unwrap();
                let mut line = Vec::new();
                while let Ok(true) = read_line(&mut r, &mut line).await {
                    let text = String::from_utf8_lossy(&line).into_owned();
                    heard.lines.lock().unwrap().push(text.clone());
                    let answer = match text.as_str() {
                        "PKSIGN" if inquire => "INQUIRE PASSPHRASE".to_string(),
                        "CAN" => "ERR 83886179 Operation cancelled <GPG Agent>".to_string(),
                        "PKSIGN" => "D (7:sig-val(5:eddsa))\nOK".to_string(),
                        "GETINFO version" => "D 2.4.8\nOK".to_string(),
                        t if t.starts_with("KEYINFO ") => {
                            format!("S KEYINFO {} D - - 1 P - - -\nOK", &t[8..])
                        }
                        _ => "OK".to_string(),
                    };
                    w.write_all(format!("{answer}\n").as_bytes()).await.unwrap();
                }
            });
        }
    });
}

/// A desk that records what the door told it.
#[derive(Default)]
struct Told {
    unlocked: Mutex<Vec<String>>,
    signed: Mutex<Vec<(String, Option<String>)>>,
    refused: Mutex<Vec<Refused>>,
}

impl Desk for Told {
    fn unlock<'a>(&'a self, part: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move { self.unlocked.lock().unwrap().push(part.to_string()) })
    }
    fn launch(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
    fn signed(&self, part: &str, _pid: Option<u32>, error: Option<&str>) {
        let e = error.map(str::to_string);
        self.signed.lock().unwrap().push((part.to_string(), e));
    }
    fn refused(&self, refused: &Refused, _pid: Option<u32>) {
        self.refused.lock().unwrap().push(refused.clone());
    }
}

struct Rig {
    _dir: tempfile::TempDir,
    door: PathBuf,
    heard: Arc<Heard>,
    told: Arc<Told>,
}

fn rig(inquire: bool) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let agent = dir.path().join("S.gpg-agent");
    let heard = Arc::new(Heard::default());
    stand_in_agent(&agent, heard.clone(), inquire);
    let told = Arc::new(Told::default());
    let door = dir.path().join("door.sock");
    let listener = UnixListener::bind(&door).unwrap();
    let d = Arc::new(Door {
        agent,
        parts: parts(),
        desk: told.clone(),
    });
    tokio::spawn(super::door::serve(d, listener));
    Rig {
        _dir: dir,
        door,
        heard,
        told,
    }
}

/// A job's session with the door: each line sent, and every line answered until its OK or ERR.
async fn session(door: &Path, lines: &[String]) -> Vec<String> {
    let s = UnixStream::connect(door).await.unwrap();
    let (r, mut w) = s.into_split();
    let mut r = BufReader::new(r);
    let mut out = Vec::new();
    let mut got = Vec::new();
    assert!(read_line(&mut r, &mut got).await.unwrap());
    out.push(String::from_utf8_lossy(&got).into_owned());
    for l in lines {
        w.write_all(format!("{l}\n").as_bytes()).await.unwrap();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        loop {
            if !read_line(&mut r, &mut got).await.unwrap() {
                return out;
            }
            let text = String::from_utf8_lossy(&got).into_owned();
            let end = text == "OK" || text.starts_with("OK ") || text.starts_with("ERR ");
            out.push(text);
            if end {
                break;
            }
        }
    }
    out
}

#[tokio::test]
async fn a_job_signs_through_the_door_and_the_agent_hears_only_what_signing_needs() {
    let r = rig(false);
    let lines: Vec<String> = [
        "RESET".to_string(),
        "OPTION ttyname=/dev/pts/9".into(),
        "OPTION pinentry-mode=loopback".into(),
        "GETINFO version".into(),
        "OPTION allow-pinentry-notify".into(),
        "HAVEKEY --list=1000".into(),
        format!("KEYINFO {SIGN}"),
        "RESET".into(),
        format!("SIGKEY {SIGN}"),
        "SETKEYDESC Please+enter".into(),
        format!("SETHASH 10 {}", "AB".repeat(64)),
        "PKSIGN".into(),
        "BYE".into(),
    ]
    .into();
    let out = session(&r.door, &lines).await;
    assert!(out[0].starts_with("OK "), "{out:?}");
    assert!(out.iter().any(|l| l == "D (7:sig-val(5:eddsa))"), "{out:?}");
    assert!(out.iter().any(|l| l == "D 2.4.8"), "{out:?}");
    assert!(out.iter().any(|l| l.starts_with("D %AA%AA")), "{out:?}");
    assert!(out.iter().all(|l| !l.starts_with("ERR")), "{out:?}");
    let heard = r.heard.lines.lock().unwrap().clone();
    let want: Vec<String> = [
        OWN_OPTION.to_string(),
        "RESET".into(),
        "GETINFO version".into(),
        format!("KEYINFO {SIGN}"),
        "RESET".into(),
        format!("SIGKEY {SIGN}"),
        "SETKEYDESC Please+enter".into(),
        format!("SETHASH 10 {}", "AB".repeat(64)),
        "PKSIGN".into(),
    ]
    .into();
    assert_eq!(
        heard, want,
        "no option of the job's, and no listing, reached the agent"
    );
    assert_eq!(*r.told.unlocked.lock().unwrap(), vec![SIGN.to_string()]);
    assert_eq!(
        *r.told.signed.lock().unwrap(),
        vec![(SIGN[..8].to_string(), None)]
    );
    assert!(r.told.refused.lock().unwrap().is_empty());
}

#[tokio::test]
async fn no_other_request_reaches_the_agent_and_each_is_recorded_by_its_word_alone() {
    let r = rig(false);
    let mut lines = refused_requests();
    lines.retain(|l| !l.starts_with("D ") && l != "END" && l != "CAN");
    lines.extend(["D 414243".into(), "END".into(), "CAN".into()]);
    let out = session(&r.door, &lines).await;
    let errs = out
        .iter()
        .filter(|l| l.starts_with("ERR 67109115 Forbidden"))
        .count();
    assert_eq!(errs, lines.len(), "{out:?}");
    let heard = r.heard.lines.lock().unwrap().clone();
    assert_eq!(
        heard,
        vec![OWN_OPTION.to_string()],
        "the agent heard none of it"
    );
    let refused = r.told.refused.lock().unwrap().clone();
    assert_eq!(refused.len(), lines.len());
    for r in &refused {
        assert!(
            !r.request.contains(' ') && !r.request.contains(SIGN),
            "a refusal is recorded by its word: {r:?}"
        );
        // Its first argument only when that is one of the protocol's own words (issue 102): never
        // a keygrip, a cache id or data, and of the options `KEYINFO`'s `--list` alone.
        if let Some(a) = r.arg {
            let words = match r.request.as_str() {
                "GETINFO" => GETINFO_WORDS,
                "SCD" => SCD_WORDS,
                "KEYINFO" => KEYINFO_WORDS,
                other => panic!("{other} keeps an argument: {a:?}"),
            };
            assert!(a == ANOTHER || words.contains(&a), "{r:?}");
        }
    }
    let words: Vec<&str> = refused.iter().map(|r| r.request.as_str()).collect();
    assert!(words.contains(&"GET_PASSPHRASE"), "{words:?}");
    let getinfo: Vec<Option<&str>> = refused
        .iter()
        .filter(|r| r.request == "GETINFO")
        .map(|r| r.arg)
        .collect();
    assert_eq!(
        getinfo,
        [
            Some("std_session_env"),
            Some("std_startup_env"),
            Some("socket_name"),
            Some("pid")
        ],
        "a refused GETINFO is recorded with its subcommand"
    );
    let scd: Vec<Option<&str>> = refused
        .iter()
        .filter(|r| r.request == "SCD")
        .map(|r| r.arg)
        .collect();
    assert_eq!(scd, [Some("SERIALNO"), Some(ANOTHER)], "{refused:?}");
}

/// Issue 102: what gpg asks that is harmless gets through. The `GETINFO` subcommands that say how
/// the agent is set up pass made again; `pid`, the socket names and the environment are refused,
/// each recorded with its subcommand, and so is any spelling but the agent's own (lower case, one
/// subcommand).
#[test]
fn a_harmless_getinfo_passes_made_again_and_any_other_is_refused_with_its_subcommand() {
    let p = parts();
    for k in GETINFO_PASSED {
        let mut f = Filter::new(&p);
        assert_eq!(
            f.judge(format!("getinfo  {k}").as_bytes()),
            Verdict::Pass(format!("GETINFO {k}").into_bytes()),
            "{k}"
        );
    }
    let refused = |line: &str| match Filter::new(&p).judge(line.as_bytes()) {
        Verdict::Refuse(r) => r,
        v => panic!("{line:?} was not refused: {v:?}"),
    };
    for (line, arg) in [
        ("GETINFO pid", Some("pid")),
        ("GETINFO socket_name", Some("socket_name")),
        ("GETINFO ssh_socket_name", Some("ssh_socket_name")),
        ("GETINFO std_env_names", Some("std_env_names")),
        ("GETINFO connections", Some("connections")),
        (
            "GETINFO cmd_has_option HAVEKEY list",
            Some("cmd_has_option"),
        ),
        ("GETINFO VERSION", Some(ANOTHER)),
        ("GETINFO version extra", Some("version")),
        ("GETINFO hunter2", Some(ANOTHER)),
        ("GETINFO", None),
    ] {
        let r = refused(line);
        assert_eq!((r.request.as_str(), r.arg), ("GETINFO", arg), "{line:?}");
        assert!(!r.exposes(), "{line:?}: a refused GETINFO exposes no key");
    }
}

/// Issue 102: the one classification of a refusal. Only a closed list is harmless (any
/// `GETINFO`, `SCD SERIALNO`, `SCD GETINFO`); every other refused request, an unknown word, a line
/// that is not plain text, and an old row's `SCD` with no argument kept, could have exposed the
/// key, and stays a hard signal.
#[test]
fn a_refusal_exposes_the_key_unless_it_is_one_of_the_closed_harmless_few() {
    let p = parts();
    let few = ["SCD SERIALNO", "SCD GETINFO version", "KEYINFO --list"];
    let harmless = |line: &str| line.starts_with("GETINFO ") || few.contains(&line);
    let mut lines = refused_requests();
    lines.extend([
        "SCD GETINFO version".into(),
        "SCD PKSIGN OPENPGP.1".into(),
        // The plain list alone, never one that asks for more with it, or for something else.
        "KEYINFO --list".into(),
        "KEYINFO --list --data".into(),
        "KEYINFO --list PRESET_PASSPHRASE".into(),
        "KEYINFO --ssh-list".into(),
        "KEYINFO --list=1".into(),
        "FROBNICATE".into(),
        "GETINFO\u{7f} version".into(),
        " GETINFO version".into(),
    ]);
    for line in lines {
        let Verdict::Refuse(r) = Filter::new(&p).judge(line.as_bytes()) else {
            panic!("{line:?} was not refused");
        };
        let want = !harmless(&line);
        assert_eq!(r.exposes(), want, "{line:?}: {r:?}");
    }
    // An old row (before issue 102) kept the word alone.
    assert!(!exposes("GETINFO", None));
    assert!(exposes("SCD", None));
    assert!(exposes("KEYINFO", None));
    assert!(exposes("", None));
    assert!(exposes("(a line that is not plain text)", None));
    assert!(exposes("PRESET_PASSPHRASE", None));
}

/// Issue 102, through the door: a harmless `GETINFO` reaches the agent and its answer the job; a
/// refused one, and `SCD SERIALNO`, reach nothing and are told to the desk with their subcommand.
#[tokio::test]
async fn a_harmless_query_reaches_the_agent_and_a_refused_one_is_told_with_its_subcommand() {
    let r = rig(false);
    let lines: Vec<String> = [
        "GETINFO s2k_count",
        "GETINFO pid",
        "SCD SERIALNO",
        "GETINFO version",
        "BYE",
    ]
    .map(String::from)
    .into();
    let out = session(&r.door, &lines).await;
    assert!(out.iter().any(|l| l == "D 2.4.8"), "{out:?}");
    let forbidden = out.iter().filter(|l| l.contains("Forbidden")).count();
    assert_eq!(forbidden, 2, "{out:?}");
    let heard = r.heard.lines.lock().unwrap().clone();
    assert_eq!(
        heard,
        [OWN_OPTION, "GETINFO s2k_count", "GETINFO version"].map(String::from)
    );
    let told = r.told.refused.lock().unwrap().clone();
    let told: Vec<(&str, Option<&str>, bool)> = told
        .iter()
        .map(|r| (r.request.as_str(), r.arg, r.exposes()))
        .collect();
    assert_eq!(
        told,
        [
            ("GETINFO", Some("pid"), false),
            ("SCD", Some("SERIALNO"), false)
        ]
    );
}

#[tokio::test]
async fn an_inquiry_from_the_agent_is_cancelled_at_the_door_and_never_reaches_the_job() {
    let r = rig(true);
    let lines: Vec<String> = [format!("SIGKEY {SIGN}"), "PKSIGN".to_string()].into();
    let out = session(&r.door, &lines).await;
    assert!(out.iter().all(|l| !l.starts_with("INQUIRE")), "{out:?}");
    assert!(
        out.last().unwrap().starts_with("ERR 83886179"),
        "the agent's refusal, after the door's CAN: {out:?}"
    );
    let heard = r.heard.lines.lock().unwrap().clone();
    assert_eq!(heard.last().map(String::as_str), Some("CAN"), "{heard:?}");
    let signed = r.told.signed.lock().unwrap().clone();
    assert_eq!(signed.len(), 1);
    assert!(
        signed[0].1.as_deref().unwrap().contains("cancelled"),
        "{signed:?}"
    );
}

#[tokio::test]
async fn a_line_over_the_limit_closes_the_connection_and_reaches_no_agent() {
    let r = rig(false);
    let s = UnixStream::connect(&r.door).await.unwrap();
    let (rd, mut w) = s.into_split();
    let mut rd = BufReader::new(rd);
    let mut got = Vec::new();
    assert!(read_line(&mut rd, &mut got).await.unwrap());
    let long = format!("SETKEYDESC {}\n", "x".repeat(LINE_MAX * 2));
    let _ = w.write_all(long.as_bytes()).await;
    let closed = !matches!(read_line(&mut rd, &mut got).await, Ok(true));
    assert!(closed, "{:?}", String::from_utf8_lossy(&got));
    assert_eq!(
        r.heard.lines.lock().unwrap().clone(),
        vec![OWN_OPTION.to_string()]
    );
}

/// A GnuPG home's covers (review r2): its key files and agent sockets where the agent keeps its
/// sockets in the runtime directory; the whole home where it keeps them in the home, since a
/// socket made there after a child started would be outside a cover of its name. The home a
/// child's environment names wins over the default one.
#[test]
fn a_homes_covers_follow_where_the_agent_keeps_its_sockets_and_the_childs_own_home() {
    let home = Path::new("/h/.gnupg");
    let with_runtime = super::home_covers(home, true);
    assert!(with_runtime.contains(&home.join("private-keys-v1.d")));
    assert!(with_runtime.contains(&home.join("S.gpg-agent.browser")));
    assert!(!with_runtime.contains(&home.to_path_buf()));
    assert_eq!(super::home_covers(home, false), vec![home.to_path_buf()]);
    let env = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    };
    let named = super::env_covers(&env(&[("HOME", "/h"), ("GNUPGHOME", "/g")]));
    assert!(named.iter().all(|p| p.starts_with("/g")), "{named:?}");
    let default = super::env_covers(&env(&[("HOME", "/h")]));
    assert!(
        default.iter().all(|p| p.starts_with("/h/.gnupg")),
        "{default:?}"
    );
    assert!(super::env_covers(&env(&[("GNUPGHOME", "relative")])).is_empty());
}

/// Each masked child's own GnuPG home is covered once `[signing]` names a key, whatever home its
/// environment names (review r2's B1), and not before.
#[test]
fn a_childs_own_gnupg_home_is_covered_once_signing_names_a_key() {
    let sandbox = crate::sandbox::Sandbox::new(&Default::default(), &[], &[]);
    // mask_for makes what it covers that is not there yet (review r3's B2): a scratch home.
    let dir = tempfile::tempdir().unwrap();
    let elsewhere = dir.path().canonicalize().unwrap().join("elsewhere");
    let home = elsewhere.join("gnupg");
    let env = vec![("GNUPGHOME".to_string(), home.to_string_lossy().into_owned())];
    let before = sandbox.mask_for(&env);
    assert!(
        !before.hide.iter().any(|p| p.starts_with(&elsewhere)),
        "{:?}",
        before.hide
    );
    assert!(
        !elsewhere.exists(),
        "nothing is made before signing names a key"
    );
    sandbox.cover_gnupg_homes();
    let after = sandbox.mask_for(&env);
    assert!(
        after.hide.iter().any(|p| p.starts_with(&home)),
        "{:?}",
        after.hide
    );
    assert!(
        home.is_dir(),
        "the covered home is made before the child starts"
    );
    assert_eq!(
        sandbox.mask().hide,
        before.hide,
        "mask() alone names no child's home"
    );
}

/// A job wrapper of this daemon's spool is told from another daemon's and from any other program
/// (review r2's B1: the daemon presets nothing while one a restart left running still runs).
#[test]
fn a_wrapper_of_this_spool_is_told_from_any_other_process() {
    let line = |spool: &str| -> Vec<u8> {
        let mut v = Vec::new();
        for a in [
            "/x/theseusd",
            "job-wrapper",
            "--spool",
            spool,
            "--correlation-id",
            "c1",
            "--deadline-ms",
            "100",
        ] {
            v.extend_from_slice(a.as_bytes());
            v.push(0);
        }
        v
    };
    assert!(super::wrapper_of(&line("/s/spool"), Path::new("/s/spool")));
    assert!(!super::wrapper_of(&line("/t/spool"), Path::new("/s/spool")));
    assert!(!super::wrapper_of(
        b"/bin/sh\0-c\0--spool\0/s/spool\0",
        Path::new("/s/spool")
    ));
    let after_dashes = b"/x/theseusd\0job-wrapper\0--correlation-id\0c1\0--\0--spool\0/s/spool\0";
    assert!(
        !super::wrapper_of(after_dashes, Path::new("/s/spool")),
        "a job's own command line after -- is not the wrapper's"
    );
    assert!(super::started(std::process::id()).is_some());
}

/// A stand-in `gpgconf` in a scratch `bin`, whose `--list-dirs` prints `listing`; the environment
/// a job would run it with.
fn fake_gpgconf(bin: &Path, listing: &str) -> Vec<(String, String)> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(bin).unwrap();
    let path = bin.join("gpgconf");
    std::fs::write(
        &path,
        format!("#!/bin/sh\ncat <<'LISTING'\n{listing}LISTING\n"),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    vec![(
        "PATH".to_string(),
        format!("{}:/usr/bin:/bin", bin.display()),
    )]
}

/// gpg's standard listing: its five sockets under the socket directory `sd`, and the home `h`.
fn standard_listing(sd: &Path, h: &Path) -> String {
    let (sd, h) = (sd.display(), h.display());
    format!(
        "sysconfdir:/etc/gnupg\nbindir:/usr/bin\nhomedir:{h}\nsocketdir:{sd}\n\
         dirmngr-socket:{sd}/S.dirmngr\nagent-ssh-socket:{sd}/S.gpg-agent.ssh\n\
         agent-extra-socket:{sd}/S.gpg-agent.extra\nagent-browser-socket:{sd}/S.gpg-agent.browser\n\
         agent-socket:{sd}/S.gpg-agent\n"
    )
}

/// The agent's sockets are what gpgconf lists (every `*-socket` entry, its escapes read back) and
/// what its `gpg-agent.conf` names, which no gpgconf lists (review r3's B3); not names assumed.
#[test]
fn the_agents_sockets_are_asked_for_not_assumed() {
    let sd = Path::new("/run/user/1000/gnupg");
    let listed = super::listed_sockets(&standard_listing(sd, Path::new("/h/.gnupg")));
    let five: Vec<PathBuf> = [
        "S.dirmngr",
        "S.gpg-agent.ssh",
        "S.gpg-agent.extra",
        "S.gpg-agent.browser",
        "S.gpg-agent",
    ]
    .iter()
    .map(|s| sd.join(s))
    .collect();
    assert_eq!(listed, five);
    assert_eq!(
        super::listed_sockets("agent-extra-socket:/odd%3aplace/x.sock\nhomedir:/h\n"),
        vec![PathBuf::from("/odd:place/x.sock")]
    );
    let conf = "# extra-socket /commented/out\nallow-preset-passphrase\n\
                extra-socket /srv/shared/custom-extra.sock\n  browser-socket \"/srv/b.sock\"\n\
                default-cache-ttl 600\nssh-socket ~/tilde/ssh.sock\n";
    assert_eq!(
        super::configured_sockets(conf, Some(Path::new("/h"))),
        vec![
            Ok(PathBuf::from("/srv/shared/custom-extra.sock")),
            Ok(PathBuf::from("/srv/b.sock")),
            Ok(PathBuf::from("/h/tilde/ssh.sock")),
        ]
    );
    // A relative name is nowhere known (the agent's working directory decides it): an error,
    // and the setup then gives no door (the final read's B2).
    let relative = super::configured_sockets("ssh-socket relative.sock\n", Some(Path::new("/h")));
    assert!(matches!(relative.as_slice(), [Err(_)]), "{relative:?}");
}

/// gpg-agent reads a leading `~` as the user's home, as gnupg's make_filename does: `~` alone and
/// `~/...` (the final read's B2: joined onto `/`, `~/x` named `/~/x`, which is not there, and the
/// real socket went uncovered while the door opened). Anything still not absolute is unknown.
#[test]
fn a_leading_tilde_is_the_users_home_and_anything_still_relative_is_unknown() {
    use std::ffi::OsStr;
    let home = Some(Path::new("/home/u"));
    let ok = |v: &str| super::agent_path(OsStr::new(v), home);
    assert_eq!(ok("~/tilde.sock"), Ok(PathBuf::from("/home/u/tilde.sock")));
    assert_eq!(ok("~"), Ok(PathBuf::from("/home/u")));
    assert_eq!(ok("/abs/x.sock"), Ok(PathBuf::from("/abs/x.sock")));
    for unknown in ["rel.sock", "./rel.sock", "~other/x.sock", "~x", ""] {
        assert!(ok(unknown).is_err(), "{unknown}");
    }
    let err = super::agent_path(OsStr::new("~/x"), None).unwrap_err();
    assert!(err.contains("own HOME"), "no home: {err}");
    // The bug's own result, `/~/x`, is never what comes out.
    assert_ne!(ok("~/x"), Ok(PathBuf::from("/~/x")));
    // Review l9fix r1's B3: gnupg puts the home in front of the rest as written, so `~//d/x` is
    // the home's `d/x`, never `/d/x` (what a path join of `/d/x` onto the home makes).
    let doubled = ok("~//tilde-dir/x.sock").unwrap();
    assert_eq!(doubled, PathBuf::from("/home/u/tilde-dir/x.sock"));
    assert!(doubled.starts_with("/home/u"), "{doubled:?}");
}

/// Review l9fix r1's B1 and B2: the pins hold the agent's configuration only when it reads it from
/// its GnuPG home, through no link a job could point elsewhere, and from files with no second hard
/// link. An agent with an `--options` elsewhere (or reached through such a link), another
/// `--homedir`, a `~` one (its own HOME is not known), or a file it reads with a second hard link
/// is said to be unheld, and the setup then gives no door; the plain layout is held.
#[test]
fn an_agent_configured_from_outside_its_home_or_through_a_hard_link_is_not_held() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let home = base.join("gnupg");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("gpg-agent.conf"), "allow-preset-passphrase\n").unwrap();
    let line = |args: &[String]| {
        let mut c = b"gpg-agent\0".to_vec();
        for a in args {
            c.extend(a.as_bytes());
            c.push(0);
        }
        c
    };
    let h = home.to_string_lossy().into_owned();
    let held = |args: &[String]| super::unheld_layout(&line(args), &home);
    // The plain layouts: held.
    assert_eq!(held(&[]), None);
    assert_eq!(
        held(&["--homedir".into(), h.clone(), "--daemon".into()]),
        None
    );
    assert_eq!(
        held(&["--options".into(), format!("{h}/gpg-agent.conf")]),
        None
    );
    // An options file elsewhere.
    let elsewhere = base.join("w/options.conf");
    std::fs::create_dir_all(base.join("w")).unwrap();
    std::fs::write(&elsewhere, "allow-preset-passphrase\n").unwrap();
    let why = held(&[format!("--options={}", elsewhere.display())]).unwrap();
    assert!(why.contains("reads its options from"), "{why}");
    // The home's own gpg-agent.conf, but reached through a link a job could point elsewhere.
    std::os::unix::fs::symlink(&home, base.join("w/via")).unwrap();
    let why = held(&[
        "--options".into(),
        format!("{}/w/via/gpg-agent.conf", base.display()),
    ]);
    assert!(why.is_some_and(|w| w.contains("reads its options from")));
    // Another home, or one through such a link, or a `~` one.
    assert!(held(&["--homedir".into(), base.join("w").to_string_lossy().into()]).is_some());
    assert!(held(&[
        "--homedir".into(),
        base.join("w/via").to_string_lossy().into()
    ])
    .is_some());
    let why = held(&["--homedir".into(), "~/.gnupg".into()]).unwrap();
    assert!(why.contains("own HOME"), "{why}");
    assert!(held(&["--options".into(), "~/gpg-agent.conf".into()]).is_some());
    // A second hard link to a file it reads: unheld while it is there.
    for f in ["gpg-agent.conf", "scdaemon.conf"] {
        std::fs::write(home.join(f), "# x\n").unwrap();
        std::fs::hard_link(home.join(f), base.join("w/alias")).unwrap();
        let why = held(&[]).unwrap();
        assert!(why.contains("hard links") && why.contains(f), "{why}");
        std::fs::remove_file(base.join("w/alias")).unwrap();
        assert_eq!(held(&[]), None, "{f}");
    }
}

/// A socket inside a directory a job gets of its own needs no cover; one in the GnuPG home has the
/// whole home covered; any other has the directory it is in covered, made 0700 when it is not
/// there, never its own name (review r4's B2). Each is judged by where it leads: a `..` out of the
/// home, a link, a name ending in a space (review r4's B3).
#[test]
fn a_socket_outside_its_own_directories_has_its_directory_covered() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let (run, home) = (base.join("run"), base.join("h"));
    for d in [&run, &home, &base.join("beside"), &base.join("spaced")] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::os::unix::fs::symlink(base.join("beside"), base.join("via-link")).unwrap();
    let sockets = vec![
        run.join("gnupg/S.gpg-agent"),
        home.join("custom.sock"),
        home.join("../beside/extra.sock"),
        base.join("absent/custom-extra.sock"),
        base.join("via-link/browser.sock"),
        base.join("spaced/browser.sock "),
    ];
    let covers = super::socket_covers(&sockets, &home, std::slice::from_ref(&run));
    assert_eq!(
        covers,
        vec![
            home.clone(),
            base.join("beside"),
            base.join("absent"),
            base.join("spaced"),
        ]
    );
    let mode = std::fs::metadata(base.join("absent"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700, "made this user's alone");
    assert!(super::socket_covers(&sockets[..1], &home, &[run]).is_empty());
}

/// A running agent's command line names its sockets (review r4's B4: its `/proc/<pid>/fd` is
/// closed to its own user): `--opt=value` and `--opt value`, the bytes as given (a final space
/// kept), and what its `--options` file names, else its `--homedir`'s `gpg-agent.conf`.
#[test]
fn an_agents_command_line_names_its_sockets() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    std::fs::write(
        base.join("gpg-agent.conf"),
        "browser-socket /from/home.conf\n",
    )
    .unwrap();
    std::fs::write(base.join("other.conf"), "extra-socket /from/options\n").unwrap();
    let line = |more: &str| -> Vec<u8> {
        format!(
            "gpg-agent\0--homedir\0{h}\0--use-standard-socket\0--extra-socket=/x/e.sock\0\
             --browser-socket\0/y/b.sock \0{more}--daemon\0",
            h = base.display()
        )
        .into_bytes()
    };
    let found = super::command_line_sockets(&line(""), None);
    assert_eq!(
        found,
        vec![
            Ok(PathBuf::from("/x/e.sock")),
            Ok(PathBuf::from("/y/b.sock ")),
            Ok(PathBuf::from("/from/home.conf")),
        ]
    );
    let opts = format!("--options\0{}\0", base.join("other.conf").display());
    let found = super::command_line_sockets(&line(&opts), None);
    assert!(
        found.contains(&Ok(PathBuf::from("/from/options"))),
        "{found:?}"
    );
    assert!(
        !found.contains(&Ok(PathBuf::from("/from/home.conf"))),
        "{found:?}"
    );
    // A leading `~` is the user's home on the command line too; a relative value is unknown.
    let tilde = b"gpg-agent\0--extra-socket=~/t.sock\0--browser-socket\0rel.sock\0".to_vec();
    let found = super::command_line_sockets(&tilde, Some(Path::new("/home/u")));
    assert_eq!(found[0], Ok(PathBuf::from("/home/u/t.sock")), "{found:?}");
    assert!(found[1].is_err(), "{found:?}");
}

/// What gpg-agent reads its configuration from is held in place for every masked child from the
/// daemon's first job on (the final read's B1): its home, every file of `AGENT_FILES` (made first,
/// owner-only, when not there; one that is there is left as it is), and every directory above the
/// home this user could rename. The mask's own test is the kernel's
/// (`a_pinned_file_and_directory_stay_where_they_are_and_as_they_are`).
#[test]
fn the_agents_home_and_files_are_pinned_from_the_start_and_made_when_not_there() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let home = base.join("u/.gnupg");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("gpg-agent.conf"), "allow-preset-passphrase\n").unwrap();
    let pins = super::agent_pins(&home);
    assert!(pins.contains(&home), "{pins:?}");
    assert!(
        pins.contains(&base.join("u")),
        "its parent is this user's: {pins:?}"
    );
    assert!(!pins.contains(&PathBuf::from("/")), "{pins:?}");
    for f in super::AGENT_FILES {
        let p = home.join(f);
        assert!(pins.contains(&p), "{f}: {pins:?}");
        assert!(p.is_file(), "{f} is made");
    }
    assert_eq!(
        std::fs::read_to_string(home.join("gpg-agent.conf")).unwrap(),
        "allow-preset-passphrase\n",
        "a file that is there is left as it is"
    );
    let mode = std::fs::metadata(home.join("scdaemon.conf"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(std::fs::read(home.join("scd-event")).unwrap(), b"");
    assert!(std::fs::read_to_string(home.join("trustlist.txt"))
        .unwrap()
        .contains("include-default"));

    // From the start: the home the job environment names, in every child's mask.
    let mut cfg = crate::Config::example();
    cfg.server.state_dir = base.join("state").to_string_lossy().into_owned();
    cfg.signing.key = Some("0123456789ABCDEF0123456789ABCDEF01234567".into());
    let other = base.join("v/gnupg");
    std::fs::create_dir_all(&other).unwrap();
    let env = vec![
        (
            "GNUPGHOME".to_string(),
            other.to_string_lossy().into_owned(),
        ),
        ("PATH".to_string(), "/nonexistent".to_string()),
    ];
    let sandbox = crate::sandbox::Sandbox::new(&Default::default(), &[], &[]);
    super::cover_from_the_start(&cfg, &env, &sandbox);
    let pin = sandbox.mask().pin;
    assert!(pin.contains(&other), "{pin:?}");
    assert!(pin.contains(&other.join("gpg-agent.conf")), "{pin:?}");
    assert!(
        other.join("gpg-agent.conf").is_file(),
        "made before the first job"
    );
    assert!(sandbox
        .mask_for(&env)
        .pin
        .contains(&other.join("common.conf")));

    // A link on the way that this user could point elsewhere is found.
    std::os::unix::fs::symlink(&home, base.join("linked")).unwrap();
    assert_eq!(
        super::replaceable_link(&base.join("linked/gpg-agent.conf")),
        Some(base.join("linked"))
    );
    assert_eq!(super::replaceable_link(&home.join("gpg-agent.conf")), None);
}

/// The daemon presets only into the agent the setup vetted (the final read's B1): the same process,
/// or one started since with the very same command line and files (a restart). An agent whose
/// configuration changed (a file it reads, a HUP after a planted line) or that runs with another
/// command line is not vetted, and gets nothing.
#[test]
fn only_the_vetted_agent_or_its_like_restarted_is_vetted() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    std::fs::write(home.join("gpg-agent.conf"), "allow-preset-passphrase\n").unwrap();
    // A stand-in agent whose command line stays as it starts: `sh`, whose `sleep` is not its last
    // command (a host's `sleep` may be a wrapper that execs again), once `sh` itself is running.
    let spawn = |arg: &str| {
        let child = std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("sleep {arg}; :"))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let path = format!("/proc/{}/cmdline", child.id());
        for _ in 0..200 {
            if std::fs::read(&path).is_ok_and(|c| c.starts_with(b"sh\0-c\0")) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        child
    };
    let grip = "0123456789ABCDEF0123456789ABCDEF01234567".to_string();
    std::fs::create_dir(home.join("private-keys-v1.d")).unwrap();
    let key = home.join("private-keys-v1.d").join(format!("{grip}.key"));
    std::fs::write(&key, "(stand-in key)").unwrap();
    let mut first = spawn("30");
    let cmdline = std::fs::read(format!("/proc/{}/cmdline", first.id())).unwrap();
    let mut v = super::Vetted {
        pid: first.id(),
        start: super::started(first.id()).unwrap(),
        reads: super::reads_of(&cmdline, &home, None).unwrap(),
        home: home.clone(),
        user: None,
        grips: vec![grip.clone()],
    };
    assert_eq!(v.check(first.id()), Ok(()));
    // At setup the same (review l9fix r2's B1): a home without the signing part's key file is
    // not vetted as the agent's; with it, it is.
    let err = super::vet(first.id(), &cmdline, &home, None, &["F".repeat(40)]).unwrap_err();
    assert!(err.contains("is not in the GnuPG home gpg names"), "{err}");
    assert!(super::vet(
        first.id(),
        &cmdline,
        &home,
        None,
        std::slice::from_ref(&grip)
    )
    .is_ok());
    // The signing part's key file gone from the home (review l9fix r2's B1): that home is not
    // shown to be the agent's, and nothing is preset while it is not.
    std::fs::rename(&key, dir.path().join("away.key")).unwrap();
    let err = v.check(first.id()).unwrap_err();
    assert!(err.contains("is not in the GnuPG home gpg names"), "{err}");
    std::fs::rename(dir.path().join("away.key"), &key).unwrap();
    assert_eq!(v.check(first.id()), Ok(()));

    // A planted line in a file it reads: the same pid, but not the configuration vetted.
    std::fs::write(
        home.join("gpg-agent.conf"),
        "allow-preset-passphrase\npinentry-program /tmp/planted\n",
    )
    .unwrap();
    let err = v.check(first.id()).unwrap_err();
    assert!(err.contains("gpg-agent.conf"), "{err}");
    std::fs::write(home.join("gpg-agent.conf"), "allow-preset-passphrase\n").unwrap();
    // A file made that was not there.
    std::fs::write(home.join("scdaemon.conf"), "pcsc-driver /tmp/planted.so\n").unwrap();
    assert!(v.check(first.id()).is_err());
    std::fs::remove_file(home.join("scdaemon.conf")).unwrap();
    assert_eq!(v.check(first.id()), Ok(()));
    // A second hard link to a file it reads, made since (review l9fix r1's B2): not held, and
    // nothing is preset while it is there, its bytes unchanged.
    let alias = dir.path().join("alias.conf");
    std::fs::hard_link(home.join("gpg-agent.conf"), &alias).unwrap();
    let err = v.check(first.id()).unwrap_err();
    assert!(err.contains("hard links"), "{err}");
    std::fs::remove_file(&alias).unwrap();
    assert_eq!(v.check(first.id()), Ok(()));

    // Another command line: not the agent vetted.
    let mut other = spawn("31");
    let err = v.check(other.id()).unwrap_err();
    assert!(err.contains("command line"), "{err}");

    // The same command line in a new process (a restart): vetted, and it is the one from now on.
    let _ = first.kill();
    let _ = first.wait();
    let mut again = spawn("30");
    assert_eq!(v.check(again.id()), Ok(()));
    assert_eq!(v.pid, again.id());
    for c in [&mut other, &mut again] {
        let _ = c.kill();
        let _ = c.wait();
    }
    assert!(v.check(again.id()).is_err(), "gone");
}

/// With a stand-in gpgconf giving the extra socket a custom name in a shared directory, the
/// daemon's start covers that directory for the first job, made when it is not there, beside the
/// standard sockets it lists; a custom socket gpg-agent.conf names in the home has the whole home
/// covered.
#[test]
fn a_custom_socket_name_from_gpgconf_or_the_agents_conf_is_covered_from_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let (home, shared) = (base.join("gnupg"), base.join("shared"));
    let sd = base.join("sockets");
    let listing = standard_listing(&sd, &home).replace(
        &format!("agent-extra-socket:{}/S.gpg-agent.extra", sd.display()),
        &format!("agent-extra-socket:{}/custom-extra.sock", shared.display()),
    );
    let mut env = fake_gpgconf(&base.join("bin"), &listing);
    env.push(("GNUPGHOME".into(), home.to_string_lossy().into_owned()));
    let (found, _) = super::sockets_before(&home, &env);
    assert!(
        found.contains(&shared.join("custom-extra.sock")),
        "{found:?}"
    );
    for s in [
        "S.dirmngr",
        "S.gpg-agent.ssh",
        "S.gpg-agent.browser",
        "S.gpg-agent",
    ] {
        assert!(found.contains(&sd.join(s)), "{s}: {found:?}");
    }
    assert!(!found.contains(&sd.join("S.gpg-agent.extra")), "{found:?}");

    let mut cfg = crate::Config::example();
    cfg.server.state_dir = base.join("state").to_string_lossy().into_owned();
    cfg.signing.key = Some("0123456789ABCDEF0123456789ABCDEF01234567".into());
    let sandbox = crate::sandbox::Sandbox::new(&Default::default(), &[], &[]);
    super::cover_from_the_start(&cfg, &env, &sandbox);
    let hide = sandbox.mask().hide;
    assert!(hide.contains(&shared), "{hide:?}");
    assert!(
        shared.is_dir(),
        "the socket's directory is made before the first job"
    );
    assert!(hide.contains(&sd), "{hide:?}");
    assert!(home.is_dir(), "the home is made before the first job");

    // gpg-agent.conf's own socket, in the home: the home is covered whole.
    std::fs::write(
        home.join("gpg-agent.conf"),
        format!("browser-socket {}/custom-browser.sock\n", home.display()),
    )
    .unwrap();
    let sandbox = crate::sandbox::Sandbox::new(&Default::default(), &[], &[]);
    super::cover_from_the_start(&cfg, &env, &sandbox);
    assert!(
        sandbox.mask().hide.contains(&home),
        "{:?}",
        sandbox.mask().hide
    );

    // `~/...` is the user's home's, as gpg-agent reads it (the final read's B2): that directory is
    // covered, made when it is not there; never `/~`.
    let user = base.join("user");
    std::fs::create_dir_all(&user).unwrap();
    std::fs::write(
        home.join("gpg-agent.conf"),
        "extra-socket ~/tilde-dir/x.sock\n",
    )
    .unwrap();
    let mut with_home = env.clone();
    with_home.push(("HOME".into(), user.to_string_lossy().into_owned()));
    let (found, _) = super::sockets_before(&home, &with_home);
    assert!(found.contains(&user.join("tilde-dir/x.sock")), "{found:?}");
    assert!(!found.iter().any(|p| p.starts_with("/~")), "{found:?}");
    let sandbox = crate::sandbox::Sandbox::new(&Default::default(), &[], &[]);
    super::cover_from_the_start(&cfg, &with_home, &sandbox);
    let hide = sandbox.mask().hide;
    assert!(hide.contains(&user.join("tilde-dir")), "{hide:?}");
    assert!(user.join("tilde-dir").is_dir());
}

/// What is covered of a GnuPG home that is a directory and not there yet is made, this user's
/// alone, before a child starts (review r3's B2): the home and its key files' directory where the
/// sockets are in the runtime directory, the whole home where they are in it. A key files'
/// directory that is a link to nothing yet has what it leads to made (review r4's B1). Nothing is
/// made inside what is covered already; what cannot be made has the directory above it covered.
#[test]
fn a_covered_directory_not_there_yet_is_made_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let runtime = base.join("a/gnupg");
    let covers = super::settled_covers(&runtime, true, &[]);
    assert!(covers.contains(&runtime.join(super::KEYS)), "{covers:?}");
    assert_eq!(mode(&runtime), 0o700);
    assert_eq!(mode(&runtime.join(super::KEYS)), 0o700);
    let whole = base.join("b/gnupg");
    assert_eq!(
        super::settled_covers(&whole, false, &[]),
        vec![whole.clone()]
    );
    assert_eq!(mode(&whole), 0o700);
    assert!(!whole.join(super::KEYS).exists());

    let linked = base.join("c/gnupg");
    std::fs::create_dir_all(&linked).unwrap();
    std::os::unix::fs::symlink(base.join("later-keys"), linked.join(super::KEYS)).unwrap();
    let covers = super::settled_covers(&linked, true, &[]);
    assert!(covers.contains(&linked.join(super::KEYS)), "{covers:?}");
    assert_eq!(
        mode(&base.join("later-keys")),
        0o700,
        "what the link leads to is made"
    );
    assert!(std::fs::symlink_metadata(linked.join(super::KEYS))
        .unwrap()
        .file_type()
        .is_symlink());

    let hidden = base.join("d");
    super::settled_covers(&hidden.join("gnupg"), true, std::slice::from_ref(&hidden));
    assert!(!hidden.exists(), "nothing is made inside a cover");

    std::fs::write(base.join("file"), "").unwrap();
    let blocked = base.join("file/gnupg").join(super::KEYS);
    assert_eq!(
        super::settle_dir(&blocked, &[]),
        base,
        "the directory above it"
    );
}

/// Review l9fix r2's B1: the GnuPG home gpg names is the agent's only when it holds a key file of
/// its own for every signing part the agent holds; none there, a link to one, a directory of that
/// name, or no part at all, and it is not shown to be.
#[test]
fn a_home_without_the_signing_parts_key_files_is_not_shown_to_be_the_agents() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("gnupg");
    let keys = home.join("private-keys-v1.d");
    std::fs::create_dir_all(&keys).unwrap();
    let (a, b) = (
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".to_string(),
        "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB".to_string(),
    );
    std::fs::write(keys.join(format!("{a}.key")), "(stand-in key)").unwrap();
    assert_eq!(super::unproven_home(&home, std::slice::from_ref(&a)), None);
    let why = super::unproven_home(&home, &[a.clone(), b.clone()]).unwrap();
    assert!(why.contains(&format!("{b}.key")), "{why}");
    assert!(super::unproven_home(&home, &[]).is_some());
    // A link to a key file elsewhere is not the home's own.
    let elsewhere = dir.path().join("elsewhere.key");
    std::fs::write(&elsewhere, "(stand-in key)").unwrap();
    std::os::unix::fs::symlink(&elsewhere, keys.join(format!("{b}.key"))).unwrap();
    assert!(super::unproven_home(&home, std::slice::from_ref(&b)).is_some());
    std::fs::remove_file(keys.join(format!("{b}.key"))).unwrap();
    std::fs::create_dir(keys.join(format!("{b}.key"))).unwrap();
    assert!(super::unproven_home(&home, std::slice::from_ref(&b)).is_some());
    // Another home that holds nothing: not the agent's.
    assert!(super::unproven_home(&dir.path().join("other"), std::slice::from_ref(&a)).is_some());
}

/// Review r1's, r2's and r3's B1: a refusal names a job only by the daemon's own live registry of the wrappers it
/// spawned (`children::census`: registered at the spawn, still this process's own child, not yet reaped), never by what
/// a process says of itself and never by a clock. Real processes whose command lines are a wrapper's
/// (`<prog> job-wrapper --spool S --correlation-id ID --`): an outer one registered as `act_g`'s wrapper and, under it,
/// an inner one that claims `act_real`, and a lone one that claims `act_lone` and was never registered. The inner names
/// `act_g`; the lone one names nothing; and once the outer has exited, it names nothing either, reaped or not.
#[test]
fn a_refusal_names_a_job_only_by_the_daemons_own_registry_of_its_wrappers() {
    use std::process::Command;
    let dir = tempfile::tempdir().unwrap();
    let s = dir.path().join("spool").display().to_string();
    let (outer, inner_dir) = (dir.path().join("outer"), dir.path().join("inner"));
    std::fs::create_dir_all(&outer).unwrap();
    std::fs::create_dir_all(&inner_dir).unwrap();
    let mark = dir.path().join("inner.pid");
    std::fs::write(
        inner_dir.join("job-wrapper"),
        format!("echo $$ > {}\nsleep 30\n:\n", mark.display()),
    )
    .unwrap();
    std::fs::write(
        outer.join("job-wrapper"),
        format!(
            "cd {}\nsh job-wrapper --spool {s} --correlation-id act_real --\n:\n",
            inner_dir.display()
        ),
    )
    .unwrap();
    let mut wrapper = theseus_kernel::children::spawn(
        theseus_kernel::children::Kind::Wrapper("act_g"),
        || {
            Command::new("sh")
                .current_dir(&outer)
                .args([
                    "job-wrapper",
                    "--spool",
                    &s,
                    "--correlation-id",
                    "act_g",
                    "--",
                ])
                .spawn()
        },
        |c| Some(c.id()),
    )
    .unwrap();
    let lone_dir = dir.path().join("lone");
    std::fs::create_dir_all(&lone_dir).unwrap();
    std::fs::write(lone_dir.join("job-wrapper"), "sleep 30\n:\n").unwrap();
    let mut lone = Command::new("sh")
        .current_dir(&lone_dir)
        .args([
            "job-wrapper",
            "--spool",
            &s,
            "--correlation-id",
            "act_lone",
            "--",
        ])
        .spawn()
        .unwrap();
    let start = std::time::Instant::now();
    let inner: u32 = loop {
        if let Some(p) = std::fs::read_to_string(&mark)
            .ok()
            .and_then(|t| t.trim().parse().ok())
        {
            break p;
        }
        assert!(
            start.elapsed().as_secs() < 10,
            "the inner wrapper did not start"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert_eq!(
        super::job_of(inner).as_deref(),
        Some("act_g"),
        "the daemon's registered wrapper among the ancestors, not the inner's claimed id"
    );
    assert_eq!(super::job_of(lone.id()), None, "never registered: no job");
    assert_eq!(super::job_of(std::process::id()), None);
    // The registered wrapper exits: as a zombie, and once reaped, it names nothing.
    wrapper.kill().unwrap();
    let gone = std::time::Instant::now();
    while super::job_of(inner).is_some() {
        assert!(
            gone.elapsed().as_secs() < 10,
            "an exited wrapper still names a job"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    theseus_kernel::children::sweep();
    assert_eq!(super::job_of(inner), None);
    // The sweep reaped it, so this wait finds nothing left to wait for.
    let _ = wrapper.wait();
    lone.kill().ok();
    lone.wait().ok();
    let _ = Command::new("kill").arg(inner.to_string()).status();
}
