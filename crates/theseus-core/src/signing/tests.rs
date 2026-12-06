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
use super::filter::{listed, Filter, Verdict, LINE_MAX};
use super::{parts_of, Parts};

const SIGN: &str = "AAAABBBBCCCCDDDDEEEEFFFF0000111122223333";
const ENCRYPT: &str = "4444555566667777888899990000AAAABBBBCCCC";
const OTHER: &str = "9999888877776666555544443333222211110000";

fn parts() -> Parts {
    Parts {
        all: vec![SIGN.into(), ENCRYPT.into()],
        sign: vec![SIGN.into()],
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
    refused: Mutex<Vec<String>>,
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
    fn refused(&self, request: &str, _pid: Option<u32>) {
        self.refused.lock().unwrap().push(request.to_string());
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
    for word in &refused {
        assert!(
            !word.contains(' ') && !word.contains(SIGN),
            "a refusal is recorded by its word alone: {word:?}"
        );
    }
    assert!(
        refused.contains(&"GET_PASSPHRASE".to_string()),
        "{refused:?}"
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
    let env = vec![("GNUPGHOME".to_string(), "/elsewhere/gnupg".to_string())];
    let before = sandbox.mask_for(&env);
    assert!(
        !before.hide.iter().any(|p| p.starts_with("/elsewhere")),
        "{:?}",
        before.hide
    );
    sandbox.cover_gnupg_homes();
    let after = sandbox.mask_for(&env);
    assert!(
        after.hide.iter().any(|p| p.starts_with("/elsewhere/gnupg")),
        "{:?}",
        after.hide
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
