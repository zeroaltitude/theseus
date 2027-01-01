//! Forms: one sent in, from a command or from a card, and the answers to an interaction that Discord refuses.

use super::*;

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

impl FakeDiscord {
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

    /// Why an answer to an interaction is refused, if it is: its status and body, with the
    /// answer kept under a kind of its own, which a person never sees.
    pub(super) fn refuse_answer(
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
}
