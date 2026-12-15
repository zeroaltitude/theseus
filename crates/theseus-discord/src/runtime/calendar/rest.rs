//! Discord's scheduled-events routes, as the bot (theseus-4zc4d). Plain
//! requests: the calendar needs four routes and no gateway state, and the same
//! writer answers the stand-in (`[discord] rest_proxy`) in tests.

use std::time::Duration;

use serde_json::Value;

/// The longest rate-limit wait a request sits out; past it, the pass ends
/// and the next one tries again.
const RETRY_MAX: Duration = Duration::from_secs(30);

/// A refused or failed request.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Fail {
    /// The HTTP status; 0 when no answer came.
    pub status: u16,
    /// Discord's error code, 0 when it gave none.
    pub code: i64,
    pub why: String,
    /// The fields Discord named in its `errors` object (a 400's, code 50035),
    /// each as its path and Discord's code for it
    /// (`entity_metadata.location`, `BASE_TYPE_MAX_LENGTH`). Only the names a
    /// scheduled event has and codes of Discord's known families are kept,
    /// any other as `field` or `other`; never a message, which may quote what
    /// was sent.
    pub fields: Vec<(String, String)>,
}

/// At most this many fields are kept from one answer.
const FIELDS_MAX: usize = 4;

/// The fields of a scheduled event a refusal may name; any other is `field`.
const FIELD_NAMES: &[&str] = &[
    "name",
    "description",
    "scheduled_start_time",
    "scheduled_end_time",
    "entity_metadata",
    "location",
    "entity_type",
    "privacy_level",
    "status",
    "channel_id",
    "image",
    "recurrence_rule",
];

/// The families of Discord's validation codes (`BASE_TYPE_MAX_LENGTH`,
/// `GUILD_SCHEDULED_EVENT_SCHEDULE_PAST`); a code of none of them is `other`.
const CODE_FAMILIES: &[&str] = &[
    "BASE_TYPE_",
    "GUILD_SCHEDULED_EVENT_",
    "DATE_TIME_",
    "NUMBER_TYPE_",
    "STRING_TYPE_",
    "ENUM_TYPE_",
    "MODEL_TYPE_",
    "LIST_ITEM_",
    "DICT_TYPE_",
    "URL_TYPE_",
];

/// The fields an `errors` object names, each with its first code: the paths
/// to its `_errors` lists. A step of a path is kept when it is a field a
/// scheduled event has, or an index; a code when it is of a family Discord
/// uses. Anything else is said as `field` or `other`, so nothing Discord
/// echoes back reaches a log.
fn fields_of(errors: &Value) -> Vec<(String, String)> {
    fn step(s: &str) -> String {
        let index = !s.is_empty() && s.len() <= 4 && s.bytes().all(|b| b.is_ascii_digit());
        if index || FIELD_NAMES.contains(&s) {
            s.to_string()
        } else {
            "field".to_string()
        }
    }
    fn code(c: &str) -> String {
        let shaped = c.len() <= 60
            && c.bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
        if shaped && CODE_FAMILIES.iter().any(|f| c.starts_with(f)) {
            c.to_string()
        } else {
            "other".to_string()
        }
    }
    fn walk(v: &Value, path: &mut Vec<String>, out: &mut Vec<(String, String)>) {
        let Value::Object(m) = v else { return };
        for (k, x) in m {
            if out.len() >= FIELDS_MAX {
                return;
            }
            if k == "_errors" {
                let at = if path.is_empty() {
                    "(body)".to_string()
                } else {
                    path.join(".")
                };
                let c = x[0]["code"].as_str().map_or_else(|| "other".into(), code);
                out.push((at, c));
                continue;
            }
            path.push(step(k));
            walk(x, path, out);
            path.pop();
        }
    }
    let mut out = Vec::new();
    walk(errors, &mut Vec::new(), &mut out);
    out
}

/// Discord's message, said in our own words by its code: its own text may
/// quote what was sent, so it is never kept.
fn message_of(status: u16, code: i64) -> String {
    match code {
        50035 => "Invalid Form Body",
        50013 => "Missing Permissions",
        50001 => "Missing Access",
        30038 => "the guild holds as many events as it may",
        10070 => "Unknown Guild Scheduled Event",
        10004 => "Unknown Guild",
        180_000 => "the event is finished and can no longer be changed",
        _ if status == 429 => "rate limited",
        _ => "no reason kept",
    }
    .to_string()
}

impl Fail {
    /// The bot may not manage events here.
    pub(super) fn forbidden(&self) -> bool {
        self.status == 403
    }

    /// The guild holds as many events as it may (30038).
    pub(super) fn full(&self) -> bool {
        self.code == 30038
    }

    /// The event is not there (any more).
    pub(super) fn gone(&self) -> bool {
        self.status == 404
    }

    /// Worth trying again at the next pass, and nothing to tell: Discord is
    /// down, slow, or rate limiting.
    pub(super) fn transient(&self) -> bool {
        self.status == 0 || self.status == 429 || self.status >= 500
    }

    /// Discord refused this one write for what it asked (a 400 and the
    /// like): the item is skipped, and the pass goes on. Not a 401 or a 403
    /// (the bot may not act), a 404 (gone), a rate limit, a full guild, or no
    /// answer, each of which says something of every write.
    pub(super) fn item(&self) -> bool {
        (400..500).contains(&self.status)
            && !matches!(self.status, 401 | 403 | 404 | 429)
            && !self.full()
    }

    /// The fields Discord named, as a log says them: `scheduled_end_time
    /// (GUILD_SCHEDULED_EVENT_SCHEDULE_PAST)`; empty when it named none.
    pub(super) fn named(&self) -> String {
        self.fields
            .iter()
            .map(|(f, c)| format!("{f} ({c})"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.status == 0 {
            write!(f, "{}", self.why)
        } else {
            write!(
                f,
                "Discord answered {} ({}): {}",
                self.status, self.code, self.why
            )?;
            if !self.fields.is_empty() {
                write!(f, "; it named {}", self.named())?;
            }
            Ok(())
        }
    }
}

pub(super) struct Rest {
    http: reqwest::Client,
    base: String,
    token: String,
    /// Asked before every create or edit, a retry's too: the guild is still
    /// one the bindings file trusts.
    trusted: Option<super::Trusted>,
}

impl Rest {
    /// None until the bot's token resolves (it has, by Ready).
    pub(super) fn of(core: &theseus_core::Core) -> Option<Self> {
        use theseus_core::secrets::SecretState;
        let cfg = &core.cfg.discord;
        let token = match core.secrets.subscribe().borrow().get(&cfg.token_secret) {
            Some(SecretState::Ready(t)) => t.expose().to_string(),
            _ => return None,
        };
        let base = match cfg.rest_proxy.as_deref().filter(|p| !p.is_empty()) {
            Some(p) => format!("http://{p}/api/v10"),
            None => "https://discord.com/api/v10".to_string(),
        };
        Some(Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .build()
                .ok()?,
            base,
            token,
            trusted: None,
        })
    }

    /// This, asking `trusted` before every create or edit it sends.
    pub(super) fn guarded(mut self, trusted: super::Trusted) -> Self {
        self.trusted = Some(trusted);
        self
    }

    /// One request, sent again after Discord's `retry_after` when it rate
    /// limits it (twice at most, and only for a wait of [`RETRY_MAX`] or
    /// less): a pass that makes a week of events keeps to Discord's pace.
    async fn call(
        &self,
        method: reqwest::Method,
        guild: u64,
        id: Option<&str>,
        body: Option<&Value>,
    ) -> Result<Value, Fail> {
        let mut tries = 0;
        loop {
            let writes = matches!(method, reqwest::Method::POST | reqwest::Method::PATCH);
            if writes && self.trusted.as_ref().is_some_and(|t| !t()) {
                return Err(Fail {
                    why: "the guild is no longer trusted".into(),
                    ..Fail::default()
                });
            }
            match self.once(method.clone(), guild, id, body).await {
                Err((f, Some(wait))) if f.status == 429 && tries < 2 && wait <= RETRY_MAX => {
                    tries += 1;
                    tokio::time::sleep(wait).await;
                }
                Err((f, _)) => return Err(f),
                Ok(v) => return Ok(v),
            }
        }
    }

    async fn once(
        &self,
        method: reqwest::Method,
        guild: u64,
        id: Option<&str>,
        body: Option<&Value>,
    ) -> Result<Value, (Fail, Option<Duration>)> {
        let tail = id.map(|i| format!("/{i}")).unwrap_or_default();
        let url = format!("{}/guilds/{guild}/scheduled-events{tail}", self.base);
        let mut auth = reqwest::header::HeaderValue::from_str(&format!("Bot {}", self.token))
            .map_err(|_| {
                let f = Fail {
                    why: "the token is not a header".into(),
                    ..Fail::default()
                };
                (f, None)
            })?;
        auth.set_sensitive(true);
        let mut req = self
            .http
            .request(method, url)
            .header(reqwest::header::AUTHORIZATION, auth);
        if let Some(b) = body {
            req = req.json(b);
        }
        let r = req.send().await.map_err(|e| {
            let f = Fail {
                why: e.without_url().to_string(),
                ..Fail::default()
            };
            (f, None)
        })?;
        let status = r.status().as_u16();
        let text = r.text().await.unwrap_or_default();
        let json: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if (200..300).contains(&status) {
            return Ok(json);
        }
        let wait = json["retry_after"]
            .as_f64()
            .filter(|w| w.is_finite() && *w >= 0.0)
            .map(|w| Duration::from_secs_f64(w.max(0.05)));
        let f = Fail {
            status,
            code: json["code"].as_i64().unwrap_or(0),
            why: message_of(status, json["code"].as_i64().unwrap_or(0)),
            fields: fields_of(&json["errors"]),
        };
        Err((f, wait))
    }

    /// The guild's scheduled events.
    pub(super) async fn list(&self, guild: u64) -> Result<Vec<Value>, Fail> {
        let v = self.call(reqwest::Method::GET, guild, None, None).await?;
        Ok(v.as_array().cloned().unwrap_or_default())
    }

    pub(super) async fn create(&self, guild: u64, body: &Value) -> Result<Value, Fail> {
        self.call(reqwest::Method::POST, guild, None, Some(body))
            .await
    }

    pub(super) async fn edit(&self, guild: u64, id: &str, body: &Value) -> Result<Value, Fail> {
        self.call(reqwest::Method::PATCH, guild, Some(id), Some(body))
            .await
    }

    pub(super) async fn delete(&self, guild: u64, id: &str) -> Result<(), Fail> {
        self.call(reqwest::Method::DELETE, guild, Some(id), None)
            .await
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_fields_discord_names_are_kept_by_name_and_code_and_nothing_it_echoes() {
        let errors = json!({
            "scheduled_end_time": {"_errors": [{"code": "GUILD_SCHEDULED_EVENT_SCHEDULE_PAST",
                "message": "Cannot schedule event in the past."}]},
            "entity_metadata": {"location": {"_errors": [{"code": "BASE_TYPE_MAX_LENGTH",
                "message": "Must be 100 or fewer in length: Cafe Rosa"}]}},
        });
        let mut got = fields_of(&errors);
        got.sort();
        assert_eq!(
            got,
            [
                (
                    "entity_metadata.location".to_string(),
                    "BASE_TYPE_MAX_LENGTH".to_string()
                ),
                (
                    "scheduled_end_time".to_string(),
                    "GUILD_SCHEDULED_EVENT_SCHEDULE_PAST".to_string()
                ),
            ]
        );
        // A field or a code Discord might echo back is not kept as it came.
        let odd = json!({"CafeRosa": {"_errors": [{"code": "DINNER_WITH_ANA", "message": "Dinner"}]},
            "location": {"ana@example.test": {"_errors": [{"code": "BASE_TYPE_ana@example.test"}]}}});
        let mut got_odd = fields_of(&odd);
        got_odd.sort();
        assert_eq!(
            got_odd,
            [
                ("field".to_string(), "other".to_string()),
                ("location.field".to_string(), "other".to_string())
            ]
        );
        assert!(fields_of(&json!(null)).is_empty());
        let f = Fail {
            status: 400,
            code: 50035,
            why: message_of(400, 50035),
            fields: got,
        };
        let shown = f.to_string();
        assert!(!shown.contains("Cafe"), "{shown}");
        // Discord's own words are never kept: ours, by its code.
        assert_eq!(message_of(400, 99_999), "no reason kept");
        assert_eq!(message_of(429, 0), "rate limited");
        assert!(shown.ends_with(
            "it named entity_metadata.location (BASE_TYPE_MAX_LENGTH), \
             scheduled_end_time (GUILD_SCHEDULED_EVENT_SCHEDULE_PAST)"
        ));
    }

    #[test]
    fn one_items_refusal_is_told_from_one_that_stops_the_pass() {
        let at = |status: u16, code: i64| Fail {
            status,
            code,
            ..Fail::default()
        };
        assert!(at(400, 50035).item());
        assert!(at(400, 180_000).item(), "a finished event");
        assert!(at(413, 0).item());
        for whole in [
            at(400, 30038),
            at(401, 0),
            at(403, 50013),
            at(404, 10070),
            at(429, 0),
            at(500, 0),
            at(0, 0),
        ] {
            assert!(!whole.item(), "{whole:?}");
        }
    }
}
