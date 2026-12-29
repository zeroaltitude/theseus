//! `GET /channels/<id>/messages`: a channel's messages, the newest first, by
//! `limit` and `before`, as Discord lists them, and how it writes their time.

use std::net::TcpStream;

use serde_json::{json, Value};

use super::{message_json, reply, seen, FakeDiscord, Msg};

impl FakeDiscord {
    /// `GET /channels/<c>/messages`: the channel's newest messages, newest first:
    /// `limit` of them (50, at most 100), those before `before` (`after` and
    /// `around` are not honoured).
    pub(super) fn messages_list(
        &self,
        stream: TcpStream,
        route: &str,
        channel: &str,
        full: &str,
    ) -> std::io::Result<()> {
        let asked = |k: &str| {
            let q = full.split_once('?')?.1;
            let v = q
                .split('&')
                .find_map(|p| p.strip_prefix(k)?.strip_prefix('='))?;
            v.parse::<u64>().ok()
        };
        let limit = asked("limit").unwrap_or(50).min(100) as usize;
        let before = asked("before").unwrap_or(u64::MAX);
        let old = |m: &Msg| m.id.parse::<u64>().is_ok_and(|i| i < before);
        if self.state.lock().unwrap().fail_message_lists {
            self.record(seen("GET", route, "failed"));
            return reply(
                stream,
                503,
                &json!({"message": "Service Unavailable (fake)", "code": 0}),
            );
        }
        if self.state.lock().unwrap().refuse_message_lists {
            self.record(seen("GET", route, "refused"));
            return reply(
                stream,
                403,
                &json!({"message": "Missing Access", "code": 50001}),
            );
        }
        self.record(seen("GET", route, "read"));
        let items: Vec<Value> = self
            .state
            .lock()
            .unwrap()
            .messages
            .iter()
            .rev()
            .filter(|m| m.channel == channel && old(m))
            .take(limit)
            .map(message_json)
            .collect();
        reply(stream, 200, &Value::Array(items))
    }
}

/// `ms` since 1970 as Discord writes a message's time.
pub(super) fn written_at(ms: u64) -> String {
    let (secs, days) = (ms / 1000, (ms / 86_400_000) as i64);
    // The civil date of a day count (Howard Hinnant's `civil_from_days`).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, (mp + 2) % 12 + 1);
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}000+00:00",
        secs / 3600 % 24,
        secs / 60 % 60,
        secs % 60,
        ms % 1000
    )
}

#[test]
fn a_messages_time_is_written_as_discord_writes_it() {
    assert_eq!(written_at(0), "1970-01-01T00:00:00.000000+00:00");
    assert_eq!(
        written_at(1_798_545_605_042),
        "2026-12-29T12:00:05.042000+00:00"
    );
    assert_eq!(
        written_at(1_709_164_800_000),
        "2024-02-29T00:00:00.000000+00:00"
    );
}
