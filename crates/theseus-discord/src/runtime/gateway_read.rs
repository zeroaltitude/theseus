//! The words for a gateway read that failed (out of runtime.rs, which is at its line ceiling).

/// What a failed gateway read is recorded as: its kind in fixed words, never the event. The library's
/// own text for a deserializing failure is `event=<the whole raw JSON>`, and its source's message (serde's)
/// can quote a fragment of it; an interaction event can carry a typed secret (the keep form's value), and
/// this text goes to a log line, a durable `discord.error` row and health's `last_error`. So nothing derived
/// from the payload is recorded: not a fragment, not its length.
pub(super) fn receive_words(e: &twilight_gateway::error::ReceiveMessageError) -> &'static str {
    use twilight_gateway::error::ReceiveMessageErrorType as Kind;
    match e.kind() {
        Kind::Deserializing { .. } => {
            "a gateway event could not be read (its content is not recorded)"
        }
        Kind::Reconnect => "failed to reconnect to the gateway",
        _ => "the gateway could not be read (the reason is not recorded)",
    }
}
