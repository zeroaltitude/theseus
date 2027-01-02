//! Who this Theseus is to another (372): a pair of keys that it makes at its first start and keeps to itself, the first
//! step of two servers that trust each other. `docs/design/identity.md` has the why.
//!
//! - **Two keys, one identity** ([`pair`], the one place that names the algorithms). What is signed is signed by both, and
//!   counts only when both hold ([`pair::holds`]): never weaker than the older one, and it stands when that one falls.
//! - **The private half is in one file**, in a folder of its own beside the state folder ([`dir`]): what copies the state does
//!   not copy it. Nothing but this module reads it, and no function of it gives it out. It is on the floor and under
//!   every mask (`toolrun`), refused to every tool whatever the owner says ([`refuses`]), and held by the scrubber.
//! - **Never mended in silence.** A file or folder that others can read, that is somebody else's, or that does not read is
//!   said in health, and used no more. Only where there is none is one made, whole before it has its name.
//! - **Bound to its machine** ([`Machine`]): a key found on another one is set aside, never used, and a new one made.
//! - **In no record** ([`unkept`]): what prints it is written down without it.
//! - **Each use has a name** ([`Purpose`]), which is in what is signed: a signature for one never passes for another.

use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{bail, ensure, Context, Result};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256, Sha512};
use theseus_protocol::identity::{
    IdentityGetResult, IdentityHealth, IdentityKey, IdentityProveParams, IdentityProveResult,
    IdentitySignature,
};
use theseus_store::{kinds, NewRecord};
use zeroize::{Zeroize, Zeroizing};

use crate::owner_note::{note, Kind};
use crate::Core;

/// The key file's name in its folder, and the name it is written under first.
const FILE: &str = "key.json";
const NEW: &str = "key.json.new";
/// What this state knows of its identity: the public half alone; and the identity whose key was printed, once he was told.
const KNOWN: &str = "identity.known";
const PRINTED: &str = "identity.printed";
/// A longer file in the folder is no key's.
const MAX_FILE: u64 = 64 * 1024;

pub(crate) mod unkept;
use unkept::Unkept;

/// The algorithms: this module alone names them, and a third one is added here.
mod pair {
    use aws_lc_rs::encoding::{AsBigEndian, Curve25519SeedBin};
    use aws_lc_rs::signature::{
        Ed25519KeyPair, KeyPair, PqdsaKeyPair, UnparsedPublicKey, ED25519, ML_DSA_87,
        ML_DSA_87_SIGNING,
    };
    use zeroize::Zeroizing;

    /// In the order every list of keys, seeds and signatures here has.
    pub const NAMES: [&str; 2] = ["ed25519", "ml-dsa-87"];
    /// Ssh's own name of the first. It knows none for the second.
    pub const SSH: &str = "ssh-ed25519";

    pub struct Pair(Ed25519KeyPair, PqdsaKeyPair);

    impl Pair {
        pub fn make() -> Option<Pair> {
            let pq = PqdsaKeyPair::generate(&ML_DSA_87_SIGNING).ok()?;
            Some(Pair(Ed25519KeyPair::generate().ok()?, pq))
        }

        /// The pair its seeds make: any seed makes one, so the caller checks that it is the one it means.
        pub fn read(seeds: [&[u8]; 2]) -> Option<Pair> {
            let pq = PqdsaKeyPair::from_seed(&ML_DSA_87_SIGNING, seeds[1]).ok()?;
            Some(Pair(
                Ed25519KeyPair::from_seed_unchecked(seeds[0]).ok()?,
                pq,
            ))
        }

        pub fn seeds(&self) -> Option<[Zeroizing<Vec<u8>>; 2]> {
            let a: Curve25519SeedBin = self.0.seed().ok()?.as_be_bytes().ok()?;
            let b = self.1.seed().ok()?;
            Some([a.as_ref(), b.as_ref()].map(|s| Zeroizing::new(s.to_vec())))
        }

        pub fn public(&self) -> [&[u8]; 2] {
            [self.0.public_key().as_ref(), self.1.public_key().as_ref()]
        }

        pub fn sign(&self, bytes: &[u8]) -> Option<[Vec<u8>; 2]> {
            Some([self.one(0, bytes)?, self.one(1, bytes)?])
        }
    }

    impl Pair {
        /// One key's signature alone, for the line to another server, where each key has its own part (374).
        pub fn one(&self, which: usize, bytes: &[u8]) -> Option<Vec<u8>> {
            if which == 0 {
                return Some(self.0.try_sign(bytes).ok()?.as_ref().to_vec());
            }
            let mut pq = vec![0; ML_DSA_87_SIGNING.signature_len()];
            let n = self.1.sign(bytes, &mut pq).ok()?;
            pq.truncate(n);
            Some(pq)
        }
    }

    /// Whether both signatures of `bytes` hold: one alone is none.
    pub fn holds(public: [&[u8]; 2], bytes: &[u8], signed: [&[u8]; 2]) -> bool {
        UnparsedPublicKey::new(&ED25519, public[0])
            .verify(bytes, signed[0])
            .is_ok()
            && UnparsedPublicKey::new(&ML_DSA_87, public[1])
                .verify(bytes, signed[1])
                .is_ok()
    }
}

/// What a signature of this identity is for. A new use is a new word here.
#[derive(Debug, Clone, Copy)]
enum Purpose {
    /// `identity.prove`.
    Prove,
}

impl Purpose {
    const fn namespace(self) -> &'static str {
        match self {
            Purpose::Prove => "identity-prove@theseus",
        }
    }
}

/// The key file.
#[derive(Serialize, Deserialize)]
struct Kept {
    version: u32,
    /// What its seeds make, so that one that changed on the disk is not taken for another identity.
    id: String,
    made_ms: u64,
    /// Where it was made.
    #[serde(default)]
    machine: Machine,
    keys: Vec<KeptKey>,
}

#[derive(Serialize, Deserialize)]
struct KeptKey {
    algorithm: String,
    seed: String,
}

impl Drop for KeptKey {
    fn drop(&mut self) {
        self.seed.zeroize();
    }
}

/// The identity of this daemon, ready to sign.
pub struct Identity {
    pair: pair::Pair,
    sha256: [u8; 32],
    made_ms: u64,
    /// Made just now in the place of one of another machine.
    moved: bool,
    /// Whether it can be told from a copy on another machine.
    bound: bool,
}

/// How it stands with the identity of this daemon.
pub enum Stand {
    Ready(Box<Identity>),
    Broken(String),
    None(String),
}

/// What the daemon says of it, and the identity it signs with.
pub struct Standing {
    pub(crate) said: IdentityHealth,
    pub(crate) identity: Option<Arc<Identity>>,
}

/// The record of this state's identity ([`KNOWN`]).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Known {
    id: String,
    made_ms: u64,
    origin: String,
    before: Option<String>,
}

/// Where the key is: `[server] identity_dir`, else beside the state folder, named after it.
pub(crate) fn dir(cfg: &crate::Config) -> PathBuf {
    let beside = || {
        let state = cfg.state_dir();
        let mut name = state.file_name().unwrap_or_default().to_os_string();
        name.push("-identity");
        state.with_file_name(name)
    };
    let set = cfg.server.identity_dir.as_deref();
    theseus_tools::paths::canonical_best_effort(&set.map_or_else(beside, crate::config::expand))
}

/// Why no tool may take `paths`: one of them is the key's folder `dir`, in it, or a copy beside it. No yes changes this,
/// for what a tool reads stands in a conversation from then on.
pub(crate) fn refuses<'a>(
    dir: &Path,
    mut paths: impl Iterator<Item = &'a PathBuf>,
) -> Option<String> {
    let own = [dir.to_path_buf()];
    let in_it = |p: &PathBuf| {
        let p = theseus_tools::paths::canonical_best_effort(p);
        p.starts_with(dir) || crate::toolrun::in_a_copy(&p, &own)
    };
    paths.any(in_it).then(|| {
        "the folder of this Theseus's own identity key is closed to every tool, whoever asks: \
         look_theseus (build) and `theseus identity` give its public half"
            .to_string()
    })
}

/// What tells this machine from another and says nothing about it: a hash of each id it has. A copy of a whole disk carries
/// `/etc/machine-id` along, so on EC2 the instance's own id stands beside it, which the board says there and any user may read.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Machine {
    id: Option<String>,
    board: Option<String>,
}

impl Machine {
    fn here() -> Self {
        let read = |p: &&str| {
            let s = fs::read_to_string(p).ok()?.trim().to_string();
            (!s.is_empty() && s != "uninitialized").then_some(s)
        };
        let hash = |s: String| hex::encode(sha256(&[b"theseus-identity-machine", s.as_bytes()]));
        let id = ["/etc/machine-id", "/var/lib/dbus/machine-id"];
        let board = read(&"/sys/class/dmi/id/board_asset_tag").filter(|t| t.starts_with("i-"));
        Machine {
            id: id.iter().find_map(read).map(hash),
            board: board.map(hash),
        }
    }

    /// Whether an id that both have differs. One that could not be read says nothing: a lost key breaks every pairing.
    fn is_another(&self, now: &Machine) -> bool {
        let differ = |a: &Option<String>, b: &Option<String>| a.is_some() && b.is_some() && a != b;
        differ(&self.id, &now.id) || differ(&self.board, &now.board)
    }

    /// Whether a key made here would be known for a copy on another machine, as it stands `now`.
    fn tells(&self, now: &Machine) -> bool {
        let there = |a: &Option<String>, b: &Option<String>| a.is_none() || b.is_some();
        *self != Machine::default() && there(&self.id, &now.id) && there(&self.board, &now.board)
    }
}

/// The forms a seed is looked for in: as the file has it, but without the `=` at its end, which a search for words leaves out;
/// and as hex, its first 60 digits, where `xxd -p` breaks the line (the last four say nothing of use).
fn forms(seed: &str) -> Vec<(String, &'static str)> {
    let mut forms = vec![(seed.trim_end_matches('=').to_string(), "")];
    if let Some(raw) = B64.decode(seed).ok().filter(|raw| raw.len() == 32) {
        let digits = hex::encode(&raw[..30]);
        forms.push((digits.to_uppercase(), "-hex-upper"));
        forms.push((digits, "-hex"));
    }
    forms
}

/// Every seed a file in `dir` holds: of the key in use, of one set aside or refused, and of a file that is not whole.
fn seeds_in(dir: &Path) -> Vec<String> {
    let mut seeds = Vec::new();
    for f in fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = f.path();
        if fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE) {
            let bytes = Zeroizing::new(fs::read(&p).unwrap_or_default());
            let text = Zeroizing::new(String::from_utf8_lossy(&bytes).into_owned());
            let after = text.split("\"seed\"").skip(1);
            seeds.extend(after.filter_map(|s| s.split('"').nth(1).map(str::to_string)));
        }
    }
    seeds
}

fn or(s: Option<String>) -> String {
    s.unwrap_or_default()
}

/// Each of `parts` with its length before it, as ssh writes a string: no two lists of them read alike.
fn strings(parts: &[&[u8]]) -> Vec<u8> {
    parts.iter().fold(Vec::new(), |mut out, p| {
        out.extend((p.len() as u32).to_be_bytes());
        out.extend(*p);
        out
    })
}

fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    Sha256::digest(strings(parts)).into()
}

/// What two public keys are known by together.
fn fingerprint(a: &[u8], b: &[u8]) -> [u8; 32] {
    let [an, bn] = pair::NAMES.map(str::as_bytes);
    sha256(&[b"theseus-identity", an, a, bn, b])
}

/// The identity of the daemon that `cfg` starts. In the state folder it would be in every copy of the state: not there.
pub fn start(cfg: &crate::Config) -> Stand {
    let dir = dir(cfg);
    if dir.starts_with(theseus_tools::paths::canonical_best_effort(
        &cfg.state_dir(),
    )) {
        let why = "[server] identity_dir is in the state folder, and every copy of the state would hold the key: name a \
                   folder outside it";
        return Stand::Broken(why.into());
    }
    open(&dir, Machine::here())
}

/// The identity in `dir`, made there when there is none, on the machine that `machine` names.
fn open(dir: &Path, machine: Machine) -> Stand {
    match opened(dir, machine) {
        Ok(i) => Stand::Ready(Box::new(i)),
        Err(e) => Stand::Broken(format!("{e:#}")),
    }
}

fn opened(dir: &Path, machine: Machine) -> Result<Identity> {
    match fs::DirBuilder::new().mode(0o700).create(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => {
            return Err(e).with_context(|| format!("{} could not be made", dir.display()))
        }
        _ => {}
    }
    own(dir, true)?;
    // Two daemons that start at once make one key: the second finds the first one's.
    let held = File::open(dir)?;
    held.lock().context("its folder could not be locked")?;
    let path = dir.join(FILE);
    let mut moved = false;
    if fs::symlink_metadata(&path).is_ok() {
        own(&path, false)?;
        let (kept, mut identity) = read(&path)?;
        if !kept.machine.is_another(&machine) {
            identity.bound = kept.machine.tells(&machine);
            return Ok(identity);
        }
        let aside = format!(
            "set-aside-{}-{}.json",
            kept.made_ms,
            &kept.id[kept.id.len() - 8..]
        );
        fs::rename(&path, dir.join(aside)).context("another machine's key was not set aside")?;
        moved = true;
    }
    make(dir, machine, moved)
}

/// That `path` is what it should be, this user's, and nobody else's to read.
fn own(path: &Path, folder: bool) -> Result<()> {
    let said = path.display();
    let m = fs::symlink_metadata(path).with_context(|| format!("{said} cannot be read"))?;
    let kind = if folder { m.is_dir() } else { m.is_file() };
    ensure!(
        kind,
        "{said} is a link or no {}",
        ["file", "folder"][usize::from(folder)]
    );
    // SAFETY: geteuid cannot fail.
    ensure!(
        m.uid() == unsafe { libc::geteuid() },
        "{said} is another user's"
    );
    let mode = m.mode() & 0o777;
    let should = if folder { "700" } else { "600" };
    ensure!(
        mode & 0o077 == 0,
        "others may read {said} (mode {mode:o}), so its key may be known: `chmod {should}` it if you are sure that \
         nobody did, or take the folder away for a new identity"
    );
    Ok(())
}

fn read(path: &Path) -> Result<(Kept, Identity)> {
    let said = path.display();
    let text = Zeroizing::new(fs::read(path).with_context(|| format!("{said} cannot be read"))?);
    // Never the parser's own words: they may quote the file.
    let kept: Kept =
        serde_json::from_slice(&text).map_err(|_| anyhow::anyhow!("{said} is not whole"))?;
    let names: Vec<&str> = kept.keys.iter().map(|k| k.algorithm.as_str()).collect();
    ensure!(
        kept.version == 1 && names == pair::NAMES,
        "{said} is of a kind this build does not know (version {}, {})",
        kept.version,
        names.join(" and ")
    );
    let seeds: Vec<Zeroizing<Vec<u8>>> = (kept.keys.iter())
        .map(|k| Zeroizing::new(B64.decode(&k.seed).unwrap_or_default()))
        .collect();
    let pair = pair::Pair::read([&seeds[0], &seeds[1]]);
    let identity = pair.map(|p| Identity::of(p, kept.made_ms));
    match identity.filter(|i| i.id() == kept.id) {
        Some(i) => Ok((kept, i)),
        None => bail!("{said} does not hold the key it names"),
    }
}

/// A new pair, whole on the disk before it has its name.
fn make(dir: &Path, machine: Machine, moved: bool) -> Result<Identity> {
    let pair = pair::Pair::make().context("the system gave no key")?;
    let seeds = pair.seeds().context("the new key could not be kept")?;
    let made_ms = theseus_protocol::now_unix_ms();
    let identity = Identity {
        moved,
        bound: machine.tells(&machine),
        ..Identity::of(pair, made_ms)
    };
    let keys = pair::NAMES.iter().zip(&seeds).map(|(a, s)| KeptKey {
        algorithm: (*a).into(),
        seed: B64.encode(s.as_slice()),
    });
    let kept = Kept {
        version: 1,
        id: identity.id(),
        made_ms,
        machine,
        keys: keys.collect(),
    };
    let text = Zeroizing::new(serde_json::to_vec_pretty(&kept)?);
    let new = dir.join(NEW);
    let _ = fs::remove_file(&new);
    let written = (|| {
        let mut f = File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&new)?;
        f.write_all(&text)?;
        f.sync_all()?;
        fs::rename(&new, dir.join(FILE))?;
        File::open(dir)?.sync_all()
    })();
    written.with_context(|| format!("no key could be written in {}", dir.display()))?;
    Ok(identity)
}

impl Identity {
    fn of(pair: pair::Pair, made_ms: u64) -> Self {
        let [a, b] = pair.public();
        let sha256 = fingerprint(a, b);
        Identity {
            pair,
            sha256,
            made_ms,
            moved: false,
            bound: false,
        }
    }

    /// The whole fingerprint.
    pub(crate) fn whole(&self) -> String {
        hex::encode(self.sha256)
    }

    /// This identity as it shows itself on the line to another server (374): the public halves, and what signs with each. What is
    /// signed there begins with TLS's own words, or with the line's (`theseus-link/1 frame`), and ssh's form with neither.
    pub(crate) fn shown(self: &Arc<Self>, name: &str) -> Option<theseus_mcp::link::Me> {
        let sign = |which| -> theseus_mcp::link::Sign {
            let me = self.clone();
            Arc::new(move |bytes| me.pair.one(which, bytes))
        };
        theseus_mcp::link::Me::new(name, self.pair.public(), [sign(0), sign(1)], fingerprint)
    }

    /// Somebody who has this server's ML-DSA key, and another Ed25519 key.
    #[cfg(test)]
    pub(crate) fn half_of_it(&self, name: &str) -> theseus_mcp::link::Me {
        let seeds = self.pair.seeds().expect("its seeds");
        let pair = pair::Pair::read([&[7; 32], seeds[1].as_slice()]).expect("a pair");
        let pair = Arc::new(pair);
        let sign = |which| -> theseus_mcp::link::Sign {
            let pair = pair.clone();
            Arc::new(move |bytes| pair.one(which, bytes))
        };
        theseus_mcp::link::Me::new(name, pair.public(), [sign(0), sign(1)], fingerprint)
            .expect("a name")
    }

    fn id(&self) -> String {
        let short = hex::encode(&self.sha256[..16]);
        format!("{}:{short}", pair::NAMES.join("+"))
    }

    /// The short fingerprint, in groups two people can read to each other.
    fn groups(&self) -> String {
        let short = hex::encode(&self.sha256[..16]);
        let groups: Vec<&str> = (0..8).map(|n| &short[n * 4..n * 4 + 4]).collect();
        groups.join(" ")
    }

    /// The first key as ssh has it on the wire.
    fn ssh_key(&self) -> Vec<u8> {
        strings(&[pair::SSH.as_bytes(), self.pair.public()[0]])
    }

    /// Both signatures of `bytes` for `purpose`, and the first as ssh reads it. What is signed is ssh's own form for a file's
    /// signature (its PROTOCOL.sshsig): it begins with words of its own and the purpose's name, so it is no login of ssh's, no
    /// handshake of TLS's, and nothing signed for another purpose.
    fn sign(&self, purpose: Purpose, bytes: &[u8]) -> Result<([Vec<u8>; 2], String)> {
        let of = purpose.namespace().as_bytes();
        let hash = Sha512::digest(bytes);
        let mut signed = b"SSHSIG".to_vec();
        signed.extend(strings(&[of, b"", b"sha512", &hash]));
        let both = self.pair.sign(&signed).context("it could not be signed")?;
        // A signature that came out wrong tells of the key: none leaves that does not hold.
        ensure!(
            pair::holds(self.pair.public(), &signed, [&both[0], &both[1]]),
            "the signature does not hold"
        );
        let mut blob = b"SSHSIG\0\0\0\x01".to_vec();
        let signature = strings(&[pair::SSH.as_bytes(), &both[0]]);
        blob.extend(strings(&[&self.ssh_key(), of, b"", b"sha512", &signature]));
        let text = B64.encode(blob);
        let lines: Vec<&str> = (0..text.len())
            .step_by(70)
            .map(|n| &text[n..text.len().min(n + 70)])
            .collect();
        let armored = format!(
            "-----BEGIN SSH SIGNATURE-----\n{}\n-----END SSH SIGNATURE-----\n",
            lines.join("\n")
        );
        Ok((both, armored))
    }
}

impl Core {
    /// Take up the identity the start found or made, once the store is open: this state knows it, or learns of it, and then
    /// there is a row, and a word to the owner where the one it knew is gone.
    pub fn take_identity(self: &std::sync::Arc<Self>, stand: Stand) {
        let (state, why, identity) = match stand {
            Stand::Ready(i) => {
                let loose = "an id of this machine could not be read, now or when the key was made: the key is used, and a copy \
                             of its disk on another machine is not noticed";
                (
                    "ready",
                    (!i.bound).then(|| loose.to_string()),
                    Some(Arc::<Identity>::from(i)),
                )
            }
            Stand::Broken(why) => ("broken", Some(why), None),
            Stand::None(why) => ("none", Some(why), None),
        };
        if state == "broken" {
            tracing::error!(why, "this Theseus has no identity: its key is not used");
        }
        let mut said = IdentityHealth {
            state: state.into(),
            why,
            ..Default::default()
        };
        self.hold_seeds(identity.as_deref());
        if let Some(i) = &identity {
            let k = self.known_identity(i).unwrap_or_else(|e| {
                tracing::error!(error = %format!("{e:#}"), "the identity was not written down");
                i.known(None)
            });
            (said.id, said.made_at_ms, said.origin, said.before) =
                (k.id, k.made_ms, k.origin, k.before);
            said.fingerprint = i.groups();
        }
        let whole = identity
            .as_ref()
            .map_or(String::new(), |i| hex::encode(i.sha256));
        said.name = self.cfg.server.name.clone();
        said.name_lacks = crate::server_name::lacks(said.name.as_deref(), &whole);
        let _ = self.identity.set(Standing { said, identity });
    }

    /// Hold the seeds of every key in the folder as every secret is held, so that what prints one is masked before it leaves;
    /// and keep them, and only them, out of what is written down here.
    fn hold_seeds(self: &std::sync::Arc<Self>, i: Option<&Identity>) {
        let used = i.and_then(|i| i.pair.seeds()).into_iter().flatten();
        let used = (used.zip(pair::NAMES)).map(|(s, name)| (B64.encode(s.as_slice()), name.into()));
        let others = seeds_in(&dir(&self.cfg)).into_iter().enumerate();
        let others = others.map(|(n, s)| (s, format!("unused-{}", n + 1)));
        let mut seeds: Vec<(String, String)> = Vec::new();
        for (s, name) in used.chain(others) {
            for (form, of) in forms(&s) {
                if crate::scrub::protectable(&form) && seeds.iter().all(|(v, _)| *v != form) {
                    seeds.push((form, format!("identity-key-{name}{of}")));
                }
            }
        }
        if seeds.is_empty() {
            return;
        }
        for (value, name) in &seeds {
            (self.secrets).hold(name, crate::secrets::Secret::new(value.clone()));
        }
        let unkept = std::sync::Arc::new(Unkept::new(seeds));
        let (store, met) = (unkept.clone(), unkept.clone());
        (self.store.inner()).keep_out(Box::new(move |text| store.out_of(text)));
        let _ = self.tools.unkept.set(unkept);
        let core = std::sync::Arc::downgrade(self);
        tokio::spawn(async move {
            met.met.notified().await;
            let said = core.upgrade().map(|c| c.say_printed());
            if let Some(Err(e)) = said {
                tracing::error!(error = %format!("{e:#}"), "the owner was not told that the identity key was printed");
            }
        });
    }

    /// One word to the owner, once for an identity: something printed its key.
    fn say_printed(&self) -> Result<()> {
        let id = (self.identity.get()).map_or(String::new(), |s| s.said.id.clone());
        tracing::warn!(
            id,
            "an identity key was printed: it was taken out of the record"
        );
        if self.store.get_meta::<String>(PRINTED)?.as_ref() == Some(&id) {
            return Ok(());
        }
        let text = note(
            Kind::Alert,
            "Something printed the private key of this Theseus",
            "A command or a message had it in its text. It was taken out before it was recorded or sent, so no \
             copy has it, but the program that printed it has seen it.",
            &format!(
                "If that was not you, stop Theseus, move the folder {} away and start again: it makes a new identity, and every \
                 server it was paired with has to be paired again. This is said once.",
                dir(&self.cfg).display()
            ),
        );
        let (post, mut frame) = self
            .outbox
            .stage_to_operator(None, serde_json::json!({"kind": "notice", "text": text}))?;
        frame.push(NewRecord::json(kinds::META, Some(PRINTED), &id)?);
        self.store.append(&frame)?;
        self.outbox.posted(&post);
        Ok(())
    }

    fn known_identity(&self, i: &Identity) -> Result<Known> {
        let before = self.store.get_meta::<Known>(KNOWN)?;
        if let Some(k) = before.as_ref().filter(|k| k.id == i.id()) {
            return Ok(k.clone());
        }
        let k = i.known(before);
        let row = crate::fact::identity::IdentitySet {
            id: &k.id,
            origin: &k.origin,
            before: k.before.as_deref(),
        };
        let mut frame = vec![
            NewRecord::json(kinds::META, Some(KNOWN), &k)?,
            crate::fact::row(&row, None, None)?,
        ];
        let because = match k.origin.as_str() {
            "restored" => Some(format!(
                "The key this state knew is not in {}: a copy of a state never brings it along.",
                dir(&self.cfg).display()
            )),
            "moved" => Some("The key that was here was made on another machine. It is set aside and never used.".into()),
            _ => None,
        };
        let post = because.map(|b| {
            let text = note(
                Kind::Fyi,
                "Theseus has a new identity",
                &b,
                &format!(
                    "It is {}. A server that knew the old one does not know this one, and can't tell it from a stranger's: \
                     pair it again there. Nothing else changes.",
                    i.groups()
                ),
            );
            self.outbox
                .stage_to_operator(None, serde_json::json!({"kind": "notice", "text": text}))
        });
        let post = post.transpose()?;
        if let Some((_, records)) = &post {
            frame.extend(records.iter().cloned());
        }
        self.store.append(&frame)?;
        if let Some((post, _)) = &post {
            self.outbox.posted(post);
        }
        Ok(k)
    }

    /// Health's word of it; none in a core that no daemon started.
    pub(crate) fn identity_health(&self) -> Option<IdentityHealth> {
        self.identity.get().map(|s| s.said.clone())
    }

    /// `identity.get`: the public half.
    pub(crate) fn identity_get(&self) -> IdentityGetResult {
        let Some(s) = self.identity.get() else {
            return IdentityGetResult::default();
        };
        let keys = |i: &Identity| {
            let ssh = format!("{} {} theseus", pair::SSH, B64.encode(i.ssh_key()));
            let of = |(n, public): (usize, &[u8])| IdentityKey {
                algorithm: pair::NAMES[n].into(),
                public: B64.encode(public),
                ssh: (n == 0).then(|| ssh.clone()),
            };
            i.pair.public().into_iter().enumerate().map(of).collect()
        };
        IdentityGetResult {
            identity: s.said.clone(),
            sha256: (s.identity.as_ref()).map_or(String::new(), |i| hex::encode(i.sha256)),
            keys: s.identity.as_deref().map(keys).unwrap_or_default(),
        }
    }

    /// `identity.prove`: the caller's own random word, signed for this one use. Bounded, and of letters no sentence is
    /// written in, so that nobody has a text signed.
    pub(crate) fn identity_prove(&self, p: IdentityProveParams) -> Result<IdentityProveResult> {
        let word = |b: u8| b.is_ascii_alphanumeric() || b"+/=_-".contains(&b);
        ensure!(
            (16..=128).contains(&p.nonce.len()) && p.nonce.bytes().all(word),
            "nonce: 16 to 128 letters, digits and + / = _ -, your own random ones"
        );
        let s = self.identity.get().context("no identity")?;
        let i = (s.identity.as_ref())
            .with_context(|| or(s.said.why.clone()))
            .context("this Theseus has no identity to prove")?;
        let (both, ssh) = i.sign(Purpose::Prove, p.nonce.as_bytes())?;
        let of = |(n, s): (usize, &Vec<u8>)| IdentitySignature {
            algorithm: pair::NAMES[n].into(),
            signature: B64.encode(s),
            ssh: (n == 0).then(|| ssh.clone()),
        };
        Ok(IdentityProveResult {
            id: i.id(),
            nonce: p.nonce,
            namespace: Purpose::Prove.namespace().into(),
            signatures: both.iter().enumerate().map(of).collect(),
        })
    }
}

impl Identity {
    /// What a state that knew `before` learns of this identity.
    fn known(&self, before: Option<Known>) -> Known {
        let origin = match (self.moved, &before) {
            (true, _) => "moved",
            (false, Some(_)) => "restored",
            (false, None) => "first",
        };
        Known {
            id: self.id(),
            made_ms: self.made_ms,
            origin: origin.into(),
            before: before.map(|k| k.id),
        }
    }
}

#[cfg(test)]
mod tests;
