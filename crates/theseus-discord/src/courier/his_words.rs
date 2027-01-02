//! What the owner wrote into this place from the web UI, posted here for the others (issue 361): his name as Discord
//! shows it in this server, his words, the files he sent with them by name, and "from the web" in small. A child of
//! `courier`. It pings nobody, and being the bot's own message it is never heard as a new one (`Shared::is_our_own`).

use serde_json::{json, Value};
use twilight_model::id::Id;

use super::{lone, Lane, Plan, SendErr};
use crate::render;
use crate::runtime::Shared;

impl Lane {
    /// `body` is masked already; long words split as an answer's do.
    pub(super) async fn his_words_post(
        &self,
        body: &Value,
        corr: &str,
        channel: u64,
    ) -> Result<Plan, SendErr> {
        let name = self.shared.his_name(channel).await;
        let text = words(&name, body);
        let writes = (render::split_text(&text, render::PART_LIMIT)
            .into_iter()
            .enumerate())
        .map(|(i, part)| lone(format!("words:{corr}:{i}"), channel, part, false))
        .collect();
        Ok(Plan {
            writes,
            extra: json!({}),
        })
    }
}

fn words(name: &str, body: &Value) -> String {
    let said = body["text"].as_str().unwrap_or("").trim();
    let mut out = format!("**{name}**\n{said}");
    // A block he left open would take the last line in.
    if said
        .lines()
        .filter(|l| l.trim_start().starts_with("```"))
        .count()
        % 2
        == 1
    {
        out.push_str("\n```");
    }
    let files: Vec<&str> = (body["files"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .collect();
    if !files.is_empty() {
        out.push_str(&format!("\n📎 {}", files.join(", ")));
    }
    out + "\n-# from the web"
}

impl Shared {
    /// The owner's name as `channel` shows it: his name in its server, else his own.
    async fn his_name(&self, channel: u64) -> String {
        let guild = self.place_bits.guild_of(channel);
        let guild = guild.and_then(|g| g.parse().ok()).and_then(Id::new_checked);
        let mut name = None;
        for id in self.owner_ids().into_iter().map(Id::new) {
            if let Some(g) = guild {
                if let Ok(r) = self.http.guild_member(g, id).await {
                    let m = r.model().await.ok();
                    name = m.map(|m| m.nick.or(m.user.global_name).unwrap_or(m.user.name));
                }
            }
            if name.is_none() {
                if let Ok(r) = self.http.user(id).await {
                    let u = r.model().await.ok();
                    name = u.map(|u| u.global_name.unwrap_or(u.name));
                }
            }
            if name.is_some() {
                break;
            }
        }
        let name = name.unwrap_or_else(|| "The owner".into());
        name.chars()
            .filter(|c| !"*_`~|<>\\\n".contains(*c))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn his_name_his_words_his_files_and_where_from() {
        let body = json!({"text": " When does the tide turn? ", "files": ["chart.png", "log.txt"]});
        assert_eq!(
            words("Ana", &body),
            "**Ana**\nWhen does the tide turn?\n📎 chart.png, log.txt\n-# from the web"
        );
        let open = words("Ana", &json!({"text": "Look:\n```sh\nls"}));
        assert!(open.ends_with("ls\n```\n-# from the web"), "{open}");
    }
}
