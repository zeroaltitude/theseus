//! The door's server: one Unix socket, which the mask binds where a job's gpg looks for its agent
//! (`theseus_kernel::mask::MaskDoor`). Each connection is a job's gpg: the door opens one to the
//! real agent for it, sets the agent's options itself ([`OWN_OPTION`]), and then judges every line
//! the job sends ([`super::filter`]): what passes goes to the agent made again, the agent's answer
//! comes back, and an inquiry from the agent is cancelled here, never relayed, so a job is never
//! asked for (or can never supply) anything. A refusal and a signature are each told to the
//! [`Desk`], which records them; before a signature the desk unlocks the key if it is locked.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};

use super::filter::{listed, Filter, Refused, Verdict, LINE_MAX};
use super::Parts;

/// What the door says to the agent before anything of the job's: no pinentry, ever. A key that is
/// locked is refused at once instead of the agent asking the owner, on his desktop or terminal,
/// for a passphrase a job wants, and the loopback mode, which would ask the job, is never on.
pub const OWN_OPTION: &str = "OPTION pinentry-mode=error";

/// How long a job's gpg may say nothing, and how long the agent may take to answer.
const IDLE: Duration = Duration::from_secs(60);
const AGENT_WAIT: Duration = Duration::from_secs(30);

/// How many jobs may hold a connection at once: past it, a new one is closed at once.
const AT_ONCE: usize = 8;

/// libgpg-error's codes, from the agent (source 4): "Forbidden", "No secret key", "No agent
/// running".
const FORBIDDEN: &str = "ERR 67109115 Forbidden <GPG Agent>";
const NO_KEY: &str = "ERR 67108881 No secret key <GPG Agent>";
const NO_AGENT: &str = "ERR 67108941 No agent running <GPG Agent>";

/// What the door tells, and what it asks before a signature.
pub trait Desk: Send + Sync + 'static {
    /// Before a signature with `part`: unlock the key if it is locked, or do nothing.
    fn unlock<'a>(&'a self, part: &'a str) -> BoxFuture<'a, ()>;
    /// The agent is not answering: start it, as gpg itself would have.
    fn launch(&self) -> BoxFuture<'_, ()>;
    /// A signature's outcome: the part's first eight digits, the asking process, the refusal.
    fn signed(&self, part: &str, pid: Option<u32>, error: Option<&str>);
    /// A refused request as its row keeps it (its word, and its first argument only when that is
    /// one of the protocol's own words), and the asking process.
    fn refused(&self, refused: &Refused, pid: Option<u32>);
}

/// A door: where the real agent listens, the key's parts, and its desk.
pub struct Door {
    pub agent: PathBuf,
    pub parts: Parts,
    pub desk: Arc<dyn Desk>,
}

/// Serve `listener` for as long as it is open: each connection on its own task, [`AT_ONCE`] at most.
pub async fn serve(door: Arc<Door>, listener: UnixListener) {
    let room = Arc::new(tokio::sync::Semaphore::new(AT_ONCE));
    loop {
        let Ok((client, _)) = listener.accept().await else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let Ok(permit) = room.clone().try_acquire_owned() else {
            drop(client);
            continue;
        };
        let door = door.clone();
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(e) = door.connection(client).await {
                tracing::debug!(error = %e, "signing door: a connection ended");
            }
        });
    }
}

/// One line from `r`, its LF dropped; `Ok(false)` at a clean end. A line longer than [`LINE_MAX`],
/// or one cut off by the end, is an error: the connection closes.
pub async fn read_line<R: AsyncBufRead + Unpin>(
    r: &mut R,
    out: &mut Vec<u8>,
) -> std::io::Result<bool> {
    let long = || std::io::Error::new(std::io::ErrorKind::InvalidData, "a line over the limit");
    out.clear();
    loop {
        let avail = r.fill_buf().await?;
        if avail.is_empty() {
            return match out.is_empty() {
                true => Ok(false),
                false => Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "a line with no end",
                )),
            };
        }
        if let Some(i) = avail.iter().position(|&b| b == b'\n') {
            if out.len() + i > LINE_MAX {
                return Err(long());
            }
            out.extend_from_slice(&avail[..i]);
            r.consume(i + 1);
            return Ok(true);
        }
        let n = avail.len();
        if out.len() + n > LINE_MAX {
            return Err(long());
        }
        out.extend_from_slice(avail);
        r.consume(n);
    }
}

/// How the agent ended its answer.
#[derive(Debug, PartialEq, Eq)]
pub enum Ended {
    Ok,
    /// Its `ERR` line's words after the code.
    Err(String),
}

/// An agent connection's two halves.
pub struct Agent {
    r: BufReader<tokio::net::unix::OwnedReadHalf>,
    w: tokio::net::unix::OwnedWriteHalf,
}

impl Agent {
    /// A connection to the agent at `path`, its greeting read.
    pub async fn open(path: &std::path::Path) -> std::io::Result<Agent> {
        let s = UnixStream::connect(path).await?;
        let (r, w) = s.into_split();
        let mut a = Agent {
            r: BufReader::new(r),
            w,
        };
        let mut line = Vec::new();
        let read = tokio::time::timeout(AGENT_WAIT, read_line(&mut a.r, &mut line)).await;
        match read {
            Ok(Ok(true)) if line.starts_with(b"OK") => Ok(a),
            _ => Err(std::io::Error::other("the agent did not greet")),
        }
    }

    /// Send `line` and read the answer: each `S`, `D` and `#` line to `out` (when there is one), an
    /// inquiry cancelled here, then how it ended. Anything else from the agent ends the connection.
    pub async fn ask<W: AsyncWrite + Unpin>(
        &mut self,
        line: &[u8],
        mut out: Option<&mut W>,
    ) -> std::io::Result<Ended> {
        self.w.write_all(line).await?;
        self.w.write_all(b"\n").await?;
        let mut got = Vec::new();
        loop {
            let read = tokio::time::timeout(AGENT_WAIT, read_line(&mut self.r, &mut got)).await;
            match read {
                Ok(Ok(true)) => {}
                Ok(Ok(false)) => return Err(std::io::Error::other("the agent closed")),
                Ok(Err(e)) => return Err(e),
                Err(_) => return Err(std::io::Error::other("the agent took too long")),
            }
            if got == b"OK" || got.starts_with(b"OK ") {
                if let Some(o) = out.as_mut() {
                    o.write_all(&got).await?;
                    o.write_all(b"\n").await?;
                }
                return Ok(Ended::Ok);
            }
            if got.starts_with(b"ERR ") {
                if let Some(o) = out.as_mut() {
                    o.write_all(&got).await?;
                    o.write_all(b"\n").await?;
                }
                let words = String::from_utf8_lossy(&got[4..]);
                let words = words.split_once(' ').map_or("", |(_, w)| w).trim();
                // The agent's own error words: no request argument and no secret (the door never
                // sends a value the agent could echo), kept short for a row, by characters.
                // plain cut: the agent's error words, never a value
                return Ok(Ended::Err(words.chars().take(120).collect()));
            }
            if got.starts_with(b"INQUIRE") {
                self.w.write_all(b"CAN\n").await?;
                continue;
            }
            if got.starts_with(b"S ") || got.starts_with(b"D ") || got.starts_with(b"#") {
                if let Some(o) = out.as_mut() {
                    o.write_all(&got).await?;
                    o.write_all(b"\n").await?;
                }
                continue;
            }
            return Err(std::io::Error::other("the agent said something unknown"));
        }
    }

    /// The pid the agent says it has on this connection (`GETINFO pid`), or None when it says none.
    pub async fn pid(&mut self) -> std::io::Result<Option<u32>> {
        let mut lines: Vec<u8> = Vec::new();
        let ended = self.ask(b"GETINFO pid", Some(&mut lines)).await?;
        if ended != Ended::Ok {
            return Ok(None);
        }
        Ok(String::from_utf8_lossy(&lines)
            .lines()
            .find_map(|l| l.strip_prefix("D ")?.trim().parse::<u32>().ok()))
    }

    /// `KEYINFO <part>`'s cached field: whether the agent holds the part's passphrase now.
    pub async fn cached(&mut self, part: &str) -> std::io::Result<bool> {
        let mut lines: Vec<u8> = Vec::new();
        let ended = self
            .ask(format!("KEYINFO {part}").as_bytes(), Some(&mut lines))
            .await?;
        if ended != Ended::Ok {
            return Ok(false);
        }
        // S KEYINFO <keygrip> <type> <serialno> <idstr> <cached> <protection> ...
        let text = String::from_utf8_lossy(&lines);
        Ok(text
            .lines()
            .filter(|l| l.starts_with("S KEYINFO "))
            .any(|l| l.split(' ').nth(6) == Some("1")))
    }
}

impl Door {
    /// The agent, started once when it does not answer.
    async fn agent(&self) -> std::io::Result<Agent> {
        match Agent::open(&self.agent).await {
            Ok(a) => Ok(a),
            Err(_) => {
                self.desk.launch().await;
                Agent::open(&self.agent).await
            }
        }
    }

    /// One job's connection, to its end.
    async fn connection(&self, client: UnixStream) -> std::io::Result<()> {
        let cred = client.peer_cred()?;
        // SAFETY: geteuid cannot fail.
        let me = unsafe { libc::geteuid() };
        if cred.uid() != me {
            return Ok(());
        }
        let pid = cred.pid().and_then(|p| u32::try_from(p).ok());
        let (cr, mut cw) = client.into_split();
        let mut cr = BufReader::new(cr);
        let Ok(mut agent) = self.agent().await else {
            return said(&mut cw, NO_AGENT).await;
        };
        if agent
            .ask(OWN_OPTION.as_bytes(), None::<&mut Vec<u8>>)
            .await?
            != Ended::Ok
        {
            return Ok(());
        }
        said(&mut cw, "OK Pleased to meet you: Theseus's signing door").await?;
        let mut filter = Filter::new(&self.parts);
        let mut line = Vec::new();
        loop {
            match tokio::time::timeout(IDLE, read_line(&mut cr, &mut line)).await {
                Ok(Ok(true)) => {}
                _ => return Ok(()),
            }
            let verdict = filter.judge(&line);
            if !self.act(verdict, &mut agent, &mut cw, pid).await? {
                return Ok(());
            }
        }
    }

    /// One verdict carried out: answered here, or the line sent to the agent and its answer back.
    /// False once the connection should close.
    async fn act<W: AsyncWrite + Unpin>(
        &self,
        verdict: Verdict,
        agent: &mut Agent,
        cw: &mut W,
        pid: Option<u32>,
    ) -> std::io::Result<bool> {
        match verdict {
            Verdict::Quiet => {}
            Verdict::Ok => said(cw, "OK").await?,
            Verdict::Bye => {
                said(cw, "OK closing connection").await?;
                return Ok(false);
            }
            Verdict::NoKey => said(cw, NO_KEY).await?,
            Verdict::Listed(parts) => {
                for l in listed(&parts) {
                    said(cw, &l).await?;
                }
                said(cw, "OK").await?;
            }
            Verdict::Refuse(refused) => {
                self.desk.refused(&refused, pid);
                said(cw, FORBIDDEN).await?;
            }
            Verdict::Pass(l) => {
                agent.ask(&l, Some(cw)).await?;
            }
            Verdict::Sign(part) => {
                self.desk.unlock(&part).await;
                let ended = agent.ask(b"PKSIGN", Some(cw)).await.inspect_err(|_| {
                    let part = &part[..8];
                    self.desk
                        .signed(part, pid, Some("no answer reached the job"));
                })?;
                let error = match &ended {
                    Ended::Ok => None,
                    Ended::Err(w) => Some(w.as_str()),
                };
                self.desk.signed(&part[..8], pid, error);
            }
        }
        Ok(true)
    }
}

/// `line` and its LF, to the job.
async fn said<W: AsyncWrite + Unpin>(w: &mut W, line: &str) -> std::io::Result<()> {
    w.write_all(line.as_bytes()).await?;
    w.write_all(b"\n").await
}
