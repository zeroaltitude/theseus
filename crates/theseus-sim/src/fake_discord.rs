//! A stand-in for Discord's REST API on 127.0.0.1 (theseus-q4v), for tests
//! and scratch daemons. The binding's `[discord] rest_proxy` sends every
//! request here over plain http (twilight's proxy mode), so no request and no
//! token leaves the machine.
//!
//! It keeps each channel's messages, and a create's nonce is honored as
//! Discord honors it under `enforce_nonce`: a second create with the same
//! nonce in the same channel returns the first message and posts nothing.
//! Unlike Discord's, its nonce window never closes, unless `nonce_window_ms`
//! is set.
//!
//! It can be told to be away:
//! - `down`: every connection is dropped unanswered;
//! - `hang-creates`: a create is posted, then left unanswered (the send landed
//!   and its answer was lost);
//! - `fail`: every request gets a 503.
//!
//! And a test can hold one write in flight (`hold_writes_containing`): a
//! create or edit whose content holds a text is applied, and its answer waits
//! until the hold is lifted (a post in flight while the daemon stops,
//! theseus-pfv).
//!
//! It records each request's method, path, and body, and never a header, so
//! an `Authorization` header is never kept or logged.
//!
//! With a gateway (`serve_gateway`, theseus-6g62) it stands in for all of
//! Discord that the binding talks to, so a check can do what only a person
//! can on Discord: type a message (`say`) and press a card's button
//! (`press`), each sent through the gateway as Discord sends it. It answers
//! an interaction's callback, its original response's edit, and its
//! follow-ups, and keeps each answer (`replies`), with the interaction's
//! token out of its log.
//!
//! What the binding posted can be read back (theseus-qifw): each message
//! keeps every content it had (`versions`, the create's and each edit's) and
//! its buttons. A message a user typed is kept too, with its author.
//!
//! A guild (`set_guild`, theseus-ck0k) answers the reads of the binding's
//! viewer check: the application's flags (with the Server Members intent),
//! the channel with its overwrites, the guild with its owner and roles, and
//! its members. Without one, the application has no such intent, as before.
//!
//! A check in another process drives it over its own port, under `/_fake/`,
//! a path Discord's API never uses: `say`, `press`, `guild`, and the reads
//! `messages`, `replies`, and `gateway`.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

mod channels;
pub mod commands;
mod emojis;
mod events;
mod forge;
mod forums;
mod listing;
mod overwrites;
mod reactions;
mod threads;

pub use channels::FakeChannel;
pub use emojis::FakeEmoji;
pub use events::{FakeEvent, GUILD_EVENT_LIMIT};
pub use forge::Forged;
pub use threads::{FakeHook, FakeTag, FakeThread, HoldAt};

use crate::fake_gateway::{self, FakeGateway, GatewayState, Where};

/// The fake bot's user id, and its application's.
pub const BOT_ID: u64 = 1_553_557_000_000_000_001;
pub const APP_ID: u64 = 1_553_557_000_000_000_002;

/// The guild a typed message names when no guild is set.
pub const DEFAULT_GUILD: u64 = 900_000_000_000_000_001;

/// Discord's View Channel permission bit.
pub const VIEW_CHANNEL: u64 = 1 << 10;

/// The application flag for the Server Members intent of a bot in fewer than
/// a hundred servers.
const GATEWAY_GUILD_MEMBERS_LIMITED: u64 = 1 << 15;

/// An interaction's token, as the fake mints it: its id follows.
const TOKEN_PREFIX: &str = "fake-interaction-token-";
/// What an interaction's first response is allowed to wait: Discord's three seconds.
const FIRST_RESPONSE: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    Up,
    Down,
    HangCreates,
    Fail,
}

impl Mode {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "up" => Some(Mode::Up),
            "down" => Some(Mode::Down),
            "hang-creates" => Some(Mode::HangCreates),
            "fail" => Some(Mode::Fail),
            _ => None,
        }
    }
}

/// A message as the fake keeps it.
#[derive(Debug, Default, Clone, Serialize)]
pub struct Msg {
    pub id: String,
    pub channel: String,
    pub content: String,
    pub nonce: Option<String>,
    pub components: usize,
    pub reply_to: Option<String>,
    pub edits: u32,
    pub created_ms: u64,
    /// The create's `allowed_mentions`, as sent (theseus-9j9); null when it
    /// sent none, which Discord reads as "parse everything".
    pub allowed_mentions: Value,
    /// The users the create notified, as Discord's `mentions` answers: each
    /// one whose `<@id>` the content carries and `allowed_mentions` allows.
    /// An edit notifies nobody, and the fake leaves this as the create set it.
    pub mentions: Vec<String>,
    /// Who wrote it: the bot, or the user who typed it (`say`), or the webhook
    /// (its id) that sent it.
    pub author: String,
    /// The name of the user who typed it (`say`); empty for every other message.
    #[serde(default)]
    pub name: String,
    /// It was typed by another bot (`say_bot`).
    #[serde(default)]
    pub by_bot: bool,
    /// The files a user sent with it, as the gateway's payload names them.
    #[serde(skip)]
    pub attachments: Value,
    /// The name a webhook's message was sent under (theseus-sjzm); none for
    /// every other message.
    #[serde(default)]
    pub hook: Option<String>,
    /// Every content it has had, in order: the create's, then each edit's
    /// that changed it (theseus-qifw).
    pub versions: Vec<String>,
    /// Its buttons now, as a person sees them.
    pub buttons: Vec<Button>,
    /// Its components as the binding sent them, for a press's payload.
    #[serde(skip)]
    pub components_json: Value,
    /// Pinned in its channel (39b's board).
    #[serde(default)]
    pub pinned: bool,
    /// The create's `flags`, as sent (theseus-l1y1): `SUPPRESS_NOTIFICATIONS`
    /// (4096) makes it a silent message, which no device notifies. An edit
    /// leaves it as the create set it.
    #[serde(default)]
    pub flags: u64,
}

/// Discord's `SUPPRESS_NOTIFICATIONS` message flag (1 << 12).
pub const SUPPRESS_NOTIFICATIONS: u64 = 1 << 12;

impl Msg {
    /// Its create was silent: it posted, and no device notified.
    pub fn silent(&self) -> bool {
        self.flags & SUPPRESS_NOTIFICATIONS != 0
    }
}

impl State {
    /// An update in a press's answer is an edit of the pressed message, where a test asked for that.
    fn updated(&mut self, interaction: Option<&str>, data: &Value) {
        let on = interaction.and_then(|i| self.pressed_on.get(i));
        let Some(on) = on.filter(|_| self.applies_updates) else {
            return;
        };
        if let Some(m) = self.messages.iter_mut().find(|m| m.id == *on) {
            if v2_refusal(m.flags, &data["content"], &data["components"]).is_none() {
                m.takes(data);
            }
        }
    }
}

impl Msg {
    /// An edit's words and components, as Discord takes them: what it leaves out stays.
    fn takes(&mut self, body: &Value) {
        if self.flags & IS_COMPONENTS_V2 != 0 {
            if body["components"].is_array() {
                let c = v2_text(&body["components"]);
                if c != self.content {
                    self.versions.push(c.clone());
                }
                self.content = c;
            }
        } else if let Some(c) = body["content"].as_str() {
            if c != self.content {
                self.versions.push(c.to_string());
            }
            self.content = c.to_string();
        }
        if body["components"].is_array() {
            self.components = rows(&body["components"]);
            self.buttons = buttons(&body["components"]);
            self.components_json = body["components"].clone();
        }
        self.edits += 1;
    }
}

/// A button on a message.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Button {
    pub label: String,
    pub custom_id: String,
    pub disabled: bool,
}

/// Every button in `components`: action rows' buttons and, in a Components
/// V2 message, those inside containers and sections too. A select menu is
/// listed as a button whose label is its placeholder, so a test finds it by
/// its custom id.
fn buttons(components: &Value) -> Vec<Button> {
    let mut out = Vec::new();
    walk(components, &mut |c| match c["type"].as_u64() {
        Some(2) => out.push(Button {
            label: c["label"].as_str().unwrap_or("").to_string(),
            custom_id: c["custom_id"].as_str().unwrap_or("").to_string(),
            disabled: c["disabled"].as_bool().unwrap_or(false),
        }),
        Some(3) => out.push(Button {
            label: c["placeholder"].as_str().unwrap_or("").to_string(),
            custom_id: c["custom_id"].as_str().unwrap_or("").to_string(),
            disabled: c["disabled"].as_bool().unwrap_or(false),
        }),
        _ => {}
    });
    out
}

/// Depth first through `components`, each component's children and a
/// section's accessory.
fn walk(components: &Value, f: &mut dyn FnMut(&Value)) {
    for c in components.as_array().into_iter().flatten() {
        f(c);
        walk(&c["components"], f);
        if c["accessory"].is_object() {
            walk(&json!([c["accessory"].clone()]), f);
        }
    }
}

/// How many rows of components a message shows: its top-level components,
/// and in a Components V2 message the action rows inside its boxes, so a card
/// whose buttons are gone reads as none either way.
fn rows(components: &Value) -> usize {
    let v2 = components
        .as_array()
        .into_iter()
        .flatten()
        .any(|c| matches!(c["type"].as_u64(), Some(9 | 10 | 14 | 17)));
    if !v2 {
        return components.as_array().map_or(0, Vec::len);
    }
    let mut n = 0;
    walk(components, &mut |c| n += usize::from(c["type"] == 1));
    n
}

/// Discord's `IS_COMPONENTS_V2` message flag (1 << 15).
pub const IS_COMPONENTS_V2: u64 = 1 << 15;

/// The text a Components V2 message shows: its text displays, in order,
/// joined by newlines, so a test reads it as it reads a classic message's
/// content.
fn v2_text(components: &Value) -> String {
    let mut parts = Vec::new();
    walk(components, &mut |c| {
        if c["type"] == 10 {
            parts.push(c["content"].as_str().unwrap_or("").to_string());
        }
    });
    parts.join("\n")
}

/// The reason an edit `data` does not fit its message, given the message's `flags` and whether it
/// has text.
fn update_refusal((flags, content): (u64, bool), data: &Value) -> Option<&'static str> {
    let was_v2 = flags & IS_COMPONENTS_V2 != 0;
    let to_v2 = data["flags"].as_u64().unwrap_or(0) & IS_COMPONENTS_V2 != 0;
    // Text the edit does not name is kept.
    if to_v2 && content && data.get("content").is_none() {
        return Some("text and Components V2 do not mix");
    }
    let says = data["content"].as_str().is_some_and(|c| !c.is_empty());
    (was_v2 && says).then_some("text and Components V2 do not mix")
}

/// Why Discord would refuse these components with the V2 flag set (or without
/// it, when they hold V2 types): the first reason, in words. Written apart
/// from the binding's own validator, so one cannot hide the other's mistake.
fn v2_refusal(flags: u64, content: &Value, components: &Value) -> Option<String> {
    let v2 = flags & IS_COMPONENTS_V2 != 0;
    let mut kinds = Vec::new();
    walk(components, &mut |c| {
        kinds.push(c["type"].as_u64().unwrap_or(0))
    });
    let uses_v2 = kinds.iter().any(|k| matches!(k, 9 | 10 | 14 | 17));
    if uses_v2 && !v2 {
        return Some("components of type 9, 10, 14 or 17 need the IS_COMPONENTS_V2 flag".into());
    }
    if !v2 {
        return None;
    }
    if content.as_str().is_some_and(|c| !c.is_empty()) {
        return Some("content cannot be set with IS_COMPONENTS_V2".into());
    }
    if kinds.len() > 40 {
        return Some(format!("{} components; at most 40", kinds.len()));
    }
    let text: usize = {
        let mut n = 0;
        walk(components, &mut |c| {
            if c["type"] == 10 {
                n += c["content"].as_str().map_or(0, |t| t.chars().count());
            }
        });
        n
    };
    if text > 4000 {
        return Some(format!("{text} characters of text; at most 4000"));
    }
    let mut ids = std::collections::HashSet::new();
    let mut dup = None;
    walk(components, &mut |c| {
        if let Some(id) = c["custom_id"].as_str() {
            if id.chars().count() > 100 || !ids.insert(id.to_string()) {
                dup = Some(format!("custom_id {id:?} is repeated or too long"));
            }
        }
    });
    dup
}

/// What the binding answered an interaction (theseus-6g62).
#[derive(Debug, Clone, Serialize)]
pub struct Reply {
    pub at_ms: u64,
    /// The interaction's id, from the path or the token the fake minted.
    pub interaction: Option<String>,
    /// `callback` (the first answer), `original` (an edit of the first
    /// answer), or `followup`.
    pub kind: String,
    /// A callback's type: 4 a message, 5 a deferred message, 6 a deferred
    /// update of the pressed message, 7 an update of it.
    pub response_type: Option<u64>,
    pub content: Option<String>,
    pub ephemeral: bool,
    /// The answer's `allowed_mentions`, as sent; null when it carried none
    /// (Discord then pings whatever the text names).
    #[serde(default)]
    pub allowed_mentions: Value,
    /// An autocomplete's answer (type 8): each choice's name and value.
    #[serde(default)]
    pub choices: Vec<(String, String)>,
    /// A modal the binding answered with (type 9): its `data`.
    #[serde(default)]
    pub modal: Option<Value>,
    /// The answer's components, as sent (an edit's too).
    #[serde(default)]
    pub components: Value,
}

impl State {
    /// Whether a first response (`callback`) to interaction `id` comes after Discord's three seconds.
    fn late(&self, kind: &str, id: &str) -> bool {
        let waited = self.arrived.get(id).map(|t| t.elapsed());
        kind == "callback" && waited.is_some_and(|w| w > FIRST_RESPONSE)
    }

    /// Whether interaction `id` was answered with a private message: what completes it is private too.
    fn deferred_private(&self, id: &str) -> bool {
        let first = |p: &&Reply| p.kind == "callback" && p.interaction.as_deref() == Some(id);
        self.replies.iter().find(first).is_some_and(|p| p.ephemeral)
    }
}

/// A guild, as the binding's viewer check reads it (theseus-ck0k): its
/// owner, its roles (`@everyone`'s id is the guild's), its members, and its
/// channels with their overwrites. Ids are numbers; permissions are bits.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Guild {
    pub id: u64,
    pub name: String,
    pub owner: u64,
    /// `@everyone`'s permissions in the guild.
    pub everyone: u64,
    #[serde(default)]
    pub roles: Vec<Role>,
    #[serde(default)]
    pub members: Vec<Member>,
    #[serde(default)]
    pub channels: Vec<Channel>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Role {
    pub id: u64,
    pub name: String,
    pub permissions: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Member {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub roles: Vec<u64>,
    #[serde(default)]
    pub bot: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Channel {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub overwrites: Vec<Overwrite>,
}

/// A channel's permission overwrite for a role (`kind` 0) or a member (1).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Overwrite {
    pub id: u64,
    pub kind: u8,
    #[serde(default)]
    pub allow: u64,
    #[serde(default)]
    pub deny: u64,
}

impl Guild {
    /// A guild whose `@everyone` can view its channels, as a new guild's
    /// can, with `owner` and the fake bot as members.
    pub fn new(id: u64, owner: (u64, &str)) -> Self {
        Self {
            id,
            name: "lighthouse-test".into(),
            owner: owner.0,
            everyone: VIEW_CHANNEL | (1 << 11) | (1 << 16),
            roles: vec![],
            members: vec![],
            channels: vec![],
        }
        .member(owner.0, owner.1)
        .member_bot()
    }

    pub fn member(mut self, id: u64, name: &str) -> Self {
        self.members.push(Member {
            id,
            name: name.into(),
            roles: vec![],
            bot: false,
        });
        self
    }

    fn member_bot(mut self) -> Self {
        self.members.push(Member {
            id: BOT_ID,
            name: "Theseus (fake)".into(),
            roles: vec![],
            bot: true,
        });
        self
    }

    /// A channel every member can view.
    pub fn channel(mut self, id: u64, name: &str) -> Self {
        self.channels.push(Channel {
            id,
            name: name.into(),
            overwrites: vec![],
        });
        self
    }

    /// A channel only `viewers` (and the bot) can view: `@everyone` is denied
    /// View Channel there, and each viewer allowed it.
    pub fn private_channel(mut self, id: u64, name: &str, viewers: &[u64]) -> Self {
        let mut overwrites = vec![Overwrite {
            id: self.id,
            kind: 0,
            allow: 0,
            deny: VIEW_CHANNEL,
        }];
        for &v in viewers.iter().chain([&BOT_ID]) {
            overwrites.push(Overwrite {
                id: v,
                kind: 1,
                allow: VIEW_CHANNEL,
                deny: 0,
            });
        }
        self.channels.push(Channel {
            id,
            name: name.into(),
            overwrites,
        });
        self
    }
}

/// A message a user types (`say`): in a guild channel, or with `channel`
/// None, in their DM with the bot.
pub struct Typed<'a> {
    pub user: u64,
    pub name: &'a str,
    pub channel: Option<u64>,
    pub content: &'a str,
    /// A file attached to it (theseus-c9l6): the fake reads it and serves
    /// its bytes at the attachment's URL, as Discord's CDN does.
    pub file: Option<&'a std::path::Path>,
}

/// A slash command a user types (`command`): `/command sub key:value…`.
pub struct Command<'a> {
    pub user: u64,
    pub name: &'a str,
    pub channel: u64,
    /// The channel a Discord thread is under, when `channel` is a thread.
    pub parent: Option<u64>,
    pub command: &'a str,
    pub sub: &'a str,
    pub options: &'a [(&'a str, &'a str)],
}

/// A modal a user submits (`modal`): its `custom_id` and the text of each input.
pub struct Modal<'a> {
    pub user: u64,
    pub name: &'a str,
    pub channel: u64,
    pub custom_id: &'a str,
    pub fields: &'a [(&'a str, &'a str)],
}

/// A press of a button on a posted message, found by its label or its
/// custom id, by `user`.
pub struct Pressed<'a> {
    pub message: &'a str,
    pub button: &'a str,
    pub user: u64,
    pub name: &'a str,
}

/// Whom a create notifies, as Discord decides it: the users the content
/// mentions (`<@id>` or `<@!id>`) that `allowed` allows, by `users`, or by
/// `parse` naming "users"; with no `allowed_mentions`, all of them.
pub fn notified(content: &str, allowed: &Value) -> Vec<String> {
    let mut named = Vec::new();
    let mut rest = content;
    while let Some(at) = rest.find("<@") {
        rest = &rest[at + 2..];
        let id: String = rest
            .trim_start_matches('!')
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        let close = rest.trim_start_matches('!').get(id.len()..id.len() + 1) == Some(">");
        if !id.is_empty() && close && !named.contains(&id) {
            named.push(id);
        }
    }
    if allowed.is_null() {
        return named;
    }
    let parse_users = allowed["parse"]
        .as_array()
        .is_some_and(|p| p.iter().any(|v| v == "users"));
    let users: Vec<&str> = allowed["users"]
        .as_array()
        .map(|u| u.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    named
        .into_iter()
        .filter(|id| parse_users || users.contains(&id.as_str()))
        .collect()
}

/// One request, as recorded: never its headers.
#[derive(Debug, Clone, Serialize)]
pub struct Seen {
    pub at_ms: u64,
    pub method: String,
    pub path: String,
    /// `created`, `deduped` (a nonce seen before), `edited`, `typing`,
    /// `dropped` (down), `hung`, `held` (a write whose answer waits for its
    /// hold), `failed`, `other`, or `unknown`.
    pub outcome: String,
    pub message_id: Option<String>,
    pub nonce: Option<String>,
    pub chars: Option<usize>,
}

#[derive(Default)]
struct State {
    /// By interaction, the message its form belongs to: the flags, and whether there is text.
    cards: std::collections::HashMap<String, (u64, bool)>,
    /// The bot's reactions, by message, in the order added (`reactions`).
    reactions: BTreeMap<String, Vec<String>>,
    mode: Option<Mode>,
    messages: Vec<Msg>,
    seen: Vec<Seen>,
    next_id: u64,
    nonce_window_ms: Option<u64>,
    /// Every answer waits this long: a slow Discord.
    delay_ms: u64,
    /// A write whose content holds this text waits for its answer until the
    /// hold is lifted.
    hold: Option<String>,
    /// A message create whose content holds this text waits and, released, is
    /// dropped unapplied and unanswered (`drop_message_creates_containing`), and
    /// how many wait now.
    drop_creates: Option<String>,
    drop_held: usize,
    /// Listing a channel's messages answers 503 (`fail_message_lists`).
    fail_message_lists: bool,
    /// The same with 403, as for a bot that may not read the history.
    refuse_message_lists: bool,
    /// Opening a DM answers 503 (`fail_dm_opens`), and how often it did.
    fail_dm_opens: bool,
    failed_dm_opens: usize,
    /// Where a forum post's create waits (`hold_thread_creates`), and how many
    /// creates wait there now.
    thread_hold: Option<threads::HoldAt>,
    thread_held: usize,
    /// The same for a guild channel's create (`hold_channel_creates`).
    channel_hold: Option<threads::HoldAt>,
    channel_held: usize,
    /// Threads the owner deleted (`delete_thread`): an edit of one answers 404.
    deleted_threads: Vec<u64>,
    /// An edit of a thread answers 403, as a bot without Manage Threads is
    /// answered (`refuse_thread_patch`).
    refuse_thread_patch: bool,
    /// Every forum post is deleted the moment it is made, the create still
    /// answering 200 (`delete_new_posts`).
    delete_new_posts: bool,
    /// The guild the viewer check reads, when one is set.
    guild: Option<Guild>,
    /// Each DM channel the bot opened, and its user.
    dms: BTreeMap<u64, u64>,
    /// What the binding answered each interaction, in order.
    replies: Vec<Reply>,
    /// Each interaction `press` sent, by id, and its channel.
    pressed: BTreeMap<String, u64>,
    /// The message each press was on, by its interaction's id.
    pressed_on: BTreeMap<String, String>,
    /// Whether an update in a press's answer (type 7) is made on its message (`apply_updates`).
    applies_updates: bool,
    /// When a test says an interaction arrived (`backdate_interaction`): Discord's rule is that its first
    /// response comes within three seconds, or the interaction is unknown (10062) and the person sees
    /// "Something went wrong". An interaction not named here is never late.
    arrived: BTreeMap<String, std::time::Instant>,
    /// The messages the binding answered an interaction with (an ephemeral
    /// view, say), by the interaction's id: kept apart from the channel's
    /// messages, and pressable (`press_reply`).
    ephemerals: BTreeMap<String, Msg>,
    /// The guild's member list answers 403 (M4 19c): who can view a channel
    /// cannot be read.
    refuse_members: bool,
    /// A pin answers 403, as Discord does a bot without Manage Messages
    /// (39b): the board stays unpinned.
    refuse_pins: bool,
    /// A voice channel's status answers 403, as Discord does a bot without
    /// Set Voice Channel Status (theseus-arp9l).
    refuse_voice_status: bool,
    /// A message create in a channel named here answers its status, and
    /// nothing lands (`fail_creates_in`).
    fail_creates: BTreeMap<u64, u16>,
    /// As `fail_creates`, for a message edit (`fail_edits_in`).
    fail_edits: BTreeMap<u64, u16>,
    /// Each voice-status write that landed, in order: (when, channel, text).
    voice_statuses: Vec<(u64, String, String)>,
    /// The file the guild is read from again at every request (M4 19c), so a
    /// live check can change who can view a channel while a turn runs.
    guild_file: Option<PathBuf>,
    /// Each typed message's attached file, by its URL's path
    /// (`attachments/<id>/<name>`): its type and bytes (theseus-c9l6).
    files: BTreeMap<String, (String, Vec<u8>)>,
    /// The threads the bot made, and the webhooks (theseus-sjzm).
    threads: BTreeMap<u64, FakeThread>,
    webhooks: Vec<FakeHook>,
    forums: std::collections::BTreeSet<u64>,
    /// Scheduled events (`events.rs`): what is held, the id counter, and the switches.
    events: Vec<FakeEvent>,
    next_event: u64,
    event_limit: Option<usize>,
    refuse_events: bool,
    /// Every body a scheduled-events write carried, in order.
    event_bodies: Vec<Value>,
    /// The next this-many scheduled-events writes are rate limited (429).
    events_limited: usize,
    /// Writes refused for what they ask (`events.rs`): by the name a write
    /// gives, the field and code Discord's `errors` names.
    event_refusals: Vec<(String, String, String)>,
    /// An edit to an event under way is refused (issue 129's hypothesis).
    refuse_under_way: bool,
    /// The application's emojis (`emojis.rs`).
    emojis: emojis::Emojis,
    /// Each forum's available tags (theseus-i3do6).
    forum_tags: BTreeMap<u64, Vec<threads::FakeTag>>,
    /// Listing or making a webhook answers 403.
    refuse_webhooks: bool,
    /// A thread's members the bot added (`PUT /channels/<t>/thread-members/<u>`).
    thread_members: BTreeMap<u64, std::collections::BTreeSet<u64>>,
    /// Forums made and refused (`forums.rs`, theseus-bh3t.6).
    forum_rules: forums::Forums,
    /// The last big id given a thread or a webhook.
    next_big: u64,
    /// The channels and categories the bot made, and 403 for them (`channels.rs`).
    channels: BTreeMap<u64, FakeChannel>,
    refuse_channels: bool,
}

pub struct FakeDiscord {
    /// `127.0.0.1:<port>`, for `[discord] rest_proxy`.
    pub addr: String,
    state: Arc<Mutex<State>>,
    /// A file whose first line is the mode, read at every request (the CLI).
    control: Option<PathBuf>,
    /// Where each request and the messages are written (the CLI).
    log: Option<PathBuf>,
    /// The gateway, once `serve_gateway` starts it.
    gateway: OnceLock<Arc<FakeGateway>>,
}

impl FakeDiscord {
    /// Listen on an ephemeral port; answer until the process ends.
    pub fn start() -> Arc<Self> {
        Self::start_on("127.0.0.1:0", None, None).expect("a local port")
    }

    /// Listen on `addr`. `control` names a file holding the mode; `log`, a
    /// JSONL file of requests, beside which `<log>.messages.json` keeps the
    /// messages.
    pub fn start_on(
        addr: &str,
        control: Option<PathBuf>,
        log: Option<PathBuf>,
    ) -> std::io::Result<Arc<Self>> {
        let listener = TcpListener::bind(addr)?;
        let me = Arc::new(Self {
            addr: listener.local_addr()?.to_string(),
            state: Arc::new(Mutex::new(State {
                next_id: 1_600_000_000_000_000_000,
                ..State::default()
            })),
            control,
            log,
            gateway: OnceLock::new(),
        });
        let fake = me.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let fake = fake.clone();
                std::thread::spawn(move || {
                    let _ = fake.answer(stream);
                });
            }
        });
        Ok(me)
    }

    pub fn set_mode(&self, mode: Mode) {
        self.state.lock().unwrap().mode = Some(mode);
    }

    /// Treat interaction `id` as having arrived `ms` ago: a test of the three-second rule without waiting.
    pub fn backdate_interaction(&self, id: &str, ms: u64) {
        let then = std::time::Instant::now()
            .checked_sub(Duration::from_millis(ms))
            .unwrap_or_else(std::time::Instant::now);
        self.state
            .lock()
            .unwrap()
            .arrived
            .insert(id.to_string(), then);
    }

    /// Discord keeps a nonce for a few minutes; the fake, forever unless told: `ms` after a create, its
    /// nonce is no longer honored, and 0 honors none ([`nonce_honored`]).
    pub fn set_nonce_window_ms(&self, ms: u64) {
        self.state.lock().unwrap().nonce_window_ms = Some(ms);
    }

    /// Read the guild from `path` now, and again at every request (M4 19c).
    pub fn watch_guild_file(&self, path: &Path) -> anyhow::Result<()> {
        let text = std::fs::read_to_string(path)?;
        self.set_guild(serde_json::from_str(&text)?);
        self.state.lock().unwrap().guild_file = Some(path.to_path_buf());
        Ok(())
    }

    /// The guild as its file says now; a file that does not read keeps the
    /// guild as it was.
    fn reread_guild(&self) {
        let Some(path) = self.state.lock().unwrap().guild_file.clone() else {
            return;
        };
        if let Some(g) = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<Guild>(&t).ok())
        {
            self.keep_forums_set_guild(g);
        }
    }

    /// Refuse the guild's member list, as Discord does a bot without access
    /// (M4 19c): who can view a channel then cannot be read.
    pub fn refuse_members(&self, refuse: bool) {
        self.state.lock().unwrap().refuse_members = refuse;
    }

    /// Refuse every pin, as Discord does a bot that may not pin (39b).
    pub fn refuse_pins(&self, refuse: bool) {
        self.state.lock().unwrap().refuse_pins = refuse;
    }

    /// Refuse every voice-status write with 403 (theseus-arp9l).
    pub fn refuse_voice_status(&self, refuse: bool) {
        self.state.lock().unwrap().refuse_voice_status = refuse;
    }

    /// The voice-status writes that landed, in order: when (unix ms), the
    /// channel, and the status ("" is a clear).
    pub fn voice_statuses(&self) -> Vec<(u64, String, String)> {
        self.state.lock().unwrap().voice_statuses.clone()
    }

    /// Answer every request this much later.
    pub fn set_delay_ms(&self, ms: u64) {
        self.state.lock().unwrap().delay_ms = ms;
    }

    /// Hold the answer to each create or edit whose content holds `text`:
    /// the write is applied and recorded as `held`, and answered once the
    /// hold is lifted (`None`), or after a minute (theseus-pfv).
    pub fn hold_writes_containing(&self, text: Option<&str>) {
        self.state.lock().unwrap().hold = text.map(str::to_string);
    }

    /// A message create whose content holds `text` waits at the stand-in, not
    /// yet applied; lifted (`None`), or after a minute, it is dropped: the
    /// message never exists and the sender, killed, never hears. The card's
    /// create that never arrived.
    pub fn drop_message_creates_containing(&self, text: Option<&str>) {
        self.state.lock().unwrap().drop_creates = text.map(str::to_string);
    }

    /// While `on`, `GET /channels/<id>/messages` answers 503 (a read that fails).
    pub fn fail_message_lists(&self, on: bool) {
        self.state.lock().unwrap().fail_message_lists = on;
    }

    /// While `on`, that read answers 403: the bot may not read the history.
    pub fn refuse_message_lists(&self, on: bool) {
        self.state.lock().unwrap().refuse_message_lists = on;
    }

    /// While `on`, a DM's channel is not to be had (503).
    pub fn fail_dm_opens(&self, on: bool) {
        self.state.lock().unwrap().fail_dm_opens = on;
    }

    /// Whether this request opens a DM and is refused, counted.
    fn withholds_dm(&self, segs: &[&str]) -> bool {
        let mut st = self.state.lock().unwrap();
        let refused = st.fail_dm_opens && segs == ["users", "@me", "channels"];
        st.failed_dm_opens += usize::from(refused);
        refused
    }

    /// How often a DM's channel was asked for and not given.
    pub fn failed_dm_opens(&self) -> usize {
        self.state.lock().unwrap().failed_dm_opens
    }

    /// How many message creates wait at that hold now.
    pub fn held_message_creates(&self) -> usize {
        self.state.lock().unwrap().drop_held
    }

    /// A create held at the stand-in to be dropped (`drop_message_creates_containing`):
    /// true when it waited, and so is to be dropped unapplied and unanswered.
    fn held_to_drop(&self, body: &Value) -> bool {
        let said = format!(
            "{}{}",
            body["content"].as_str().unwrap_or_default(),
            v2_text(&body["components"])
        );
        if !self.dropping(&said) {
            return false;
        }
        self.state.lock().unwrap().drop_held += 1;
        for _ in 0..60_000 {
            if !self.dropping(&said) {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let mut st = self.state.lock().unwrap();
        st.drop_held = st.drop_held.saturating_sub(1);
        true
    }

    /// Whether a message create of `content` is held to be dropped now.
    fn dropping(&self, content: &str) -> bool {
        let st = self.state.lock().unwrap();
        st.drop_creates
            .as_deref()
            .is_some_and(|h| content.contains(h))
    }

    /// Whether a write of `content` is held now.
    fn holding(&self, content: &str) -> bool {
        let st = self.state.lock().unwrap();
        st.hold.as_deref().is_some_and(|h| content.contains(h))
    }

    /// A held write's wait: until its hold is lifted, or a minute passes.
    fn wait_released(&self, content: &str) {
        for _ in 0..60_000 {
            if !self.holding(content) {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn mode(&self) -> Mode {
        if let Some(m) = self
            .control
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| s.lines().next().and_then(Mode::parse))
        {
            return m;
        }
        self.state.lock().unwrap().mode.unwrap_or(Mode::Up)
    }

    /// From now on, an update in a press's answer (type 7) edits the message that was pressed, as Discord does.
    /// Off unless a test asks: else the message shows only the edits that were sent for it.
    pub fn apply_updates(&self) {
        self.state.lock().unwrap().applies_updates = true;
    }

    /// Every message in `channel`, in the order they were created.
    pub fn messages(&self, channel: u64) -> Vec<Msg> {
        let c = channel.to_string();
        self.state
            .lock()
            .unwrap()
            .messages
            .iter()
            .filter(|m| m.channel == c)
            .cloned()
            .collect()
    }

    pub fn all_messages(&self) -> Vec<Msg> {
        self.state.lock().unwrap().messages.clone()
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.state.lock().unwrap().seen.clone()
    }

    /// REST and a gateway on ephemeral ports (theseus-6g62).
    pub fn start_with_gateway() -> Arc<Self> {
        let fake = Self::start();
        fake.serve_gateway("127.0.0.1:0").expect("a local port");
        fake
    }

    /// Also serve a gateway on `addr`; its `ws://` URL is what `[discord]
    /// gateway_proxy` takes. Its READY names the guild the fake holds then.
    pub fn serve_gateway(self: &Arc<Self>, addr: &str) -> std::io::Result<String> {
        let me = Arc::downgrade(self);
        let ready = Arc::new(move || me.upgrade().map_or(Value::Null, |f| f.ready()));
        let gw = FakeGateway::start_on(addr, ready)?;
        let url = gw.url();
        let _ = self.gateway.set(gw);
        Ok(url)
    }

    pub fn gateway(&self) -> Option<&Arc<FakeGateway>> {
        self.gateway.get()
    }

    /// The gateway's counters, or none without a gateway.
    pub fn gateway_state(&self) -> Option<GatewayState> {
        self.gateway.get().map(|g| g.state())
    }

    /// The guild the viewer check reads; the application then reports the
    /// Server Members intent (theseus-ck0k).
    pub fn set_guild(&self, guild: Guild) {
        self.state.lock().unwrap().guild = Some(guild);
    }

    /// What the binding answered each interaction, in order.
    pub fn replies(&self) -> Vec<Reply> {
        self.state.lock().unwrap().replies.clone()
    }

    fn guild_id(&self) -> u64 {
        self.state
            .lock()
            .unwrap()
            .guild
            .as_ref()
            .map_or(DEFAULT_GUILD, |g| g.id)
    }

    /// READY's data: the bot, its guild, and where to resume.
    fn ready(&self) -> Value {
        let resume = self.gateway.get().map(|g| g.url()).unwrap_or_default();
        let mut me = fake_gateway::user_json(BOT_ID, "Theseus (fake)", true);
        me["mfa_enabled"] = json!(false);
        me["verified"] = json!(true);
        me["flags"] = json!(0);
        json!({"v": 10, "user": me,
            "guilds": [{"id": self.guild_id().to_string(), "unavailable": true}],
            "session_id": "fake-session", "resume_gateway_url": resume, "shard": [0, 1],
            "application": {"id": APP_ID.to_string(), "flags": self.app_flags()}})
    }

    fn app_flags(&self) -> u64 {
        // Its page has Message Content Intent on, as the setup asks for (issue 177).
        const MESSAGE_CONTENT_LIMITED: u64 = 1 << 19;
        if self.state.lock().unwrap().guild.is_some() {
            GATEWAY_GUILD_MEMBERS_LIMITED | MESSAGE_CONTENT_LIMITED
        } else {
            MESSAGE_CONTENT_LIMITED
        }
    }

    /// A message `t.user` types, sent through the gateway as Discord sends
    /// it, and kept with the channel's messages. Its id, or why it could
    /// not be sent.
    pub fn say(&self, t: &Typed<'_>) -> Result<String, String> {
        self.say_to(t, None, false, true)
    }

    /// `say`, as a reply to the message `reply_to` (theseus-sjzm): the
    /// gateway's payload carries the message reference, as Discord's does.
    pub fn say_reply(&self, t: &Typed<'_>, reply_to: &str) -> Result<String, String> {
        self.say_to(t, Some(reply_to), false, true)
    }

    /// `say` or `say_reply` by a bot account (issue 76): the gateway's author
    /// carries `bot: true`, as Discord's does for another bot's message.
    pub fn say_bot(&self, t: &Typed<'_>, reply_to: Option<&str>) -> Result<String, String> {
        self.say_to(t, reply_to, true, true)
    }

    /// `say`, `say_reply` or `say_bot` while the bot does not listen (build
    /// 313): the message stands in the channel, as `GET
    /// /channels/<id>/messages` answers it, and no gateway carries it. It was
    /// written `ago_ms` before now. Its id.
    pub fn say_unheard(
        &self,
        t: &Typed<'_>,
        reply_to: Option<&str>,
        bot: bool,
        ago_ms: u64,
    ) -> String {
        let id = self
            .say_to(t, reply_to, bot, false)
            .expect("a gateway is served");
        let mut st = self.state.lock().unwrap();
        if let Some(m) = st.messages.iter_mut().find(|m| m.id == id) {
            m.created_ms = m.created_ms.saturating_sub(ago_ms);
        }
        id
    }

    fn say_to(
        &self,
        t: &Typed<'_>,
        reply_to: Option<&str>,
        bot: bool,
        heard: bool,
    ) -> Result<String, String> {
        let gw = self.gateway.get().ok_or("the fake serves no gateway")?;
        let file = match t.file {
            Some(p) => Some((
                p.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "file".into()),
                std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?,
            )),
            None => None,
        };
        let (at, id) = {
            let mut st = self.state.lock().unwrap();
            let at = match t.channel {
                Some(c) => Where {
                    channel: c,
                    guild: Some(st.guild.as_ref().map_or(DEFAULT_GUILD, |g| g.id)),
                },
                None => {
                    let c = t.user + 1;
                    st.dms.insert(c, t.user);
                    Where {
                        channel: c,
                        guild: None,
                    }
                }
            };
            st.next_id += 1;
            let id = st.next_id;
            st.messages.push(Msg {
                name: t.name.to_string(),
                by_bot: bot,
                attachments: json!([]),
                id: id.to_string(),
                channel: at.channel.to_string(),
                content: t.content.to_string(),
                nonce: None,
                components: 0,
                reply_to: reply_to.map(str::to_string),
                edits: 0,
                created_ms: now_ms(),
                allowed_mentions: Value::Null,
                mentions: notified(t.content, &Value::Null),
                author: t.user.to_string(),
                hook: None,
                versions: vec![t.content.to_string()],
                buttons: vec![],
                components_json: json!([]),
                pinned: false,
                flags: 0,
            });
            (at, id)
        };
        let mentioned: Vec<(u64, bool)> = notified(t.content, &Value::Null)
            .iter()
            .filter_map(|u| u.parse().ok())
            .map(|u| (u, u == BOT_ID))
            .collect();
        let mut d = fake_gateway::message_create(id, at, (t.user, t.name), t.content, &mentioned);
        if bot {
            d["author"]["bot"] = json!(true);
        }
        if let Some(to) = reply_to {
            d["type"] = json!(19);
            d["message_reference"] =
                json!({"type": 0, "message_id": to, "channel_id": at.channel.to_string()});
        }
        if let Some((name, bytes)) = file {
            let kind = if name.to_ascii_lowercase().ends_with(".pdf") {
                "application/pdf"
            } else {
                "application/octet-stream"
            };
            let path = format!("attachments/{id}/{name}");
            let url = format!("http://{}/{path}", self.addr);
            d["attachments"] = json!([{"id": (id + 1_000_000).to_string(), "filename": name,
                "size": bytes.len(), "url": url, "proxy_url": url, "content_type": kind}]);
            let mut st = self.state.lock().unwrap();
            st.files.insert(path, (kind.to_string(), bytes));
            if let Some(m) = st.messages.iter_mut().find(|m| m.id == id.to_string()) {
                m.attachments = d["attachments"].clone();
            }
        }
        if heard && !gw.dispatch("MESSAGE_CREATE", d) {
            return Err("no client is connected to the gateway".into());
        }
        Ok(id.to_string())
    }

    /// `user` begins to type, in a guild channel or, with `channel` None, in
    /// their DM with the bot: the gateway's `TYPING_START` (theseus-tnky).
    pub fn typing(&self, user: u64, channel: Option<u64>) -> Result<(), String> {
        let gw = self.gateway.get().ok_or("the fake serves no gateway")?;
        let at = match channel {
            Some(c) => Where {
                channel: c,
                guild: Some(
                    self.state
                        .lock()
                        .unwrap()
                        .guild
                        .as_ref()
                        .map_or(DEFAULT_GUILD, |g| g.id),
                ),
            },
            None => Where {
                channel: user + 1,
                guild: None,
            },
        };
        if gw.dispatch("TYPING_START", fake_gateway::typing_start(at, user)) {
            Ok(())
        } else {
            Err("no client is connected to the gateway".into())
        }
    }

    /// A press of a button on a message the bot posted, by `p.user`, sent
    /// through the gateway as Discord sends it: the interaction carries the
    /// message, buttons and all. The interaction's id, or why it could not
    /// be sent (no such message, or no such button on it).
    pub fn press(&self, p: &Pressed<'_>) -> Result<String, String> {
        self.press_values(p, &[])
    }

    /// The message the binding answered interaction `interaction` with, if it
    /// answered with one (an ephemeral view).
    pub fn reply_message(&self, interaction: &str) -> Option<Msg> {
        self.state
            .lock()
            .unwrap()
            .ephemerals
            .get(interaction)
            .cloned()
    }

    /// A press of a button on the message the binding answered `interaction`
    /// with, as `user` (an ephemeral view's Stop, say).
    pub fn press_reply(
        &self,
        interaction: &str,
        button: &str,
        user: u64,
        name: &str,
    ) -> Result<String, String> {
        let m = self
            .reply_message(interaction)
            .ok_or_else(|| format!("no message answered interaction {interaction}"))?;
        {
            let mut st = self.state.lock().unwrap();
            // Pressable like a posted message, found by its id.
            st.messages.push(m.clone());
        }
        let r = self.press(&Pressed {
            message: &m.id,
            button,
            user,
            name,
        });
        // It was never a channel message.
        self.state.lock().unwrap().messages.retain(|x| x.id != m.id);
        r
    }

    /// A pick in a select menu: `p.button` names the menu by its custom id (or
    /// its placeholder), `values` the options chosen.
    pub fn press_values(&self, p: &Pressed<'_>, values: &[&str]) -> Result<String, String> {
        self.press_with(p, values, false)
    }

    /// `press` by a bot account (issue 76): the interaction's user carries
    /// `bot: true`. Discord lets no bot press a button; the binding must
    /// count such a press for nothing all the same.
    pub fn press_as_bot(&self, p: &Pressed<'_>) -> Result<String, String> {
        self.press_with(p, &[], true)
    }

    fn press_with(&self, p: &Pressed<'_>, values: &[&str], bot: bool) -> Result<String, String> {
        let gw = self.gateway.get().ok_or("the fake serves no gateway")?;
        let (msg, at, iid) = {
            let mut st = self.state.lock().unwrap();
            let msg = st
                .messages
                .iter()
                .find(|m| m.id == p.message)
                .cloned()
                .ok_or_else(|| format!("no message {}", p.message))?;
            let channel: u64 = msg.channel.parse().unwrap_or(0);
            let guild = if st.dms.contains_key(&channel) {
                None
            } else {
                Some(st.guild.as_ref().map_or(DEFAULT_GUILD, |g| g.id))
            };
            st.next_id += 1;
            let iid = st.next_id;
            st.pressed.insert(iid.to_string(), channel);
            st.pressed_on.insert(iid.to_string(), msg.id.clone());
            (msg, Where { channel, guild }, iid)
        };
        let button = msg
            .buttons
            .iter()
            .find(|b| b.label == p.button || b.custom_id == p.button)
            .ok_or_else(|| {
                let labels: Vec<&str> = msg.buttons.iter().map(|b| b.label.as_str()).collect();
                format!(
                    "message {} has no button {:?}; it has {labels:?}",
                    msg.id, p.button
                )
            })?;
        let token = format!("{TOKEN_PREFIX}{iid}");
        let i = fake_gateway::Interaction {
            id: iid,
            app: APP_ID,
            token: &token,
            at,
            user: (p.user, p.name),
        };
        let mut message = message_json(&msg);
        message["components"] = msg.components_json.clone();
        let mut kind = 2;
        walk(&msg.components_json, &mut |c| {
            if c["custom_id"] == button.custom_id.as_str() {
                kind = c["type"].as_u64().unwrap_or(2);
            }
        });
        let mut d =
            fake_gateway::component_press_with(&i, message, &button.custom_id, kind, values);
        if bot {
            match d.get_mut("member") {
                Some(m) => m["user"]["bot"] = json!(true),
                None => d["user"]["bot"] = json!(true),
            }
        }
        if !gw.dispatch("INTERACTION_CREATE", d) {
            return Err("no client is connected to the gateway".into());
        }
        Ok(iid.to_string())
    }

    /// A slash command a user types, sent through the gateway as Discord
    /// sends it (theseus-sjzm): `/<name> <sub> key:value…`, in a guild channel,
    /// or in a Discord thread under `parent`. The interaction's id; what the
    /// binding answered is `replies()`.
    pub fn command(&self, c: &Command<'_>) -> Result<String, String> {
        let gw = self.gateway.get().ok_or("the fake serves no gateway")?;
        let (at, iid) = {
            let mut st = self.state.lock().unwrap();
            st.next_id += 1;
            let iid = st.next_id;
            st.pressed.insert(iid.to_string(), c.channel);
            let guild = Some(st.guild.as_ref().map_or(DEFAULT_GUILD, |g| g.id));
            (
                Where {
                    channel: c.channel,
                    guild,
                },
                iid,
            )
        };
        let token = format!("{TOKEN_PREFIX}{iid}");
        let i = fake_gateway::Interaction {
            id: iid,
            app: APP_ID,
            token: &token,
            at,
            user: (c.user, c.name),
        };
        let options: Vec<Value> = c
            .options
            .iter()
            .map(|(k, v)| json!({"name": k, "type": 3, "value": v}))
            .collect();
        let sub = json!([{"name": c.sub, "type": 1, "options": options}]);
        let data =
            json!({"id": "1000000000000000003", "name": c.command, "type": 1, "options": sub});
        let d = fake_gateway::slash_command(&i, c.parent, data);
        if !gw.dispatch("INTERACTION_CREATE", d) {
            return Err("no client is connected to the gateway".into());
        }
        Ok(iid.to_string())
    }

    /// A modal the user submits, sent through the gateway as Discord sends it.
    /// The interaction's id; what the binding answered is `replies()`.
    pub fn modal(&self, m: &Modal<'_>) -> Result<String, String> {
        let gw = self.gateway.get().ok_or("the fake serves no gateway")?;
        let (mut at, iid) = self.next_interaction(m.channel);
        // A form submitted in a direct message is from no guild, as a press there is.
        if self.state.lock().unwrap().dms.contains_key(&m.channel) {
            at.guild = None;
        }
        let token = format!("{TOKEN_PREFIX}{iid}");
        let i = fake_gateway::Interaction {
            id: iid,
            app: APP_ID,
            token: &token,
            at,
            user: (m.user, m.name),
        };
        let d = fake_gateway::modal_submit(&i, m.custom_id, m.fields);
        if !gw.dispatch("INTERACTION_CREATE", d) {
            return Err("no client is connected to the gateway".into());
        }
        Ok(iid.to_string())
    }

    /// Like `modal`, for a form that belongs to `card`: the event carries that message, and later
    /// edits are held to its kind.
    pub fn modal_from(&self, m: &Modal<'_>, card: &Msg) -> Result<String, String> {
        let gw = self.gateway.get().ok_or("the fake serves no gateway")?;
        let (mut at, iid) = self.next_interaction(m.channel);
        {
            let mut st = self.state.lock().unwrap();
            if st.dms.contains_key(&m.channel) {
                at.guild = None;
            }
            // For Components V2, `Msg::content` is only the text gathered from its displays.
            let v2 = card.flags & IS_COMPONENTS_V2 != 0;
            let shape = (card.flags, !v2 && !card.content.is_empty());
            st.cards.insert(iid.to_string(), shape);
        }
        let token = format!("{TOKEN_PREFIX}{iid}");
        let i = fake_gateway::Interaction {
            id: iid,
            app: APP_ID,
            token: &token,
            at,
            user: (m.user, m.name),
        };
        let mut d = fake_gateway::modal_submit(&i, m.custom_id, m.fields);
        let mut message = message_json(card);
        message["components"] = card.components_json.clone();
        message["flags"] = json!(card.flags);
        if card.flags & IS_COMPONENTS_V2 != 0 {
            message["content"] = json!("");
        }
        d["message"] = message;
        if !gw.dispatch("INTERACTION_CREATE", d) {
            return Err("no client is connected to the gateway".into());
        }
        Ok(iid.to_string())
    }

    /// A user typing in the last option of a slash command: Discord's
    /// autocomplete request. What the binding offered is `replies()`' `choices`.
    pub fn autocomplete(&self, c: &Command<'_>) -> Result<String, String> {
        let gw = self.gateway.get().ok_or("the fake serves no gateway")?;
        let (at, iid) = self.next_interaction(c.channel);
        let token = format!("{TOKEN_PREFIX}{iid}");
        let i = fake_gateway::Interaction {
            id: iid,
            app: APP_ID,
            token: &token,
            at,
            user: (c.user, c.name),
        };
        let last = c.options.len().saturating_sub(1);
        let options: Vec<Value> = c
            .options
            .iter()
            .enumerate()
            .map(|(n, (k, v))| {
                let mut o = json!({"name": k, "type": 3, "value": v});
                if n == last {
                    o["focused"] = json!(true);
                }
                o
            })
            .collect();
        let data = if c.sub.is_empty() {
            json!({"id": "1000000000000000003", "name": c.command, "type": 1, "options": options})
        } else {
            let sub = json!([{"name": c.sub, "type": 1, "options": options}]);
            json!({"id": "1000000000000000003", "name": c.command, "type": 1, "options": sub})
        };
        let mut d = fake_gateway::slash_command(&i, c.parent, data);
        d["type"] = json!(4);
        if !gw.dispatch("INTERACTION_CREATE", d) {
            return Err("no client is connected to the gateway".into());
        }
        Ok(iid.to_string())
    }

    fn next_interaction(&self, channel: u64) -> (Where, u64) {
        let mut st = self.state.lock().unwrap();
        st.next_id += 1;
        let iid = st.next_id;
        st.pressed.insert(iid.to_string(), channel);
        let guild = Some(st.guild.as_ref().map_or(DEFAULT_GUILD, |g| g.id));
        (Where { channel, guild }, iid)
    }

    fn record(&self, s: Seen) {
        let mut st = self.state.lock().unwrap();
        if let Some(log) = &self.log {
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(log)
            {
                let _ = writeln!(f, "{}", serde_json::to_string(&s).unwrap_or_default());
            }
            let snapshot = log.with_extension("messages.json");
            let _ = std::fs::write(
                snapshot,
                serde_json::to_string_pretty(&st.messages).unwrap_or_default(),
            );
        }
        st.seen.push(s);
    }

    fn answer(&self, stream: TcpStream) -> std::io::Result<()> {
        let mode = self.mode();
        if mode == Mode::Down {
            // Away: the connection closes before any answer.
            self.record(seen("?", "?", "dropped"));
            drop(stream);
            return Ok(());
        }
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        let Some((method, full, body)) = read_request(&stream)? else {
            return Ok(());
        };
        self.reread_guild();
        let path = full.split('?').next().unwrap_or("").to_string();
        let route = path.trim_start_matches("/api/v10");
        let segs: Vec<&str> = route.trim_matches('/').split('/').collect();
        if let ["_fake", rest @ ..] = segs.as_slice() {
            // A check's own request: never slowed, failed, or recorded.
            return self.control(stream, &method, rest, &body);
        }
        let delay = self.state.lock().unwrap().delay_ms;
        if delay > 0 {
            std::thread::sleep(Duration::from_millis(delay));
        }
        if mode == Mode::Fail || self.withholds_dm(&segs) {
            self.record(seen(&method, &path, "failed"));
            return reply(
                stream,
                503,
                &json!({"message": "Service Unavailable (fake)", "code": 0}),
            );
        }
        if let Some(v) = self.bot_route(&method, &segs, &body) {
            self.record(seen(&method, route, "other"));
            return reply(stream, 200, &v);
        }
        match (method.as_str(), segs.as_slice()) {
            ("GET", ["attachments", ..]) => self.attachment(stream, route),
            ("GET", ["guilds", g, "channels"]) => self.guild_channels(stream, g),
            ("GET", ["channels", c]) => self.channel_read(stream, route, c),
            ("POST", ["channels", c, "threads"]) => self.thread_create(stream, c, &body),
            ("PATCH", ["channels", c]) => self.channel_patch(stream, c, &body),
            ("DELETE", ["channels", c]) => self.channel_delete(stream, c),
            ("POST", ["guilds", g, "channels"]) => self.channel_create(stream, g, &body),
            (_, ["channels", c, "permissions", id]) => {
                self.overwrite_route(stream, &method, c, id, &body)
            }
            (_, ["channels", c, "thread-members", u]) => self.member_route(stream, &method, c, u),
            ("GET", ["channels", c, "webhooks"]) => self.hooks_read(stream, c),
            ("POST", ["channels", c, "webhooks"]) => self.hook_make(stream, c, &body),
            ("POST", ["webhooks", id, token]) if self.is_hook(id) => {
                self.hook_execute(stream, (id, token), &full, &body)
            }
            ("PATCH", ["webhooks", id, token, "messages", m]) if self.is_hook(id) => {
                self.hook_edit(stream, (id, token, m), &body)
            }
            (_, ["applications", _, "emojis", rest @ ..]) => {
                self.emoji_route(stream, (&method, route), rest.first().copied(), &body)
            }
            (_, ["guilds", g, "scheduled-events"]) => {
                self.event_route(stream, &method, route, (g, None), &body)
            }
            (_, ["guilds", g, "scheduled-events", id]) => {
                self.event_route(stream, &method, route, (g, Some(id)), &body)
            }
            ("GET", ["guilds", g, "threads", "active"]) => self.threads_active(stream, g),
            ("GET", ["guilds", g, rest @ ..]) => self.guild_read(stream, route, g, rest, &full),
            ("POST" | "PATCH", ["interactions" | "webhooks", ..]) => {
                self.interaction_route(stream, &method, &segs, &body)
            }
            ("POST", ["channels", c, "typing"]) => self.typing_route(stream, c),
            // A create held to be dropped waits, then is dropped unapplied.
            ("POST", ["channels", _, "messages"]) if self.held_to_drop(&body) => Ok(()),
            ("POST", ["channels", c, "messages"]) if self.create_fails(c).is_some() => {
                self.refuse_create(stream, c)
            }
            ("POST", ["channels", c, "messages"]) => self.create(stream, c, &body, mode),
            ("PATCH", ["channels", c, "messages", m]) => match self.edit_fails(c) {
                Some(status) => self.refuse_edit(stream, route, status),
                None => self.edit(stream, c, m, &body),
            },
            ("DELETE", ["channels", c, "messages", m]) => self.message_delete(stream, route, c, m),
            ("PUT", ["channels", c, "messages", "pins", m]) => self.pin(stream, c, m),
            ("PUT", ["channels", c, "messages", m, "reactions", e, "@me"]) => {
                self.reaction_put(stream, (c, m), e)
            }
            ("DELETE", ["channels", c, "messages", m, "reactions", e, "@me"]) => {
                self.reaction_delete(stream, (c, m), e)
            }
            ("PUT", ["channels", c, "voice-status"]) => self.voice_status(stream, c, &body),
            ("GET", ["channels", c, "messages", "pins"]) => self.pins(stream, route, c),
            ("GET", ["channels", c, "messages"]) => self.messages_list(stream, route, c, &full),
            ("GET", ["channels", c, "messages", m]) => self.message_read(stream, route, c, m),
            _ => {
                self.record(seen(&method, route, "unknown"));
                reply(
                    stream,
                    404,
                    &json!({"message": "Unknown (fake)", "code": 10000}),
                )
            }
        }
    }

    /// `GET /attachments/…`: a file a message uploaded, by its path.
    fn attachment(&self, stream: TcpStream, route: &str) -> std::io::Result<()> {
        let file = self
            .state
            .lock()
            .unwrap()
            .files
            .get(route.trim_matches('/'))
            .cloned();
        self.record(seen("GET", route, "file"));
        match file {
            Some((kind, bytes)) => reply_bytes(stream, &kind, &bytes),
            None => reply(
                stream,
                404,
                &json!({"message": "Unknown attachment", "code": 0}),
            ),
        }
    }

    /// `POST /channels/{c}/typing`: recorded, answered empty.
    fn typing_route(&self, stream: TcpStream, channel: &str) -> std::io::Result<()> {
        self.record(Seen {
            message_id: None,
            ..seen("POST", &format!("/channels/{channel}/typing"), "typing")
        });
        reply_empty(stream)
    }

    fn create(
        &self,
        stream: TcpStream,
        channel: &str,
        body: &Value,
        mode: Mode,
    ) -> std::io::Result<()> {
        let now = now_ms();
        if let Some(why) = v2_refusal(
            body["flags"].as_u64().unwrap_or(0),
            &body["content"],
            &body["components"],
        ) {
            self.record(seen(
                "POST",
                &format!("/channels/{channel}/messages"),
                "invalid",
            ));
            return reply(
                stream,
                400,
                &json!({"message": "Invalid Form Body", "code": 50035,
                "errors": {"components": why}}),
            );
        }
        let nonce = match &body["nonce"] {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        };
        let enforce = body["enforce_nonce"].as_bool().unwrap_or(false);
        let (msg, outcome) = {
            let mut st = self.state.lock().unwrap();
            let window = st.nonce_window_ms;
            let first = nonce.as_ref().filter(|_| enforce).and_then(|n| {
                st.messages.iter().find(|m| {
                    m.channel == channel
                        && m.nonce.as_ref() == Some(n)
                        && nonce_honored(m.created_ms, now, window)
                })
            });
            match first {
                Some(m) => (m.clone(), "deduped"),
                None => {
                    st.next_id += 1;
                    let v2 = body["flags"].as_u64().unwrap_or(0) & IS_COMPONENTS_V2 != 0;
                    let content = if v2 {
                        v2_text(&body["components"])
                    } else {
                        body["content"].as_str().unwrap_or("").to_string()
                    };
                    let allowed = body["allowed_mentions"].clone();
                    let m = Msg {
                        id: st.next_id.to_string(),
                        channel: channel.to_string(),
                        mentions: notified(&content, &allowed),
                        versions: vec![content.clone()],
                        content,
                        nonce: nonce.clone(),
                        components: rows(&body["components"]),
                        reply_to: body["message_reference"]["message_id"]
                            .as_str()
                            .map(str::to_string),
                        edits: 0,
                        created_ms: now,
                        allowed_mentions: allowed,
                        author: BOT_ID.to_string(),
                        buttons: buttons(&body["components"]),
                        components_json: body["components"].clone(),
                        flags: body["flags"].as_u64().unwrap_or(0),
                        ..Msg::default()
                    };
                    st.messages.push(m.clone());
                    (m, "created")
                }
            }
        };
        let hang = mode == Mode::HangCreates;
        let hold = !hang && self.holding(&msg.content);
        self.record(Seen {
            at_ms: now,
            method: "POST".into(),
            path: format!("/channels/{channel}/messages"),
            outcome: match (hang, hold) {
                (true, _) => "hung".into(),
                (_, true) => "held".into(),
                _ => outcome.into(),
            },
            message_id: Some(msg.id.clone()),
            nonce,
            chars: Some(msg.content.chars().count()),
        });
        if hold {
            // The create landed, and its answer waits for the hold.
            self.wait_released(&msg.content);
        }
        if hang {
            // The create landed; its answer is lost. Hold the connection
            // until told otherwise or a minute passes, then close it unanswered.
            for _ in 0..600 {
                if self.mode() != Mode::HangCreates {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            drop(stream);
            return Ok(());
        }
        reply(stream, 200, &message_json(&msg))
    }

    /// Set a voice channel's status, or refuse it with 403 when told to.
    fn voice_status(&self, stream: TcpStream, channel: &str, body: &Value) -> std::io::Result<()> {
        let path = format!("/channels/{channel}/voice-status");
        let status = body["status"].as_str().unwrap_or("").to_string();
        let refuse = self.state.lock().unwrap().refuse_voice_status;
        if refuse {
            self.record(seen("PUT", &path, "refused"));
            return reply(
                stream,
                403,
                &json!({"message": "Missing Permissions", "code": 50013}),
            );
        }
        self.state.lock().unwrap().voice_statuses.push((
            now_ms(),
            channel.to_string(),
            status.clone(),
        ));
        self.record(Seen {
            chars: Some(status.chars().count()),
            ..seen("PUT", &path, "voice_status")
        });
        reply_empty(stream)
    }

    /// Pin a message (39b's board), or refuse it with 403 when told to.
    fn pin(&self, stream: TcpStream, channel: &str, id: &str) -> std::io::Result<()> {
        let path = format!("/channels/{channel}/messages/pins/{id}");
        let found = {
            let mut st = self.state.lock().unwrap();
            let refuse = st.refuse_pins;
            st.messages
                .iter_mut()
                .find(|m| m.channel == channel && m.id == id)
                .map(|m| {
                    m.pinned |= !refuse;
                    refuse
                })
        };
        match found {
            Some(false) => {
                self.record(Seen {
                    message_id: Some(id.to_string()),
                    ..seen("PUT", &path, "pinned")
                });
                reply_empty(stream)
            }
            Some(true) => {
                self.record(seen("PUT", &path, "refused"));
                reply(
                    stream,
                    403,
                    &json!({"message": "Missing Permissions", "code": 50013}),
                )
            }
            None => {
                self.record(seen("PUT", &path, "unknown"));
                reply(
                    stream,
                    404,
                    &json!({"message": "Unknown Message", "code": 10008}),
                )
            }
        }
    }

    /// A channel's pins, the newest first, as Discord lists them.
    fn pins(&self, stream: TcpStream, route: &str, channel: &str) -> std::io::Result<()> {
        self.record(seen("GET", route, "read"));
        let items: Vec<Value> = self
            .state
            .lock()
            .unwrap()
            .messages
            .iter()
            .rev()
            .filter(|m| m.channel == channel && m.pinned)
            .map(|m| json!({"pinned_at": "2026-09-30T00:00:00.000000+00:00", "message": message_json(m)}))
            .collect();
        reply(stream, 200, &json!({"items": items, "has_more": false}))
    }

    /// `GET /channels/<c>/messages/<m>`: the message, or 404.
    fn message_read(
        &self,
        stream: TcpStream,
        route: &str,
        channel: &str,
        id: &str,
    ) -> std::io::Result<()> {
        let found = self
            .state
            .lock()
            .unwrap()
            .messages
            .iter()
            .find(|m| m.channel == channel && m.id == id)
            .map(message_json);
        self.record(seen(
            "GET",
            route,
            if found.is_some() { "read" } else { "missing" },
        ));
        match found {
            Some(m) => reply(stream, 200, &m),
            None => reply(
                stream,
                404,
                &json!({"message": "Unknown Message", "code": 10008}),
            ),
        }
    }

    /// `DELETE /channels/<c>/messages/<m>`: the message goes, or 404.
    fn message_delete(
        &self,
        stream: TcpStream,
        route: &str,
        channel: &str,
        id: &str,
    ) -> std::io::Result<()> {
        let gone = {
            let mut st = self.state.lock().unwrap();
            let n = st.messages.len();
            st.messages
                .retain(|m| !(m.channel == channel && m.id == id));
            st.messages.len() < n
        };
        self.record(seen(
            "DELETE",
            route,
            if gone { "deleted" } else { "missing" },
        ));
        if gone {
            reply_empty(stream)
        } else {
            reply(
                stream,
                404,
                &json!({"message": "Unknown Message", "code": 10008}),
            )
        }
    }

    fn edit(
        &self,
        stream: TcpStream,
        channel: &str,
        id: &str,
        body: &Value,
    ) -> std::io::Result<()> {
        let mut refused = None;
        let found = {
            let mut st = self.state.lock().unwrap();
            st.messages
                .iter_mut()
                .find(|m| m.channel == channel && m.id == id)
                .map(|m| {
                    // An edit keeps the message's flags (the V2 flag cannot be
                    // removed), and is held to the same rules as a create.
                    if let Some(why) = v2_refusal(m.flags, &body["content"], &body["components"]) {
                        refused = Some(why);
                        return m.clone();
                    }
                    let v2 = m.flags & IS_COMPONENTS_V2 != 0;
                    if v2
                        && body["flags"]
                            .as_u64()
                            .is_some_and(|f| f & IS_COMPONENTS_V2 == 0)
                    {
                        refused = Some("IS_COMPONENTS_V2 cannot be removed".into());
                        return m.clone();
                    }
                    m.takes(body);
                    m.clone()
                })
        };
        if let Some(why) = refused {
            self.record(seen(
                "PATCH",
                &format!("/channels/{channel}/messages/{id}"),
                "invalid",
            ));
            return reply(
                stream,
                400,
                &json!({"message": "Invalid Form Body", "code": 50035,
                "errors": {"components": why}}),
            );
        }
        let path = format!("/channels/{channel}/messages/{id}");
        match found {
            Some(m) => {
                let hold = self.holding(&m.content);
                self.record(Seen {
                    message_id: Some(m.id.clone()),
                    chars: Some(m.content.chars().count()),
                    ..seen("PATCH", &path, if hold { "held" } else { "edited" })
                });
                if hold {
                    // The edit landed, and its answer waits for the hold.
                    self.wait_released(&m.content);
                }
                reply(stream, 200, &message_json(&m))
            }
            None => {
                self.record(seen("PATCH", &path, "unknown"));
                reply(
                    stream,
                    404,
                    &json!({"message": "Unknown Message", "code": 10008}),
                )
            }
        }
    }

    /// What the bot asks about itself and sets up as it connects: who it is,
    /// its application (with the members intent when a guild is set), its
    /// guilds, its commands, and a DM's channel (the user's id plus one,
    /// stable per user). Answered 200; None for every other route.
    fn bot_route(&self, method: &str, segs: &[&str], body: &Value) -> Option<Value> {
        Some(match (method, segs) {
            ("GET", ["users", "@me"]) => {
                json!({"id": BOT_ID.to_string(), "username": "Theseus (fake)",
                    "discriminator": "0000", "bot": true, "mfa_enabled": false})
            }
            ("GET", ["oauth2", "applications", "@me"] | ["applications", "@me"]) => {
                json!({"id": APP_ID.to_string(), "name": "theseus-fake", "description": "",
                    "bot_public": false, "bot_require_code_grant": false, "verify_key": "",
                    "flags": self.app_flags()})
            }
            ("GET", ["users", "@me", "guilds"]) => {
                let st = self.state.lock().unwrap();
                let guilds: Vec<Value> = st
                    .guild
                    .iter()
                    .map(|g| {
                        json!({"id": g.id.to_string(), "name": g.name, "icon": null,
                            "owner": false, "permissions": "0", "features": []})
                    })
                    .collect();
                json!(guilds)
            }
            ("PUT", ["applications", _, "commands"]) => json!([]),
            ("POST", ["users", "@me", "channels"]) => {
                let user: u64 = body["recipient_id"]
                    .as_str()
                    .and_then(|s| s.parse().ok())
                    .or_else(|| body["recipient_id"].as_u64())
                    .unwrap_or(0);
                self.state.lock().unwrap().dms.insert(user + 1, user);
                json!({"id": (user + 1).to_string(), "type": 1})
            }
            _ => return None,
        })
    }

    /// An answer to an interaction, by its route: the callback, an edit of
    /// the original response, or a follow-up. Anything else there is a 404.
    fn interaction_route(
        &self,
        stream: TcpStream,
        method: &str,
        segs: &[&str],
        body: &Value,
    ) -> std::io::Result<()> {
        let (path, interaction, kind) = match (method, segs) {
            ("POST", ["interactions", id, _, "callback"]) => (
                format!("/interactions/{id}/{{token}}/callback"),
                Some(*id),
                "callback",
            ),
            ("PATCH", ["webhooks", app, token, "messages", "@original"]) => (
                format!("/webhooks/{app}/{{token}}/messages/@original"),
                token.strip_prefix(TOKEN_PREFIX),
                "original",
            ),
            ("POST", ["webhooks", app, token]) => (
                format!("/webhooks/{app}/{{token}}"),
                token.strip_prefix(TOKEN_PREFIX),
                "followup",
            ),
            _ => {
                // The route as asked, with its token (the third segment) cut
                // out, as for every route above.
                let mut cut = segs.to_vec();
                if let Some(token) = cut.get_mut(2) {
                    *token = "{token}";
                }
                self.record(seen(method, &format!("/{}", cut.join("/")), "unknown"));
                return reply(
                    stream,
                    404,
                    &json!({"message": "Unknown (fake)", "code": 10000}),
                );
            }
        };
        self.interaction_reply(stream, method, &path, interaction, kind, body)
    }

    /// A channel, as the viewer check reads it: a guild channel with its
    /// overwrites, or a DM the bot opened.
    fn channel_read(&self, stream: TcpStream, route: &str, id: &str) -> std::io::Result<()> {
        self.record(seen("GET", route, "read"));
        let found = {
            let st = self.state.lock().unwrap();
            let c: u64 = id.parse().unwrap_or(0);
            let forum = st.forums.contains(&c);
            match (&st.guild, st.dms.contains_key(&c), st.threads.get(&c)) {
                (_, _, Some(t)) => Some(threads::thread_json(t)),
                _ if st.channels.get(&c).is_some_and(|ch| !ch.deleted) => {
                    st.channels.get(&c).map(channels::channel_json)
                }
                (_, true, _) => Some(json!({"id": id, "type": 1})),
                (Some(g), false, None) => g.channels.iter().find(|ch| ch.id == c).map(|ch| {
                    let mut j = channel_json(g.id, ch);
                    if forum {
                        j["type"] = json!(15);
                        j["available_tags"] = threads::forum_json(
                            id,
                            &st.forum_tags.get(&c).cloned().unwrap_or_default(),
                        )["available_tags"]
                            .clone();
                    }
                    j
                }),
                (None, false, None) => None,
            }
        };
        match found {
            Some(c) => reply(stream, 200, &c),
            None => reply(
                stream,
                404,
                &json!({"message": "Unknown Channel", "code": 10003}),
            ),
        }
    }

    /// The guild, its members (a page after `after`, up to `limit`), or one
    /// member, from the guild set (theseus-ck0k).
    fn guild_read(
        &self,
        stream: TcpStream,
        route: &str,
        id: &str,
        rest: &[&str],
        full: &str,
    ) -> std::io::Result<()> {
        self.record(seen("GET", route, "read"));
        let guild = self.state.lock().unwrap().guild.clone();
        let Some(g) = guild.filter(|g| g.id.to_string() == id) else {
            return reply(
                stream,
                404,
                &json!({"message": "Unknown Guild", "code": 10004}),
            );
        };
        match rest {
            [] => reply(stream, 200, &guild_json(&g)),
            ["members"] if self.state.lock().unwrap().refuse_members => reply(
                stream,
                403,
                &json!({"message": "Missing Access", "code": 50001}),
            ),
            ["members"] => {
                let after: u64 = query(full, "after")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                let limit: usize = query(full, "limit")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1);
                let mut members: Vec<&Member> = g.members.iter().filter(|m| m.id > after).collect();
                members.sort_by_key(|m| m.id);
                let page: Vec<Value> = members.iter().take(limit).map(|m| member_json(m)).collect();
                reply(stream, 200, &json!(page))
            }
            ["members", u] => match g.members.iter().find(|m| m.id.to_string() == *u) {
                Some(m) => reply(stream, 200, &member_json(m)),
                None => reply(
                    stream,
                    404,
                    &json!({"message": "Unknown Member", "code": 10007}),
                ),
            },
            _ => reply(
                stream,
                404,
                &json!({"message": "Unknown (fake)", "code": 10000}),
            ),
        }
    }

    /// Why an answer to an interaction is refused, if it is: its status and body, with the
    /// answer kept under a kind of its own, which a person never sees.
    fn refuse_answer(
        &self,
        r: &mut Reply,
        interaction: Option<&str>,
        data: &Value,
    ) -> Option<(u16, Value)> {
        let id = interaction.unwrap_or_default();
        let mut st = self.state.lock().unwrap();
        let refused = if st.late(&r.kind, id) {
            // Past the three seconds.
            (
                404,
                json!({"message": "Unknown interaction", "code": 10062}),
            )
        } else {
            r.ephemeral |= r.kind == "original" && st.deferred_private(id);
            // Edits of the form's own message must fit its kind.
            let updates = r.kind == "original" || r.response_type == Some(7);
            let card = st.cards.get(id).copied().filter(|_| updates);
            let why = card.and_then(|c| update_refusal(c, data))?;
            let body = json!({"message": "Invalid Form Body", "code": 50035,
                "errors": {"data": {"_errors": [{"message": why}]}}});
            (400, body)
        };
        r.kind = "refused".into();
        st.replies.push(r.clone());
        Some(refused)
    }

    /// An answer to an interaction: kept, and answered as Discord does. The
    /// token stays out of the recorded path.
    fn interaction_reply(
        &self,
        stream: TcpStream,
        method: &str,
        path: &str,
        interaction: Option<&str>,
        kind: &str,
        body: &Value,
    ) -> std::io::Result<()> {
        self.record(seen(method, path, kind));
        // A callback's message is in `data`; an edit's and a follow-up's is the body.
        let data = if kind == "callback" {
            &body["data"]
        } else {
            body
        };
        let mut r = Reply {
            at_ms: now_ms(),
            interaction: interaction.map(str::to_string),
            kind: kind.to_string(),
            response_type: body["type"].as_u64().filter(|_| kind == "callback"),
            content: data["content"].as_str().map(str::to_string).or_else(|| {
                // A Components V2 answer: the text its displays show.
                data["components"]
                    .is_array()
                    .then(|| v2_text(&data["components"]))
            }),
            ephemeral: data["flags"].as_u64().is_some_and(|f| f & 64 != 0),
            allowed_mentions: data["allowed_mentions"].clone(),
            choices: data["choices"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|c| {
                    (
                        c["name"].as_str().unwrap_or("").to_string(),
                        c["value"].as_str().unwrap_or("").to_string(),
                    )
                })
                .collect(),
            modal: (kind == "callback" && body["type"].as_u64() == Some(9)).then(|| data.clone()),
            components: data["components"].clone(),
        };
        if let Some((status, body)) = self.refuse_answer(&mut r, interaction, data) {
            return reply(stream, status, &body);
        }
        let content = r.content.clone().unwrap_or_default();
        {
            let mut st = self.state.lock().unwrap();
            if r.response_type == Some(7) {
                st.updated(interaction, data);
            }
            if kind == "callback"
                && matches!(r.response_type, Some(4 | 7))
                && data["components"].is_array()
            {
                // A message the binding answered with: kept to be pressed.
                st.next_id += 1;
                let channel = interaction
                    .and_then(|i| st.pressed.get(i).copied())
                    .unwrap_or(1);
                let m = Msg {
                    id: st.next_id.to_string(),
                    channel: channel.to_string(),
                    content: content.clone(),
                    nonce: None,
                    components: rows(&data["components"]),
                    reply_to: None,
                    edits: 0,
                    created_ms: now_ms(),
                    allowed_mentions: Value::Null,
                    mentions: vec![],
                    author: BOT_ID.to_string(),
                    versions: vec![content.clone()],
                    buttons: buttons(&data["components"]),
                    components_json: data["components"].clone(),
                    flags: data["flags"].as_u64().unwrap_or(0),
                    ..Msg::default()
                };
                if let Some(i) = interaction {
                    st.ephemerals.insert(i.to_string(), m);
                }
            }
            st.replies.push(r);
        }
        if kind == "callback" {
            return reply_empty(stream);
        }
        let mut st = self.state.lock().unwrap();
        st.next_id += 1;
        // The interaction's channel, when `press` sent it.
        let channel = interaction
            .and_then(|i| st.pressed.get(i).copied())
            .unwrap_or(1);
        let m = json!({"id": st.next_id.to_string(), "channel_id": channel.to_string(), "content": content,
            "author": fake_gateway::user_json(BOT_ID, "Theseus (fake)", true),
            "timestamp": "2026-09-30T00:00:00.000000+00:00", "edited_timestamp": null, "tts": false,
            "mention_everyone": false, "mentions": [], "mention_roles": [], "attachments": [],
            "embeds": [], "pinned": false, "type": 0});
        drop(st);
        reply(stream, 200, &m)
    }

    /// A check's request, under `/_fake/`: send a typed message or a press
    /// through the gateway, set the guild, or read what the fake holds.
    fn control(
        &self,
        stream: TcpStream,
        method: &str,
        rest: &[&str],
        body: &Value,
    ) -> std::io::Result<()> {
        let s = |k: &str| body[k].as_str().unwrap_or("").to_string();
        let n = |k: &str| {
            body[k]
                .as_u64()
                .or_else(|| body[k].as_str().and_then(|v| v.parse().ok()))
        };
        let sent = |r: Result<String, String>| match r {
            Ok(id) => (200, json!({"id": id})),
            Err(e) => (409, json!({"error": e})),
        };
        let (status, out) = match (method, rest) {
            ("POST", ["say"]) => {
                let file = s("file");
                sent(self.say(&Typed {
                    user: n("user").unwrap_or(0),
                    name: &s("name"),
                    channel: n("channel"),
                    content: &s("content"),
                    file: (!file.is_empty()).then(|| std::path::Path::new(&file)),
                }))
            }
            ("POST", ["press"]) => sent(self.press(&Pressed {
                message: &s("message"),
                button: &s("button"),
                user: n("user").unwrap_or(0),
                name: &s("name"),
            })),
            ("POST", ["guild"]) => match serde_json::from_value::<Guild>(body.clone()) {
                Ok(g) => {
                    self.set_guild(g);
                    (200, json!({"ok": true}))
                }
                Err(e) => (400, json!({"error": e.to_string()})),
            },
            ("POST", ["interact"]) => self.control_interact(body),
            ("POST", ["react"]) => self.control_react(body),
            ("GET", ["messages"]) => (200, json!(self.all_messages())),
            ("GET", ["replies"]) => (200, json!(self.replies())),
            ("GET", ["gateway"]) => (200, json!(self.gateway_state())),
            // The threads and posts the bot made, with every name, tag set
            // and archive state they had (theseus-i3do6).
            ("GET", ["threads"]) => (200, json!(self.threads())),
            ("POST", ["forum"]) => match n("channel") {
                Some(c) => {
                    self.set_forum(c);
                    (200, json!({"ok": true}))
                }
                None => (400, json!({"error": "a forum needs its channel"})),
            },
            _ => (404, json!({"error": "no such control route"})),
        };
        reply(stream, status, &out)
    }
}

/// One request: its method, its target with the query, and its body. Only
/// the body's length is read of the headers; every other header, the
/// token's among them, is dropped unread. None when the client sent nothing.
fn read_request(stream: &TcpStream) -> std::io::Result<Option<(String, String, Value)>> {
    let mut r = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    if r.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let full = parts.next().unwrap_or("").to_string();
    let mut len = 0usize;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h)? == 0 {
            break;
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body)?;
    Ok(Some((
        method,
        full,
        serde_json::from_slice(&body).unwrap_or(Value::Null),
    )))
}

/// A query parameter's value.
fn query<'a>(full: &'a str, key: &str) -> Option<&'a str> {
    full.split_once('?')?
        .1
        .split('&')
        .find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))
}

/// A guild channel as Discord answers it, with its overwrites.
fn channel_json(guild: u64, c: &Channel) -> Value {
    let overwrites: Vec<Value> = c
        .overwrites
        .iter()
        .map(|o| json!({"id": o.id.to_string(), "type": o.kind, "allow": o.allow.to_string(), "deny": o.deny.to_string()}))
        .collect();
    json!({"id": c.id.to_string(), "type": 0, "guild_id": guild.to_string(), "name": c.name,
        "position": 0, "permission_overwrites": overwrites})
}

fn role_json(id: u64, name: &str, permissions: u64) -> Value {
    json!({"id": id.to_string(), "name": name, "color": 0,
        "colors": {"primary_color": 0, "secondary_color": null, "tertiary_color": null},
        "hoist": false, "managed": false, "mentionable": false,
        "permissions": permissions.to_string(), "position": 0, "flags": 0})
}

/// The guild as Discord answers it: what twilight requires, with its owner
/// and its roles, `@everyone` first.
fn guild_json(g: &Guild) -> Value {
    let mut roles = vec![role_json(g.id, "@everyone", g.everyone)];
    roles.extend(
        g.roles
            .iter()
            .map(|r| role_json(r.id, &r.name, r.permissions)),
    );
    json!({"id": g.id.to_string(), "name": g.name, "owner_id": g.owner.to_string(), "roles": roles,
        "afk_timeout": 300, "default_message_notifications": 0, "explicit_content_filter": 0,
        "features": [], "mfa_level": 0, "nsfw_level": 0, "preferred_locale": "en-US",
        "premium_progress_bar_enabled": false, "system_channel_flags": 0, "verification_level": 0,
        "emojis": [], "stickers": []})
}

fn member_json(m: &Member) -> Value {
    let roles: Vec<String> = m.roles.iter().map(u64::to_string).collect();
    json!({"user": fake_gateway::user_json(m.id, &m.name, m.bot), "roles": roles,
        "joined_at": "2026-09-30T00:00:00.000000+00:00", "deaf": false, "mute": false, "flags": 0,
        "nick": null, "communication_disabled_until": null})
}

/// Whether a create at `now` gets back the message made at `created_ms` under the same nonce. The window
/// opens at the first create's own millisecond and shuts `window` milliseconds later, so a window of 0
/// honors no nonce at all, which is what a test that sets it to say "the window has closed" means; with no
/// window it never shuts. It used to read `<=`, which kept a window of 0 open through the first create's
/// own millisecond: on a fast host a second create in that millisecond got the first message back, and a
/// lane's text board, whose nonce is the V2 board's (one key), was taken for the V2 one (issue 77, line 2:
/// `courier::tests_v2::a_recorded_v2_board_is_not_taken_for_the_text_board`).
fn nonce_honored(created_ms: u64, now: u64, window: Option<u64>) -> bool {
    window.is_none_or(|w| now.saturating_sub(created_ms) < w)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn seen(method: &str, path: &str, outcome: &str) -> Seen {
    Seen {
        at_ms: now_ms(),
        method: method.into(),
        path: path.into(),
        outcome: outcome.into(),
        message_id: None,
        nonce: None,
        chars: None,
    }
}

/// A message as Discord answers it: the fields twilight's model requires,
/// and the users it notified as its `mentions` (theseus-9j9).
fn message_json(m: &Msg) -> Value {
    let mentions: Vec<Value> = m
        .mentions
        .iter()
        .map(|id| json!({"id": id, "username": format!("user-{id}"), "discriminator": "0000", "avatar": null, "bot": false, "public_flags": 0}))
        .collect();
    let ours = m.author == BOT_ID.to_string() || m.hook.is_some();
    let bot = ours || m.by_bot;
    let name = match &m.hook {
        Some(h) => h.clone(),
        None if !m.name.is_empty() => m.name.clone(),
        None if bot => "Theseus (fake)".to_string(),
        None => format!("user-{}", m.author),
    };
    let mut j = json!({
        "id": m.id, "channel_id": m.channel, "content": m.content,
        "author": {"id": m.author, "username": name, "discriminator": "0000", "bot": bot},
        "webhook_id": m.hook.as_ref().map(|_| m.author.clone()),
        "timestamp": listing::written_at(m.created_ms), "edited_timestamp": null, "tts": false,
        "mention_everyone": false, "mentions": mentions, "mention_roles": [], "attachments": m.attachments.as_array().cloned().unwrap_or_default(), "embeds": [],
        "pinned": m.pinned, "type": 0, "nonce": m.nonce, "flags": m.flags,
        "components": if m.components_json.is_array() { m.components_json.clone() } else { json!([]) },
    });
    if let Some(to) = &m.reply_to {
        j["type"] = json!(19);
        j["message_reference"] = json!({"type": 0, "message_id": to, "channel_id": m.channel});
    }
    j
}

/// A file's bytes, as a CDN answers them (theseus-c9l6).
fn reply_bytes(mut stream: TcpStream, kind: &str, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        bytes.len()
    )?;
    stream.write_all(bytes)?;
    stream.flush()
}

fn reply(mut stream: TcpStream, status: u16, body: &Value) -> std::io::Result<()> {
    let text = body.to_string();
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        503 => "Service Unavailable",
        _ => "Status",
    };
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
        text.len()
    )?;
    stream.flush()
}

fn reply_empty(mut stream: TcpStream) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 204 No Content\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
    )?;
    stream.flush()
}

#[cfg(test)]
mod tests;
