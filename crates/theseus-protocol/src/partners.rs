//! Other Theseus servers this one is paired with (374), and the one that asks to be. `docs/design/partners.md`.

use serde::{Deserialize, Serialize};

/// A server about to be paired, as its owner sees it: one of `partner.connect`'s, or one that asked here.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PartnerAsked {
    /// Which one is meant, for `partner.wait` and `partner.answer`.
    pub ask: String,
    /// What it calls itself. It has the form of a name, and no more is known of it.
    pub name: String,
    /// Its key's, in groups two people can read to each other.
    pub fingerprint: String,
    /// Six digits that both owners see. Two codes that differ mean that somebody is between the servers.
    pub code: String,
    /// It asked here; else this server asked it.
    pub came: bool,
    /// Its owner has said yes, and this one's word is the last.
    pub theirs_yes: bool,
    pub ends_at_ms: u64,
    /// What its questions may cost a day, once the two are paired.
    pub day_usd: f64,
}

/// A paired server.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PartnerInfo {
    pub id: String,
    pub name: String,
    pub fingerprint: String,
    /// Where it is tried; none, and nothing is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub address: Option<String>,
    pub paired_at_ms: u64,
    /// A connection stands, since then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub connected_at_ms: Option<u64>,
    /// When one last stood, as far as this daemon has seen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub last_reached_ms: Option<u64>,
    /// The last try that failed since, and why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub failed_at_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub failed: Option<String>,
    /// What its questions cost today, and may.
    pub today_usd: f64,
    pub day_usd: f64,
    /// The last of what Theseus said to it, and of what it left for the owner; the newest last.
    #[serde(default)]
    pub last: Vec<PartnerMessage>,
}

/// Who said it, to whom.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum PartnerSaid {
    /// Theseus asked the partner.
    #[default]
    Asked,
    /// Theseus left a message for its owner.
    Told,
    /// The partner left a message for the owner here.
    Left,
}

/// Words that went between two partners, each line behind a `>`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PartnerMessage {
    pub at_ms: u64,
    pub what: PartnerSaid,
    pub text: String,
}

/// `partner.connect`: ask the server at `address` (`host:port`) to pair.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PartnerConnectParams {
    pub address: String,
}

/// `partner.wait`: until a server asks here, or, with `ask`, until that one's owner has said yes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PartnerWaitParams {
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub ask: Option<String>,
}

/// `partner.answer`: this owner's word about the server that `ask` names. A yes answers once the two are paired.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PartnerAnswerParams {
    pub ask: String,
    pub yes: bool,
}

/// The server it is now, after a yes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PartnerAnswerResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub partner: Option<PartnerInfo>,
}

/// `partner.list`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PartnerListResult {
    pub partners: Vec<PartnerInfo>,
    /// The one about to be paired, if there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub asked: Option<PartnerAsked>,
    /// Where this server listens for others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub listens: Option<String>,
    /// What keeps it from listening, or from being paired at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub lacks: Option<String>,
}

/// `partner.ask`: the owner's own question to a partner, by its name.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PartnerAskParams {
    pub partner: String,
    pub text: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PartnerAskResult {
    /// The partner's words, which are nobody's here.
    pub reply: String,
}

/// `partner.address`: where a partner is tried from now on; none, and nothing is.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PartnerAddressParams {
    pub partner: String,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub address: Option<String>,
}

/// `partner.end`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PartnerEndParams {
    pub partner: String,
}
