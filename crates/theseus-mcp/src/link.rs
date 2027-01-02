//! The line between two Theseus servers (374): one TLS 1.3 connection, proven by both keys of each server's identity, on which
//! both ask and both answer in ordinary MCP (2026-07-28). `docs/design/partners.md` has the why.
//!
//! - **No certificates.** Each end shows its bare ML-DSA-87 key (RFC 7250). One version, one cipher, one key exchange, one
//!   signature, one protocol name: there is nothing to talk down.
//! - **Then the second key.** Each end sends one [`Frame`] of fixed size: its Ed25519 key, its name, and a signature over what the two
//!   ends of this very connection share (TLS's exporter) and which of them it is. So it holds here and nowhere else. Who the other is
//!   ([`Peer::id`]) is known only from both keys together.
//! - **Nothing else is read before that**, and whoever may not come in gets one byte.
//! - **Two servers that do not know each other yet** ([`Pairing`]) show their owners one code. The one who opened the connection
//!   seals a random number, the other sends its own, and only then is the seal opened: so nobody between them can work towards a
//!   code, and nobody can make keys until one fits.
//! - **Both ways on one connection** ([`Link`]): HTTP/2 lets only the end that opened it ask, so that end opens one lasting stream
//!   (`CONNECT`), and inside it the two change places.
//!
//! What a server may do, whom it knows, and what an owner says is the caller's. Any stream will do for a connection.

use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use aws_lc_rs::signature::{UnparsedPublicKey, ED25519};
use futures_util::future::BoxFuture;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::client::conn::http2::SendRequest;
use hyper::{Method, Request, Response};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use reqwest::header::HeaderMap;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{aws_lc_rs as provider, CryptoProvider};
use rustls::pki_types::{CertificateDer, ServerName, SubjectPublicKeyInfoDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::sign::{CertifiedKey, Signer, SigningKey};
use rustls::{CertificateError, CipherSuite, DigitallySignedStruct, SignatureScheme};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio_rustls::TlsStream;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::jsonrpc::{self, clip};
use crate::stateless;
use crate::types::Implementation;

const ALPN: &[u8] = b"theseus-link/1";
/// A raw ML-DSA-87 public key, and what its DER has before it (RFC 9881).
const RAW: usize = 2592;
const HEAD: [u8; 22] = [
    0x30, 0x82, 0x0a, 0x32, 0x30, 0x0b, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x03,
    0x13, 0x03, 0x82, 0x0a, 0x21, 0x00,
];
const NAME: usize = 128;
/// What the signature in a frame covers of it: the kind, the key, the word and the name.
const SIGNED: usize = 1 + 32 + 32 + NAME;
const FRAME: usize = SIGNED + 64;
/// The longest the other end may take over what no person has a part in.
const PROMPT: Duration = Duration::from_secs(10);
/// A question's body, and an answer's.
pub const ASK_MAX: usize = 64 << 10;
pub const ANSWER_MAX: usize = 256 << 10;
/// How long a connection that is not used any more waits for what still runs on it.
const DRAIN: Duration = Duration::from_secs(30);

type Id = [u8; 32];

/// Any stream that bytes go both ways on.
pub trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

/// What a server answers to one who wants in, as one byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Said {
    /// Come in; and a yes, and that it is done.
    Yes = 0,
    /// Its owner is asked.
    Asked = 1,
    No = 2,
    /// It does not know this server, or does not any more.
    Unknown = 3,
    /// The name belongs to another key, or is none.
    Name = 4,
    /// Not now: another is being asked about, or this one asked too often.
    Later = 5,
}

impl Said {
    fn read(b: u8) -> Option<Self> {
        use Said::{Asked, Later, Name, No, Unknown, Yes};
        [Yes, Asked, No, Unknown, Name, Later]
            .into_iter()
            .find(|s| *s as u8 == b)
    }
}

/// Why there is no line.
#[derive(Debug, thiserror::Error)]
pub enum End {
    #[error("{0}")]
    Broke(String),
    #[error("the server there holds another key than the one it was paired by")]
    OtherKey,
    #[error("{}", refused(*.0))]
    Refused(Said),
    /// The other end's own words, for a question it did not answer.
    #[error("{0}")]
    Answered(String),
}

fn refused(s: Said) -> &'static str {
    match s {
        Said::Unknown => "it does not know this server: pair the two again",
        Said::Name => "it does not take this server's name: the name is kept for another one",
        Said::Later => "it takes no request just now: try again in some minutes",
        Said::No | Said::Yes | Said::Asked => "its owner said no",
    }
}

impl From<io::Error> for End {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::UnexpectedEof => Self::Broke("it ended the connection".into()),
            _ => match e.get_ref().and_then(|e| e.downcast_ref()) {
                Some(rustls::Error::InvalidCertificate(
                    CertificateError::ApplicationVerificationFailure,
                )) => Self::OtherKey,
                _ => Self::Broke(format!(
                    "the connection failed: {}",
                    clip(&e.to_string(), 200)
                )),
            },
        }
    }
}

fn late<T>(_: T) -> End {
    End::Broke("it did not answer in time".into())
}

/// This server, as it shows itself on a line.
pub struct Me {
    name: [u8; NAME],
    id: Id,
    ed25519: [u8; 32],
    sign: Sign,
    id_of: IdOf,
    shown: Arc<CertifiedKey>,
    provider: Arc<CryptoProvider>,
}

/// One key's signature of some bytes. The key itself stays where it is kept.
pub type Sign = Arc<dyn Fn(&[u8]) -> Option<Vec<u8>> + Send + Sync>;
/// The identity two raw public keys make: Ed25519's and ML-DSA-87's.
pub type IdOf = fn(&[u8], &[u8]) -> Id;

impl Me {
    /// Ed25519 and ML-DSA-87, in this order: the raw public keys, and what signs with each.
    pub fn new(
        name: &str,
        [ed25519, ml_dsa]: [&[u8]; 2],
        sign: [Sign; 2],
        id_of: IdOf,
    ) -> Option<Self> {
        let mut provider = provider::default_provider();
        provider.kx_groups = vec![provider::kx_group::SECP384R1MLKEM1024];
        provider
            .cipher_suites
            .retain(|s| s.suite() == CipherSuite::TLS13_AES_256_GCM_SHA384);
        let [sign, tls] = sign;
        let der = [&HEAD[..], ml_dsa].concat();
        let key = Arc::new(Tls(tls, der.clone()));
        let mut padded = [0; NAME];
        padded
            .get_mut(..name.len())?
            .copy_from_slice(name.as_bytes());
        (ml_dsa.len() == RAW).then(|| Self {
            name: padded,
            id: id_of(ed25519, ml_dsa),
            ed25519: ed25519.try_into().unwrap_or_default(),
            sign,
            id_of,
            shown: Arc::new(CertifiedKey::new(vec![der.into()], key)),
            provider: Arc::new(provider),
        })
    }

    pub fn id(&self) -> Id {
        self.id
    }

    fn check(&self, expect: Option<Id>) -> Arc<Check> {
        Arc::new(Check {
            expect,
            provider: self.provider.clone(),
        })
    }

    async fn tls(
        &self,
        io: Box<dyn Stream>,
        opened: bool,
        expect: Option<Id>,
    ) -> Result<Line, End> {
        let no = |e: rustls::Error| End::Broke(e.to_string());
        let v13 = &[&rustls::version::TLS13];
        let io: TlsStream<_> = if opened {
            let mut c = rustls::ClientConfig::builder_with_provider(self.provider.clone())
                .with_protocol_versions(v13)
                .map_err(no)?
                .dangerous()
                .with_custom_certificate_verifier(self.check(expect))
                .with_client_cert_resolver(Arc::new(
                    rustls::client::AlwaysResolvesClientRawPublicKeys::new(self.shown.clone()),
                ));
            c.resumption = rustls::client::Resumption::disabled();
            c.enable_sni = false;
            c.alpn_protocols = vec![ALPN.to_vec()];
            let name = ServerName::try_from("partner").expect("a name");
            let tls = tokio_rustls::TlsConnector::from(Arc::new(c));
            tls.connect(name, io).await?.into()
        } else {
            let mut c = rustls::ServerConfig::builder_with_provider(self.provider.clone())
                .with_protocol_versions(v13)
                .map_err(no)?
                .with_client_cert_verifier(self.check(None))
                .with_cert_resolver(Arc::new(
                    rustls::server::AlwaysResolvesServerRawPublicKeys::new(self.shown.clone()),
                ));
            c.send_tls13_tickets = 0;
            c.alpn_protocols = vec![ALPN.to_vec()];
            let tls = tokio_rustls::TlsAcceptor::from(Arc::new(c));
            tls.accept(io).await?.into()
        };
        let (_, tls) = io.get_ref();
        let key = tls.peer_certificates().and_then(|c| c.first());
        let (Some(key), true) = (key, tls.alpn_protocol() == Some(ALPN)) else {
            return Err(End::Broke(
                "it is no Theseus of a kind this one knows".into(),
            ));
        };
        let raw = (key.len().checked_sub(RAW)).and_then(|n| key.get(n..));
        let raw = (raw.ok_or_else(|| End::Broke("its key does not read".into()))?).to_vec();
        let shared = [0; 32];
        let shared = match &io {
            TlsStream::Client(c) => {
                (c.get_ref().1).export_keying_material(shared, b"EXPORTER-theseus-link", None)
            }
            TlsStream::Server(s) => {
                (s.get_ref().1).export_keying_material(shared, b"EXPORTER-theseus-link", None)
            }
        };
        Ok(Line {
            io,
            opened,
            shared: shared.map_err(no)?,
            raw,
        })
    }

    /// Open a line to a server this one is paired with: `key` is its ML-DSA key's hash, as [`Peer::key`] had it, and no other is
    /// told anything.
    pub async fn open(&self, io: Box<dyn Stream>, id: Id, key: Id) -> Result<(Line, Peer), End> {
        tokio::time::timeout(PROMPT, async {
            let mut line = self.tls(io, true, Some(key)).await?;
            line.send(self, Kind::Known, [0; 32]).await?;
            line.said(Said::Yes).await?;
            let peer = line.peer(self).await?;
            match peer.id == id {
                true => Ok((line, peer)),
                false => Err(End::OtherKey),
            }
        })
        .await
        .map_err(late)?
    }

    /// Ask a server at the other end of `io` to pair, whoever it is: its owner is asked, and then this one's.
    pub async fn ask_to_pair(
        &self,
        io: Box<dyn Stream>,
        fits: impl FnOnce(&Peer) -> bool,
    ) -> Result<Pairing, End> {
        tokio::time::timeout(PROMPT, async {
            let mut line = self.tls(io, true, None).await?;
            line.send(self, Kind::Asks, [0; 32]).await?;
            line.said(Said::Asked).await?;
            let peer = line.peer(self).await?;
            if !fits(&peer) || peer.id == self.id {
                return Err(End::Refused(Said::Name));
            }
            // The other end is bound by its seal now, and sees the code first. Who stands in between learns what this owner sees only
            // here, from an owner who began by hand, and then has but the few tries that the server it goes on to gives in an hour.
            let mine: [u8; 32] = rand::random();
            line.io.write_all(&mine).await?;
            line.io.flush().await?;
            let mut theirs = [0; 32];
            line.io.read_exact(&mut theirs).await?;
            if seal(&theirs, &peer.id) != peer.word {
                return Err(End::Broke("its seal does not fit".into()));
            }
            let code = line.code([&mine, &theirs, &self.id, &peer.id]);
            Ok(Pairing { line, peer, code })
        })
        .await
        .map_err(late)?
    }

    /// Take a connection, as far as who is there: the caller then lets it in, asks its owner, or sends it away.
    pub async fn take(&self, io: Box<dyn Stream>) -> Result<(Line, Peer), End> {
        let mut line = self.tls(io, false, None).await?;
        let peer = line.peer(self).await?;
        Ok((line, peer))
    }

    /// Let a known server in.
    pub async fn let_in(&self, mut line: Line) -> Result<Line, End> {
        line.say(Said::Yes).await?;
        line.send(self, Kind::Known, [0; 32]).await?;
        Ok(line)
    }

    /// Go on with one that asks to pair, up to the code both owners see.
    pub async fn hear(&self, mut line: Line, peer: Peer) -> Result<Pairing, End> {
        let mine: [u8; 32] = rand::random();
        line.say(Said::Asked).await?;
        line.send(self, Kind::Asks, seal(&mine, &self.id)).await?;
        let mut theirs = [0; 32];
        line.io.read_exact(&mut theirs).await?;
        line.io.write_all(&mine).await?;
        line.io.flush().await?;
        let code = line.code([&theirs, &mine, &peer.id, &self.id]);
        Ok(Pairing { line, peer, code })
    }
}

fn hashed(parts: &[&[u8]]) -> Id {
    let mut h = Sha256::new();
    parts.iter().for_each(|p| h.update(p));
    h.finalize().into()
}

fn seal(number: &[u8; 32], whose: &Id) -> [u8; 32] {
    hashed(&[b"theseus-pair seal", number, whose])
}

/// What a frame is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// One that says it is paired.
    Known = 1,
    Asks = 2,
}

/// Who is at the other end: both its keys are proven.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    pub id: Id,
    /// Its ML-DSA key's hash: what a later connection to it is held against before anything is said.
    pub key: Id,
    /// What it calls itself: its own word, and not looked at yet.
    pub name: String,
    pub kind: Kind,
    word: [u8; 32],
}

/// A connection with TLS done, before it speaks MCP.
pub struct Line {
    io: TlsStream<Box<dyn Stream>>,
    /// This end opened it.
    opened: bool,
    shared: [u8; 32],
    /// The other end's raw ML-DSA key.
    raw: Vec<u8>,
}

impl Line {
    /// What one end signs: a word of its own, which end it is, what this connection alone has, its whole identity, and the frame.
    fn signed(&self, opener: bool, whose: &Id, frame: &[u8]) -> Vec<u8> {
        let end: &[u8] = if opener { b"opened" } else { b"taken " };
        [
            &b"theseus-link/1 frame "[..],
            end,
            &self.shared,
            whose,
            frame,
        ]
        .concat()
    }

    async fn send(&mut self, me: &Me, kind: Kind, word: [u8; 32]) -> Result<(), End> {
        let mut f = vec![kind as u8];
        f.extend(me.ed25519);
        f.extend(word);
        f.extend(me.name);
        let sign = (me.sign)(&self.signed(self.opened, &me.id, &f));
        f.extend(sign.ok_or_else(|| End::Broke("this server's key could not sign".into()))?);
        self.io.write_all(&f).await?;
        Ok(self.io.flush().await?)
    }

    async fn peer(&mut self, me: &Me) -> Result<Peer, End> {
        let mut f = [0; FRAME];
        self.io.read_exact(&mut f).await?;
        let (body, signature) = f.split_at(SIGNED);
        let (ed25519, rest) = body[1..].split_at(32);
        let (word, name) = rest.split_at(32);
        let id = (me.id_of)(ed25519, &self.raw);
        let proven = UnparsedPublicKey::new(&ED25519, ed25519)
            .verify(&self.signed(!self.opened, &id, body), signature)
            .is_ok();
        let kind = [Kind::Known, Kind::Asks]
            .into_iter()
            .find(|k| *k as u8 == body[0]);
        let end = name.iter().rposition(|b| *b != 0).map_or(0, |n| n + 1);
        let name = std::str::from_utf8(&name[..end]).ok();
        match (proven, kind, name) {
            (true, Some(kind), Some(name)) => Ok(Peer {
                id,
                key: hashed(&[&self.raw]),
                name: name.into(),
                kind,
                word: word.try_into().expect("32 bytes"),
            }),
            _ => Err(End::Broke("its second key was not proven".into())),
        }
    }

    /// Six digits out of both numbers, both identities and the connection.
    fn code(&self, of: [&[u8; 32]; 4]) -> String {
        let h = hashed(&[
            b"theseus-pair code",
            of[0],
            of[1],
            of[2],
            of[3],
            &self.shared,
        ]);
        let n = u64::from_be_bytes(h[..8].try_into().expect("8 bytes")) % 1_000_000;
        format!("{:03} {:03}", n / 1000, n % 1000)
    }

    async fn say(&mut self, s: Said) -> Result<(), End> {
        self.io.write_all(&[s as u8]).await?;
        Ok(self.io.flush().await?)
    }

    async fn said(&mut self, want: Said) -> Result<(), End> {
        match Said::read(self.io.read_u8().await?) {
            Some(s) if s == want => Ok(()),
            Some(Said::Yes | Said::Asked) | None => Err(End::Broke("it lost the thread".into())),
            Some(no) => Err(End::Refused(no)),
        }
    }

    /// Send the other away with one word.
    pub async fn refuse(mut self, why: Said) {
        let _ = tokio::time::timeout(PROMPT, async {
            let _ = self.say(why).await;
            let _ = self.io.shutdown().await;
        })
        .await;
    }
}

/// Two servers about to be paired, each at one end, with their owners still to ask: the one that took the connection first.
pub struct Pairing {
    line: Line,
    pub peer: Peer,
    /// What both owners see.
    pub code: String,
}

impl Pairing {
    /// At the end that asked: until the other owner has said yes.
    pub async fn their_yes(&mut self) -> Result<(), End> {
        self.line.said(Said::Yes).await
    }

    /// Until the other end is gone, or speaks out of turn: while an owner here thinks.
    pub async fn gone(&mut self) -> End {
        match self.line.io.read_u8().await {
            Ok(_) => End::Broke("it lost the thread".into()),
            Err(e) => e.into(),
        }
    }

    /// At the end that asked: this owner's yes, the last. What is kept of it is kept once this returns.
    pub async fn last_yes(mut self) -> Result<Line, End> {
        tokio::time::timeout(PROMPT, async {
            self.line.say(Said::Yes).await?;
            self.line.said(Said::Yes).await
        })
        .await
        .map_err(late)??;
        Ok(self.line)
    }

    /// At the end that was asked: this owner's yes, and then until the other's. Nothing is kept yet: the other end's first question
    /// shows that it has kept its part.
    pub async fn first_yes(mut self) -> Result<Line, End> {
        self.line.say(Said::Yes).await?;
        self.line.said(Said::Yes).await?;
        self.line.say(Said::Yes).await?;
        Ok(self.line)
    }

    pub async fn no(self) {
        self.line.refuse(Said::No).await;
    }
}

/// The ML-DSA half as TLS signs with it. What it signs begins with TLS's own words.
struct Tls(Sign, Vec<u8>);

impl std::fmt::Debug for Tls {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Tls")
    }
}

impl SigningKey for Tls {
    fn choose_scheme(&self, offered: &[SignatureScheme]) -> Option<Box<dyn Signer>> {
        let mine = offered.contains(&ONLY[0]);
        mine.then(|| Box::new(Self(self.0.clone(), vec![])) as Box<dyn Signer>)
    }
    fn public_key(&self) -> Option<SubjectPublicKeyInfoDer<'_>> {
        Some(self.1.as_slice().into())
    }
    fn algorithm(&self) -> rustls::SignatureAlgorithm {
        // TLS 1.2 had a number for each kind of key, and none for this one.
        rustls::SignatureAlgorithm::Unknown(0)
    }
}

impl Signer for Tls {
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, rustls::Error> {
        (self.0)(message).ok_or_else(|| rustls::Error::General("the key could not sign".into()))
    }
    fn scheme(&self) -> SignatureScheme {
        ONLY[0]
    }
}

/// How a key is looked at while TLS begins: it is one of the kind this server has, it signed, and it is the one expected, if one is.
#[derive(Debug)]
struct Check {
    expect: Option<Id>,
    provider: Arc<CryptoProvider>,
}

impl Check {
    fn key(&self, key: &CertificateDer<'_>) -> Result<(), rustls::Error> {
        let raw = key.strip_prefix(&HEAD[..]).filter(|k| k.len() == RAW);
        let fits = raw.is_some_and(|k| self.expect.is_none_or(|e| e == hashed(&[k])));
        fits.then_some(()).ok_or(rustls::Error::InvalidCertificate(
            CertificateError::ApplicationVerificationFailure,
        ))
    }
}

const ONLY: [SignatureScheme; 1] = [SignatureScheme::ML_DSA_87];

/// What rustls asks of a check at either end, the same way.
macro_rules! both_ends {
    () => {
        fn verify_tls12_signature(
            &self,
            _: &[u8],
            _: &CertificateDer<'_>,
            _: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            Err(rustls::Error::General(
                "TLS 1.3 alone is spoken here".into(),
            ))
        }
        fn verify_tls13_signature(
            &self,
            message: &[u8],
            key: &CertificateDer<'_>,
            signed: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            let key = SubjectPublicKeyInfoDer::from(key.as_ref());
            let known = &self.provider.signature_verification_algorithms;
            rustls::crypto::verify_tls13_signature_with_raw_key(message, &key, signed, known)
        }
        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            ONLY.to_vec()
        }
        fn requires_raw_public_keys(&self) -> bool {
            true
        }
    };
}

impl ServerCertVerifier for Check {
    fn verify_server_cert(
        &self,
        key: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        self.key(key).map(|()| ServerCertVerified::assertion())
    }
    both_ends!();
}

impl ClientCertVerifier for Check {
    fn root_hint_subjects(&self) -> &[rustls::DistinguishedName] {
        &[]
    }
    fn verify_client_cert(
        &self,
        key: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        self.key(key).map(|()| ClientCertVerified::assertion())
    }
    both_ends!();
}

/// What answers the other end's messages: a request's headers and message in, a status and a body out.
pub type Serve = Arc<dyn Fn(HeaderMap, Value) -> BoxFuture<'static, (u16, Value)> + Send + Sync>;

type Ask = SendRequest<Full<Bytes>>;

/// A standing line: both ends ask on it, whoever opened it. Dropped, it goes on until it is closed.
pub struct Link {
    ask: Ask,
    stop: CancellationToken,
    /// What runs on it, in both directions.
    runs: TaskTracker,
    pub opened: bool,
}

impl Link {
    /// Speak HTTP/2 on a proven line, and have `serve` answer the other end.
    pub async fn begin(line: Line, serve: Serve) -> Result<Self, End> {
        let (stop, runs) = (CancellationToken::new(), TaskTracker::new());
        let opened = line.opened;
        let (io, begun) = (TokioIo::new(line.io), stop.clone().drop_guard());
        let ask = tokio::time::timeout(PROMPT, async {
            let here = Here {
                serve,
                runs: runs.clone(),
                stop: stop.clone(),
            };
            if !opened {
                return here.taken(io).await;
            }
            let mut ask = asks(io, &stop).await?;
            let back = Request::connect("back:1")
                .body(Full::default())
                .map_err(broke)?;
            let back = ask.send_request(back).await.map_err(broke)?;
            let back = hyper::upgrade::on(back).await.map_err(broke)?;
            let served = http2().serve_connection(back, here.service(None));
            until(&stop, served);
            Ok(ask)
        })
        .await
        .map_err(late)??;
        begun.disarm();
        Ok(Self {
            ask,
            stop,
            runs,
            opened,
        })
    }

    /// Ask the other end: its result.
    pub async fn ask(&self, method: &str, params: &Value) -> Result<Value, End> {
        let _held = self.runs.token();
        let params = stateless::with_meta(params, &this());
        let mut r = Request::post("https://partner/mcp").header("content-type", "application/json");
        for (k, v) in stateless::headers(method, &params, &[]) {
            r = r.header(k, v);
        }
        let body = jsonrpc::request(1, method, params).to_string();
        let r = r.body(Full::from(body)).map_err(broke)?;
        let answer = self.ask.clone().send_request(r).await.map_err(broke)?;
        let body = Limited::new(answer.into_body(), ANSWER_MAX + (4 << 10));
        let body = body.collect().await.map_err(broke)?.to_bytes();
        let mut v: Value = serde_json::from_slice(&body)
            .map_err(|_| End::Broke("its answer does not read".into()))?;
        match v["error"]["message"].as_str() {
            Some(why) => Err(End::Answered(clip(why, 500))),
            // Never by `v["result"]`: to write by a name into what is no object ends the program.
            None => (v.get_mut("result").map(Value::take))
                .ok_or_else(|| End::Broke("its answer does not read".into())),
        }
    }

    /// Until it has ended, whoever ended it.
    pub async fn ended(&self) {
        self.stop.cancelled().await;
    }

    pub fn is_up(&self) -> bool {
        !self.stop.is_cancelled()
    }

    /// How much runs on it now.
    pub fn busy(&self) -> usize {
        self.runs.len()
    }

    pub fn close(&self) {
        self.stop.cancel();
    }

    /// Close it once nothing runs on it, or after a while all the same. Who calls this asks nothing more on it.
    pub fn retire(&self) {
        let (runs, stop) = (self.runs.clone(), self.stop.clone());
        tokio::spawn(async move {
            runs.close();
            let _ = tokio::time::timeout(DRAIN, runs.wait()).await;
            // The last answer is made, and still on its way out.
            tokio::time::sleep(Duration::from_secs(1)).await;
            stop.cancel();
        });
    }
}

fn this() -> Implementation {
    Implementation::new("theseus", env!("CARGO_PKG_VERSION"))
}

fn broke(e: impl std::fmt::Display) -> End {
    End::Broke(format!(
        "the connection ended ({})",
        clip(&e.to_string(), 200)
    ))
}

/// Run a connection until it ends or `stop` is called; its end is the line's.
fn until<T, E>(
    stop: &CancellationToken,
    c: impl std::future::Future<Output = Result<T, E>> + Send + 'static,
) {
    let stop = stop.clone();
    tokio::spawn(async move {
        tokio::select! {
            _ = c => {}
            () = stop.cancelled() => {}
        }
        stop.cancel();
    });
}

fn http2() -> hyper::server::conn::http2::Builder<TokioExecutor> {
    let mut b = hyper::server::conn::http2::Builder::new(TokioExecutor::new());
    b.timer(TokioTimer::new())
        .max_concurrent_streams(16)
        .max_header_list_size(8 << 10)
        .keep_alive_interval(Duration::from_secs(60))
        .keep_alive_timeout(Duration::from_secs(20));
    b
}

/// The asking side of HTTP/2 on `io`. A sign of life once a minute keeps a quiet line, and finds a dead one.
async fn asks<I>(io: I, stop: &CancellationToken) -> Result<Ask, End>
where
    I: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
{
    let (ask, c) = hyper::client::conn::http2::Builder::new(TokioExecutor::new())
        .timer(TokioTimer::new())
        .keep_alive_interval(Duration::from_secs(60))
        .keep_alive_timeout(Duration::from_secs(20))
        .keep_alive_while_idle(true)
        .handshake(io)
        .await
        .map_err(broke)?;
    until(stop, c);
    Ok(ask)
}

/// This end, as it answers.
#[derive(Clone)]
struct Here {
    serve: Serve,
    runs: TaskTracker,
    stop: CancellationToken,
}

/// Where the asking side goes that the other end's lasting stream gives; taken once.
type Back = Arc<Mutex<Option<tokio::sync::oneshot::Sender<Ask>>>>;

impl Here {
    /// The end that took the connection: it answers on it, and asks on the stream the other end opens for that.
    async fn taken(self, io: TokioIo<TlsStream<Box<dyn Stream>>>) -> Result<Ask, End> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let stop = self.stop.clone();
        let back: Back = Arc::new(Mutex::new(Some(tx)));
        until(
            &stop,
            http2().serve_connection(io, self.service(Some(back))),
        );
        rx.await.map_err(|_| broke("it opened no way back"))
    }

    fn service(
        self,
        back: Option<Back>,
    ) -> impl hyper::service::HttpService<
        Incoming,
        ResBody = Full<Bytes>,
        Error = std::convert::Infallible,
        Future: Send,
    > {
        hyper::service::service_fn(move |mut r: Request<Incoming>| {
            let (here, back) = (self.clone(), back.clone());
            async move {
                let tx = back
                    .filter(|_| r.method() == Method::CONNECT)
                    .and_then(|b| b.lock().unwrap_or_else(PoisonError::into_inner).take());
                let Some(tx) = tx else {
                    return Ok(here.answer(r).await);
                };
                let up = hyper::upgrade::on(&mut r);
                tokio::spawn(async move {
                    if let Ok(up) = up.await {
                        if let Ok(ask) = asks(up, &here.stop).await {
                            let _ = tx.send(ask);
                        }
                    }
                });
                Ok(Response::new(Full::default()))
            }
        })
    }

    async fn answer(&self, r: Request<Incoming>) -> Response<Full<Bytes>> {
        let _held = self.runs.token();
        let plain = |status: u16| {
            let r = Response::builder().status(status).body(Full::default());
            r.unwrap_or_default()
        };
        if r.method() != Method::POST || r.uri().path() != "/mcp" {
            return plain(404);
        }
        let (head, body) = r.into_parts();
        // The envelope has a little room of its own.
        let body = Limited::new(body, ASK_MAX + (4 << 10)).collect();
        let Ok(Ok(body)) = tokio::time::timeout(PROMPT, body).await else {
            return plain(413);
        };
        let Ok(message) = serde_json::from_slice(&body.to_bytes()) else {
            return plain(400);
        };
        let (status, body) = (self.serve)(head.headers, message).await;
        Response::builder()
            .status(status)
            .header("content-type", "application/json")
            .body(Full::from(body.to_string()))
            .unwrap_or_default()
    }
}

/// Every other TLS connection of the program is `ring`'s, as it always was: said once at the start, since with both in the program
/// rustls chooses neither by itself.
pub fn others_stay_with_ring() {
    #[expect(
        deprecated,
        reason = "ring has no post-quantum algorithms; these connections need none of their own"
    )]
    let _ = rustls::crypto::ring::default_provider().install_default();
}

#[cfg(test)]
mod tests;
