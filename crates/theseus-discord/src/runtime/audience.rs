//! Who can view a guild channel: the place rule's one read of a channel bound
//! `private = true` (theseus-nbsh), at the binding's start, which health
//! shows; and whether a channel is the owner's alone right now, which a task's
//! report asks before it leaves his conversation (`courier/aside.rs`). A child of `runtime`, apart from it for the shape budget's file
//! ceiling.

use std::time::Duration;

use twilight_model::channel::ChannelType;
use twilight_model::guild::Permissions;
use twilight_model::id::marker::RoleMarker;
use twilight_model::id::Id;

use super::Shared;
use crate::viewers;

/// A guild channel as a read of its viewers finds it.
pub(crate) struct View {
    /// Every member who can view it, the bot aside.
    pub(super) viewers: Vec<viewers::Member>,
}

/// How long the read of who can view a channel may take: past it nothing is known.
const READ_WITHIN: Duration = Duration::from_secs(10);

impl Shared {
    /// Why the guild channel `channel` is not shown to be the owners' and the bot's alone, as Discord has it now; none
    /// when it is. What cannot be read shows nothing.
    pub(crate) async fn not_his_alone(&self, channel: u64) -> Option<String> {
        self.others_read(channel, false).await
    }

    async fn others_read(&self, channel: u64, threads: bool) -> Option<String> {
        match tokio::time::timeout(READ_WITHIN, self.others_in(channel, threads)).await {
            Ok(Ok(others)) => others,
            Ok(Err(e)) => Some(format!("who can view it could not be read: {e:#}")),
            Err(_) => Some("who can view it could not be read in time".into()),
        }
    }

    /// Whether the owners alone read what is said in the place `target`, as Discord has it now: an owner's DM, or a place
    /// bound private that nobody else can view, a thread by the channel it is in. Its class alone is only a word, and a
    /// guest he let into a task's channel leaves that word as it is.
    pub(crate) async fn is_his_alone(&self, target: &str) -> bool {
        if let Some(user) = target.strip_prefix("discord:dm:") {
            return user.parse().is_ok_and(|u| self.is_owner(u));
        }
        let channel = target.strip_prefix("discord:channel:");
        let Some(channel) = channel.and_then(|c| c.parse().ok()) else {
            return false;
        };
        if !self.is_private(target) {
            return false;
        }
        let others = self.others_read(channel, true).await;
        if let Some(why) = &others {
            tracing::info!(channel, %why, "a reply of his is not taken there");
        }
        others.is_none()
    }

    /// Whether what an owner writes in `channel` reaches a place of this daemon's: by the gate that his message meets
    /// (`Routes::resolve`), which wants its writer among the channel's `users`. Any owner may be the one who reads there.
    pub(crate) fn is_heard(&self, channel: u64) -> bool {
        let owners = self.owner_ids();
        let routes = self.routes.lock().unwrap();
        let hears = |owner: &u64| {
            let to = routes.resolve(Some(channel), true, Some(*owner));
            to.is_some_and(|to| to.allowed)
        };
        !owners.is_empty() && owners.iter().all(hears)
    }

    /// The channel's own overwrites and the guild's roles are enough when they let in nobody else and no role sees
    /// everything; else every member is read.
    /// With `threads`, a thread is read by its parent, whose viewers are its own.
    async fn others_in(&self, channel: u64, threads: bool) -> anyhow::Result<Option<String>> {
        anyhow::ensure!(self.bot_id() != 0, "the bot is not known yet");
        let mut ch = self.http.channel(Id::new(channel)).await?.model().await?;
        let mut plain = ch.kind == ChannelType::GuildText;
        if threads && ch.kind.is_thread() {
            let parent = ch.parent_id;
            let parent = parent.ok_or_else(|| anyhow::anyhow!("its channel is not named"))?;
            ch = self.http.channel(parent).await?.model().await?;
            plain = matches!(ch.kind, ChannelType::GuildText | ChannelType::GuildForum);
        }
        // An announcement channel is followed from other servers.
        if !plain {
            return Ok(Some("it is not a plain text channel".into()));
        }
        let guild = ch
            .guild_id
            .ok_or_else(|| anyhow::anyhow!("it is not a guild channel"))?;
        let guild = self.http.guild(guild).await?.model().await?;
        let owners = self.owner_ids();
        let let_in = super::notify_channel::viewable_by_others(
            &serde_json::to_value(&ch)?,
            &guild.id.to_string(),
            &owners,
            self.bot_id(),
        );
        let sees_all = guild.roles.iter().any(|r| {
            let bot = r.tags.as_ref().and_then(|t| t.bot_id).map(Id::get);
            r.permissions.contains(Permissions::ADMINISTRATOR) && bot != Some(self.bot_id())
        });
        if !let_in && !sees_all && owners.contains(&guild.owner_id.get()) {
            return Ok(None);
        }
        anyhow::ensure!(self.members_intent().await, viewers::NO_INTENT_AUDIENCE);
        let viewers = self.view(ch.id.get()).await?.viewers;
        let other = viewers.into_iter().find(|m| !owners.contains(&m.id));
        Ok(other.map(|m| format!("{} can view it", m.name)))
    }

    /// Who can view a channel bound `private = true`, read once at the
    /// binding's start (the place rule, theseus-nbsh), for health. Never
    /// before a turn: the operator's word is trusted, and this checks it.
    /// Never in a trusted guild, whose word covers it (theseus-rdqg).
    pub(crate) async fn check_private(&self, channel: u64, name: &str) {
        let viewers = match self.members_intent().await {
            false => Err(viewers::NO_INTENT_AUDIENCE.to_string()),
            true => self
                .view(channel)
                .await
                .map(|v| v.viewers.into_iter().map(|m| (m.id, m.name)).collect())
                .map_err(|e| format!("{e:#}")),
        };
        self.core.private_place_viewed(channel, name, viewers);
    }

    /// Everyone who can view a guild channel, the bot aside: the guild's
    /// roles and owner, the channel's overwrites, and every member, through
    /// twilight's permission calculation. The place rule's check takes those
    /// who are not an owner.
    pub(super) async fn view(&self, channel: u64) -> anyhow::Result<View> {
        let ch = self.http.channel(Id::new(channel)).await?.model().await?;
        let guild_id = ch
            .guild_id
            .ok_or_else(|| anyhow::anyhow!("it is not a guild channel"))?;
        let guild = self.http.guild(guild_id).await?.model().await?;
        let roles: Vec<(Id<RoleMarker>, Permissions)> =
            guild.roles.iter().map(|r| (r.id, r.permissions)).collect();
        let mut members = Vec::new();
        let mut after = None;
        loop {
            let mut req = self.http.guild_members(guild_id).limit(1000);
            if let Some(a) = after {
                req = req.after(a);
            }
            let page = req.await?.models().await?;
            let full = page.len() == 1000;
            after = page.last().map(|m| m.user.id);
            members.extend(page.into_iter().map(|m| viewers::Member {
                id: m.user.id.get(),
                name: m.user.name,
                roles: m.roles,
            }));
            if !full {
                break;
            }
        }
        let g = viewers::Guild {
            id: guild_id,
            owner: guild.owner_id,
            roles: &roles,
        };
        let overwrites = ch.permission_overwrites.unwrap_or_default();
        let viewers = viewers::can_view(&g, ch.kind, &overwrites, &members, self.bot_id())
            .into_iter()
            .cloned()
            .collect();
        Ok(View { viewers })
    }
}
