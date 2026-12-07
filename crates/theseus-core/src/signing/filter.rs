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
//! - `GETINFO version`;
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
//! `GETINFO`, any option of `HAVEKEY` but `--list`, of `KEYINFO`, `SETHASH` or `PKSIGN`, a data line
//! (`D`), `END` and `CAN` (the door relays no inquiry, so a job never answers one), and any line that
//! is not plain text.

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
    /// Refuse: answer "forbidden"; the agent hears nothing. The request's word, for the record.
    Refuse(String),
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
            return Verdict::Refuse("(a line that is not plain text)".into());
        }
        let end = line.iter().position(|&b| b == b' ').unwrap_or(line.len());
        let word = &line[..end];
        let named = !word.is_empty()
            && word
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-');
        if !named {
            return Verdict::Refuse("(a line that names no request)".into());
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
            "GETINFO" if args == [b"version".as_slice()] => {
                Verdict::Pass(b"GETINFO version".to_vec())
            }
            "HAVEKEY" => self.havekey(&args),
            "KEYINFO" => match args.as_slice() {
                [w] => match keygrip(w) {
                    Some(g) if self.parts.all.contains(&g) => {
                        Verdict::Pass(format!("KEYINFO {g}").into_bytes())
                    }
                    Some(_) => Verdict::NoKey,
                    None => Verdict::Refuse(verb),
                },
                _ => Verdict::Refuse(verb),
            },
            "SIGKEY" => match args.as_slice() {
                [w] => match keygrip(w) {
                    Some(g) if self.parts.sign.contains(&g) => {
                        let out = format!("SIGKEY {g}").into_bytes();
                        self.chosen = Some(g);
                        Verdict::Pass(out)
                    }
                    _ => Verdict::Refuse(verb),
                },
                _ => Verdict::Refuse(verb),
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
                _ => Verdict::Refuse(verb),
            },
            "PKSIGN" if args.is_empty() => match &self.chosen {
                Some(g) => Verdict::Sign(g.clone()),
                None => Verdict::Refuse(verb),
            },
            _ => Verdict::Refuse(verb),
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
            return Verdict::Refuse("HAVEKEY".into());
        }
        let mut keep: Vec<String> = Vec::new();
        for w in args {
            let Some(g) = keygrip(w) else {
                return Verdict::Refuse("HAVEKEY".into());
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
