//! What the door lets through (the owner's ruling of 2026-12-06 10:39: a signing-only door). A
//! job's gpg speaks Assuan to what it takes for gpg-agent; each line is judged on its own against an
//! allow list, and what passes is made again from what was read, never sent on as it came. The list
//! is what gpg 2.2 and 2.4 send to sign (`gpg -bsau`, as `git commit -S` runs it; read off the
//! agent's own log on both, 2026-12-06):
//!
//! - `RESET`, `NOP`, `BYE`;
//! - `OPTION ...`, every one answered OK here and none sent on: the door sets the agent's options
//!   itself (no pinentry ever, `door::OWN_OPTION`), so no job chooses a pinentry, a display, a
//!   terminal or the loopback mode that would have the agent ask the job for a passphrase;
//! - `GETINFO` with one of [`GETINFO_PASSED`]: the agent's version, and how it is set up (the
//!   passphrase hashing's count and time, whether a smartcard daemon runs, whether the connection
//!   is restricted, whether its entropy source is active). None names a key, a file, a socket, a
//!   process or an environment, and each answer is a word or a number (issue 102: gpg 2.2 and 2.4
//!   themselves send only `GETINFO version` to sign, read off a throwaway agent's own log on
//!   2026-12-11; the rest are allowed because asking them is harmless, not because gpg needs them);
//! - `HAVEKEY <keygrip>...` and `KEYINFO <keygrip>`, for the configured key's parts alone (a part of
//!   another key is answered "no secret key" here, so a job learns nothing of the owner's other
//!   keys); `HAVEKEY --list[=N]`, gpg 2.4's way, answered here with the key's parts alone;
//! - `SIGKEY <keygrip>`, for a part of the key that may sign; `SETKEYDESC <text>`;
//!   `SETHASH <algo> <hex>`; `PKSIGN` with no option, once `SIGKEY` chose a part.
//!
//! Everything else is refused and never reaches the agent: `GET_PASSPHRASE`, `PRESET_PASSPHRASE`,
//! `CLEAR_PASSPHRASE`, `EXPORT_KEY`, `IMPORT_KEY`, `READKEY`, `PKDECRYPT`, `SETKEY`, `GENKEY`,
//! `PASSWD`, `DELETE_KEY`, `KEYWRAP_KEY`, `KEYTOCARD`, `LEARN`, `SCD`, `GETVAL`, `PUTVAL`,
//! `GET_SECRET`, `PUT_SECRET`, `KILLAGENT`, `RELOADAGENT`, `UPDATESTARTUPTTY`, every other
//! `GETINFO` (`pid` and the socket names name the owner's own agent, which a job talks to only
//! through the door; `std_*env` is the agent's environment), any option of `HAVEKEY` but `--list`,
//! of `KEYINFO`, `SETHASH` or `PKSIGN`, a data line (`D`), `END` and `CAN` (the door relays no
//! inquiry, so a job never answers one), and any line that is not plain text.
//!
//! **What a refusal means** ([`exposes`], issue 102): the one list DEFCON reads. A refused request
//! that could have read, changed or used a key or its passphrase is a hard signal
//! (`defcon/signals.rs`); a refused `GETINFO`, or a smartcard's serial number or `GETINFO` asked
//! through `SCD` (gpg's `--clearsign` asks for the serial number), or the plain list of the keys
//! (`KEYINFO --list`, what somebody asks who looks into a failed signature), is recorded and is no signal.
//! Every other refusal, an unknown word and a line that is not plain text included, counts as one
//! that could have: the list of harmless ones is closed, not the list of harmful ones.

use super::Parts;

/// The longest line the protocol carries (libassuan's `ASSUAN_LINELENGTH`, less its LF).
pub const LINE_MAX: usize = 1000;

/// A keygrip's length in hex digits.
const GRIP: usize = 40;

/// What to do with one line from the job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Nothing at all: an empty line or a comment, which Assuan answers with nothing.
    Quiet,
    /// Send this line (made again from what was read, no LF) to the agent, and its answer back.
    Pass(Vec<u8>),
    /// Sign with this part: `PKSIGN` goes to the agent once the part is unlocked, and is recorded.
    Sign(String),
    /// Answer OK here; the agent hears nothing.
    Ok,
    /// Answer OK, then close.
    Bye,
    /// Answer "no secret key" here; the agent hears nothing.
    NoKey,
    /// Answer `HAVEKEY --list` here: these parts, as the agent would list its keygrips.
    Listed(Vec<String>),
    /// Refuse: answer "forbidden"; the agent hears nothing. What the record keeps of it.
    Refuse(Refused),
}

/// A refused request as its row keeps it (`signing.refused`): its command word, and its first
/// argument only when that is a word of the protocol's own ([`GETINFO_WORDS`], [`SCD_WORDS`], [`KEYINFO_WORDS`]); any
/// other argument could be a keygrip, a cache id or a passphrase's data, and is never kept. Every
/// kept word is from a closed list, so no row carries text a job chose but the command word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub request: String,
    pub arg: Option<&'static str>,
}

impl Refused {
    fn word(request: impl Into<String>) -> Verdict {
        Verdict::Refuse(Self {
            request: request.into(),
            arg: None,
        })
    }

    /// Whether refusing it means something asked for what would expose the key ([`exposes`]).
    pub fn exposes(&self) -> bool {
        exposes(&self.request, self.arg)
    }
}

/// The `GETINFO` subcommands the door passes on: none names a key, a file, a socket, a process or
/// an environment.
pub const GETINFO_PASSED: &[&str] = &[
    "version",
    "restricted",
    "s2k_count",
    "s2k_count_cal",
    "s2k_time",
    "scd_running",
    "jent_active",
];

/// gpg-agent's `GETINFO` subcommands (2.2's and 2.4's), as a refusal row may name them; any other
/// word is kept as `(another)`.
pub const GETINFO_WORDS: &[&str] = &[
    "version",
    "pid",
    "socket_name",
    "ssh_socket_name",
    "extra_socket_name",
    "browser_socket_name",
    "scd_running",
    "std_env_names",
    "std_session_env",
    "std_startup_env",
    "connections",
    "jent_active",
    "s2k_count",
    "s2k_count_cal",
    "s2k_time",
    "restricted",
    "cmd_has_option",
];

/// The `SCD` subcommands a refusal row may name, each a read of the card that uses no key: its
/// serial number (gpg's `--clearsign` asks it, 2.2 and 2.4 alike) and `GETINFO`. Any other is
/// kept as `(another)`, and counts as one that could use a key.
pub const SCD_WORDS: &[&str] = &["SERIALNO", "GETINFO"];

/// The one option of `KEYINFO` a refusal row may name, and only where nothing else is asked with it: the list of the
/// agent's keys by their keygrips, and whether each is unlocked. It reads no key and no passphrase, and uses none.
pub const KEYINFO_WORDS: &[&str] = &["--list"];

/// A first argument that is no word of the lists above.
pub const ANOTHER: &str = "(another)";

/// Whether a refused request (`request`, its row's command word, and `arg`, its row's first
/// argument when kept) could have read, changed or used a key or its passphrase: the one
/// classification of a refusal, which DEFCON reads (`defcon/signals.rs`). Only a closed list is
/// harmless: any `GETINFO` (the agent's `GETINFO` answers about the agent itself, never about a
/// key), `SCD SERIALNO` and `SCD GETINFO`, and `KEYINFO --list` with nothing beside it. A row that kept no
/// argument (an old one, or a `KEYINFO` that asked for more) still counts as one that could have.
pub fn exposes(request: &str, arg: Option<&str>) -> bool {
    let harmless = match request {
        "GETINFO" => true,
        "SCD" => arg.is_some_and(|a| SCD_WORDS.contains(&a)),
        "KEYINFO" => arg.is_some_and(|a| KEYINFO_WORDS.contains(&a)),
        _ => false,
    };
    !harmless
}

/// The word of `list` that `w` is, or [`ANOTHER`].
fn kept(w: Option<&&[u8]>, list: &[&'static str], upper: bool) -> Option<&'static str> {
    let w = w?;
    let w = String::from_utf8_lossy(w);
    let w = if upper {
        w.to_ascii_uppercase()
    } else {
        w.into_owned()
    };
    Some(list.iter().find(|k| **k == w).copied().unwrap_or(ANOTHER))
}

/// One connection's view: the key's parts, and the part `SIGKEY` chose.
pub struct Filter<'a> {
    parts: &'a Parts,
    chosen: Option<String>,
}

/// `w` as a keygrip, upper case, when it is one: 40 hex digits.
fn keygrip(w: &[u8]) -> Option<String> {
    (w.len() == GRIP && w.iter().all(u8::is_ascii_hexdigit))
        .then(|| String::from_utf8_lossy(w).to_ascii_uppercase())
}

/// Whether `w` is a hash for `SETHASH`: an even count of hex digits, 2 to 128 (SHA-512's).
fn is_hash(w: &[u8]) -> bool {
    !w.is_empty()
        && w.len() <= 128
        && w.len().is_multiple_of(2)
        && w.iter().all(u8::is_ascii_hexdigit)
}

/// Whether `w` is `SETHASH`'s algorithm: libgcrypt's number, one to three digits.
fn is_algo(w: &[u8]) -> bool {
    !w.is_empty() && w.len() <= 3 && w.iter().all(u8::is_ascii_digit)
}

/// Whether `w` is `HAVEKEY`'s `--list` or `--list=<n>`.
fn is_list(w: &[u8]) -> bool {
    w == b"--list"
        || w.strip_prefix(b"--list=")
            .is_some_and(|n| !n.is_empty() && n.len() <= 6 && n.iter().all(u8::is_ascii_digit))
}

impl<'a> Filter<'a> {
    pub fn new(parts: &'a Parts) -> Self {
        Self {
            parts,
            chosen: None,
        }
    }

    /// The verdict on one line (its LF dropped).
    pub fn judge(&mut self, line: &[u8]) -> Verdict {
        if line.is_empty() || line[0] == b'#' {
            return Verdict::Quiet;
        }
        // Assuan's lines are plain: a byte under a space (a CR, a NUL, a tab inside a word) or a DEL
        // is no line gpg sends, and a reader that took it apart otherwise could be told apart from
        // the agent's.
        let plain = line.iter().all(|&b| b >= 0x20 && b != 0x7f);
        if line.len() > LINE_MAX || !plain {
            return Refused::word("(a line that is not plain text)");
        }
        let end = line.iter().position(|&b| b == b' ').unwrap_or(line.len());
        let word = &line[..end];
        let named = !word.is_empty()
            && word
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-');
        if !named {
            return Refused::word("(a line that names no request)");
        }
        let verb = String::from_utf8_lossy(word).to_ascii_uppercase();
        let mut rest = &line[end..];
        while let [b' ', tail @ ..] = rest {
            rest = tail;
        }
        let args: Vec<&[u8]> = rest
            .split(|&b| b == b' ')
            .filter(|w| !w.is_empty())
            .collect();
        match verb.as_str() {
            "RESET" if args.is_empty() => {
                self.chosen = None;
                Verdict::Pass(b"RESET".to_vec())
            }
            "NOP" => Verdict::Ok,
            "BYE" => Verdict::Bye,
            "OPTION" => Verdict::Ok,
            "GETINFO" => {
                let passed = match args.as_slice() {
                    [w] => GETINFO_PASSED.iter().find(|k| k.as_bytes() == *w),
                    _ => None,
                };
                match passed {
                    Some(k) => Verdict::Pass(format!("GETINFO {k}").into_bytes()),
                    None => Verdict::Refuse(Refused {
                        request: verb,
                        arg: kept(args.first(), GETINFO_WORDS, false),
                    }),
                }
            }
            "SCD" => Verdict::Refuse(Refused {
                request: verb,
                arg: kept(args.first(), SCD_WORDS, true),
            }),
            "HAVEKEY" => self.havekey(&args),
            "KEYINFO" => match args.as_slice() {
                [w] => match keygrip(w) {
                    Some(g) if self.parts.all.contains(&g) => {
                        Verdict::Pass(format!("KEYINFO {g}").into_bytes())
                    }
                    Some(_) => Verdict::NoKey,
                    None => Verdict::Refuse(Refused {
                        request: verb,
                        arg: kept(Some(w), KEYINFO_WORDS, false),
                    }),
                },
                _ => Refused::word(verb),
            },
            "SIGKEY" => match args.as_slice() {
                [w] => match keygrip(w) {
                    Some(g) if self.parts.sign.contains(&g) => {
                        let out = format!("SIGKEY {g}").into_bytes();
                        self.chosen = Some(g);
                        Verdict::Pass(out)
                    }
                    _ => Refused::word(verb),
                },
                _ => Refused::word(verb),
            },
            "SETKEYDESC" if !rest.is_empty() => {
                let mut out = b"SETKEYDESC ".to_vec();
                out.extend_from_slice(rest);
                Verdict::Pass(out)
            }
            "SETHASH" => match args.as_slice() {
                [algo, hash] if is_algo(algo) && is_hash(hash) => Verdict::Pass(
                    format!(
                        "SETHASH {} {}",
                        String::from_utf8_lossy(algo),
                        String::from_utf8_lossy(hash).to_ascii_uppercase()
                    )
                    .into_bytes(),
                ),
                _ => Refused::word(verb),
            },
            "PKSIGN" if args.is_empty() => match &self.chosen {
                Some(g) => Verdict::Sign(g.clone()),
                None => Refused::word(verb),
            },
            _ => Refused::word(verb),
        }
    }

    /// `HAVEKEY`: `--list[=N]` answered here with the key's parts; keygrips asked about, of which
    /// the key's own go to the agent and any other is dropped (none left: "no secret key").
    fn havekey(&self, args: &[&[u8]]) -> Verdict {
        if let [w] = args {
            if is_list(w) {
                return Verdict::Listed(self.parts.all.clone());
            }
        }
        if args.is_empty() {
            return Refused::word("HAVEKEY");
        }
        let mut keep: Vec<String> = Vec::new();
        for w in args {
            let Some(g) = keygrip(w) else {
                return Refused::word("HAVEKEY");
            };
            if self.parts.all.contains(&g) && !keep.contains(&g) {
                keep.push(g);
            }
        }
        if keep.is_empty() {
            return Verdict::NoKey;
        }
        Verdict::Pass(format!("HAVEKEY {}", keep.join(" ")).into_bytes())
    }
}

/// `HAVEKEY --list`'s answer: the parts' keygrips as the agent sends them, 20 bytes each, in data
/// lines with every byte escaped (`%XX`, which a client reads back whatever the byte), at most
/// 16 to a line so no line passes [`LINE_MAX`].
pub fn listed(parts: &[String]) -> Vec<String> {
    let mut lines = Vec::new();
    for chunk in parts.chunks(16) {
        let mut line = String::from("D ");
        for g in chunk {
            for pair in g.as_bytes().chunks(2) {
                line.push('%');
                line.push_str(&String::from_utf8_lossy(pair));
            }
        }
        lines.push(line);
    }
    lines
}
