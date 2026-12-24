//! Data-plane reads are outside text (AWS design §3.9, T1; C3 = 14c): an
//! object's body read as text, log lines, and CloudTrail's events (whose
//! user agents and parameters a caller sets) bring words into the context
//! that Theseus did not write. Their results carry the marker a fetched
//! page's does (`crate::external`, which says what it does). Control-plane reads
//! (Describe, List) are not marked (§6, question 4), nor is an object
//! written to a file, whose bytes never reach the context.

use serde_json::Value;
use theseus_tools::External;

/// The marker for a data-plane read of `url`: `s3://bucket/key`,
/// `logs:<region>:<group>`, or `cloudtrail:<region>:LookupEvents`.
pub fn marker(url: &str) -> External {
    External { url: url.into() }
}

/// The operations whose answer is words others wrote, and the member that holds them: what the typed reads mark, for the
/// same operations made by `aws.call`.
const DATA_PLANE: &[(&str, &str, &str)] = &[
    ("logs", "FilterLogEvents", "events"),
    ("logs", "GetLogEvents", "events"),
    ("logs", "GetQueryResults", "results"),
    ("logs", "GetLogRecord", "logRecord"),
    ("s3", "GetObject", "Body"),
    ("sqs", "ReceiveMessage", "Messages"),
    ("cloudtrail", "LookupEvents", "Events"),
];

/// The marker of an `aws.call`'s result: its operation is one of those, and it brought something.
pub fn of_call(service: &str, operation: &str, body: &Value) -> Option<External> {
    let member = (DATA_PLANE.iter())
        .find(|(s, o, _)| *s == service && *o == operation)
        .map(|(_, _, m)| &body[*m])?;
    let empty = match member {
        Value::Null => true,
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        Value::String(s) => s.is_empty(),
        _ => false,
    };
    (!empty).then(|| marker(&format!("{service}:{operation}")))
}
