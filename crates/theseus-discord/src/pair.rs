//! `theseus init`'s pairing (issue 121): the owner is whoever sends the bot, in a direct message, the one-time code the
//! setup shows in its own terminal. The setup then knows their Discord id and their DM with the bot without anyone
//! copying an id with developer mode on.
//!
//! - **One connection, one wait.** The gateway is connected with the bot's token (or a local stand-in's, for tests)
//!   for direct messages only: no privileged intent, so a new bot pairs before its settings are touched. When it is
//!   ready, [`Pairing::ready`] is told who the bot is, and the setup prints the code.
//! - **Only the code binds.** A direct message whose text is the code (spaces, dashes and case aside) from a person,
//!   never a bot, pairs that person. A message in a server channel is never read as one. A direct message with other
//!   text is answered once that it is not the code; after [`TRIES`] such messages the pairing stops, so the code
//!   cannot be guessed at.
//! - **Nothing kept.** The token is used for this connection and dropped; the code lives in memory alone.

use std::time::Duration;

use anyhow::{bail, Context as _, Result};
use twilight_gateway::{Event, EventTypeFlags, Intents, Shard, ShardId, StreamExt as _};
use twilight_http::Client as Http;
use twilight_model::channel::message::AllowedMentions;
use twilight_model::id::marker::ChannelMarker;
use twilight_model::id::Id;

/// Direct messages that are not the code, at most, before the pairing stops.
pub const TRIES: u32 = 5;

/// The code's characters: no 0/O or 1/I/L, so it reads aloud and types without doubt.
const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

/// A one-time code, `XXXX-XXXX`, from the system's random source.
pub fn new_code() -> Result<String> {
    let mut bytes = [0u8; 8];
    {
        use std::io::Read as _;
        std::fs::File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(&mut bytes))
            .context("reading /dev/urandom for the pairing code")?;
    }
    let chars: String = bytes
        .iter()
        .map(|b| ALPHABET[usize::from(*b) % ALPHABET.len()] as char)
        .collect();
    Ok(format!("{}-{}", &chars[..4], &chars[4..]))
}

/// A message's text as a code is compared: upper case, with spaces and dashes taken out.
fn folded(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .flat_map(char::to_uppercase)
        .collect()
}

/// The bot the token is, as the gateway's ready said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bot {
    pub id: u64,
    pub name: String,
    /// The application's id: the invite link names it.
    pub application: u64,
}

impl Bot {
    /// The link that invites the bot to a server of the person's, so they share one and can DM it: the
    /// permissions the binding uses in a channel (view, send, read history, threads, reactions, embeds and files).
    pub fn invite_url(&self) -> String {
        format!(
            "https://discord.com/oauth2/authorize?client_id={}&scope=bot+applications.commands&permissions=397821737024",
            self.application
        )
    }
}

/// Who paired.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paired {
    pub user: u64,
    /// Their Discord user name, as the message carried it.
    pub name: String,
    /// The DM channel between them and the bot.
    pub channel: u64,
    pub bot: Bot,
}

/// What a pairing needs.
pub struct Pairing<'a> {
    pub token: &'a str,
    pub code: &'a str,
    /// How long to wait for the code, from the bot's ready.
    pub wait: Duration,
    /// A local stand-in for the gateway (`ws://…`) and for REST (`127.0.0.1:port`): tests only.
    pub gateway_proxy: Option<&'a str>,
    pub rest_proxy: Option<&'a str>,
    /// Told who the bot is once it is connected, so the code is shown only when it can be answered.
    pub ready: &'a mut (dyn FnMut(&Bot) + Send),
}

/// Connect, wait for the code in a direct message, answer there, and say who sent it.
pub async fn pair(p: Pairing<'_>) -> Result<Paired> {
    #[expect(
        deprecated,
        reason = "ring has no post-quantum algorithms; these connections need none of their own"
    )]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut config =
        twilight_gateway::ConfigBuilder::new(p.token.to_string(), Intents::DIRECT_MESSAGES);
    if let Some(url) = p.gateway_proxy.filter(|u| !u.is_empty()) {
        config = config.proxy_url(url.to_string());
    }
    let mut shard = Shard::with_config(ShardId::ONE, config.build());
    let http = match p.rest_proxy.filter(|u| !u.is_empty()) {
        Some(proxy) => Http::builder()
            .token(p.token.to_string())
            .proxy(proxy.to_string(), true)
            .build(),
        None => Http::new(p.token.to_string()),
    };
    let want = folded(p.code);
    let mut bot: Option<Bot> = None;
    let mut wrong = 0u32;
    let mut deadline: Option<tokio::time::Instant> = None;
    let connect_by = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        let until = deadline.unwrap_or(connect_by);
        let item = match tokio::time::timeout_at(until, shard.next_event(EventTypeFlags::all())).await {
            Ok(Some(item)) => item,
            Ok(None) => bail!("the gateway closed the connection before the code came"),
            Err(_) if bot.is_none() => bail!(
                "the bot did not connect within a minute: check the token, and that this machine reaches Discord"
            ),
            Err(_) => bail!(
                "no direct message with the code came within {} minutes; run the setup again for a new code",
                p.wait.as_secs().div_ceil(60)
            ),
        };
        let event = match item {
            Ok(e) => e,
            Err(e) => {
                let words = e.to_string();
                if words.contains("4004") || words.to_lowercase().contains("authentication") {
                    bail!("Discord refused the token: check that it is the bot's token, from the Bot page");
                }
                tracing::debug!(error = %words, "pairing: a gateway message was not read");
                continue;
            }
        };
        match event {
            Event::Ready(r) => {
                let b = Bot {
                    id: r.user.id.get(),
                    name: r.user.name.clone(),
                    application: r.application.id.get(),
                };
                (p.ready)(&b);
                deadline = Some(tokio::time::Instant::now() + p.wait);
                bot = Some(b);
            }
            Event::MessageCreate(m) if m.guild_id.is_none() && !m.author.bot => {
                let Some(b) = bot.clone() else { continue };
                if folded(&m.content) == want {
                    say(&http, m.channel_id, &format!(
                        "Paired: you are {}'s owner. Finish the setup in the terminal that showed the code.",
                        b.name
                    ))
                    .await;
                    return Ok(Paired {
                        user: m.author.id.get(),
                        name: m.author.name.clone(),
                        channel: m.channel_id.get(),
                        bot: b,
                    });
                }
                wrong += 1;
                if wrong >= TRIES {
                    say(
                        &http,
                        m.channel_id,
                        "That is not the code. The setup has stopped; run it again for a new code.",
                    )
                    .await;
                    bail!("{TRIES} direct messages were not the code, so the pairing stopped; run the setup again for a new code");
                }
                say(&http, m.channel_id, "That is not the code the setup shows. Send the code exactly as the terminal shows it.").await;
            }
            _ => {}
        }
    }
}

/// One plain message, no mentions; a failure is logged, never fatal (the pairing stands on the gateway's message).
async fn say(http: &Http, channel: Id<ChannelMarker>, text: &str) {
    let none = AllowedMentions::default();
    if let Err(e) = http
        .create_message(channel)
        .content(text)
        .allowed_mentions(Some(&none))
        .await
    {
        tracing::warn!(error = %e, "pairing: the reply was not sent");
    }
}

#[cfg(test)]
#[path = "tests_pair.rs"]
mod tests;
