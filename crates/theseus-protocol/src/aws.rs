//! AWS's wire types beyond an account's health line (AWS design §3.7, §5's
//! C2): the budget and GuardDuty as their reads after serving found them,
//! the durability tender's line (step 15), `aws.bootstrap`'s plan, and
//! `aws.confirm_alerts`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// An account's monthly budget (`theseus-monthly`), from `DescribeBudget`,
/// which is free, read every six hours after serving. Amounts in cents.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AwsBudgetStatus {
    pub limit_cents: u64,
    pub actual_cents: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub forecast_cents: Option<u64>,
    pub read_at_unix_ms: u64,
}

/// The durability tender (AWS step 15): the store shipped off the machine,
/// WAL segments and blobs to the foundation's bucket and index rows to its
/// table. `oldest_unshipped_unix_ms` is the recovery point's exposure (spec
/// §6, the 5 to 60 s target): the commit time of the oldest record not yet
/// shipped, none when everything is; `lag_ms` is its age as health was asked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AwsDurabilityStatus {
    /// `waiting` (for serving, the account's check, or the WAL's sync of a
    /// frame written: only synced frames ship), `shipping`,
    /// `caught_up`, `failing` (it retries; `error` says why), or `stopped`
    /// (it cannot go on; `error` says why).
    pub state: String,
    /// Where it ships: `s3://<bucket>/<prefix>`, and the table.
    pub bucket: String,
    pub prefix: String,
    pub table: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub oldest_unshipped_unix_ms: Option<u64>,
    pub lag_ms: u64,
    /// The last position shipped, and when.
    pub shipped_to_position: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub last_shipped_unix_ms: Option<u64>,
    /// Since the daemon started: sealed segments, tails of the open one,
    /// blobs, index rows, and the bytes of them all.
    pub segments: u64,
    pub tails: u64,
    pub blobs: u64,
    pub rows: u64,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub error: Option<String>,
    /// The settings beside the store: when the newest copy of them was made
    /// (none before the first), how many files, and what is not in it, a
    /// line each: a setting whose value was left out, or a file, and why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub settings_unix_ms: Option<u64>,
    #[serde(default)]
    pub settings_files: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings_left_out: Vec<String>,
}

/// GuardDuty's usage over its last 30 days (`GetUsageStatistics`, free),
/// read weekly after serving. Health warns past `warn_cents`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AwsGuardDutyStatus {
    pub cents_30_days: u64,
    pub warn_cents: u64,
    pub read_at_unix_ms: u64,
}

/// `aws.bootstrap`'s params: the plan of an account's foundation, posture,
/// and relay stacks, read-only; or, with `apply`, that plan carried out, if
/// its digest is still `apply`'s.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AwsBootstrapParams {
    /// The account, when several are bound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub account: Option<String>,
    /// The operator's address on the alerts topic; for a new foundation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub alert_email: Option<String>,
    /// The trail's encryption: `aws-managed` (SSE-S3, the default) or
    /// `customer` (its own KMS key, about $1 a month).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub trail_key: Option<String>,
    /// Apply the plan whose digest this is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub apply: Option<String>,
}

/// One stack of the bootstrap's plan.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AwsBootstrapStack {
    pub stack: String,
    pub region: String,
    /// `create`, `update`, or `none` (it is as planned).
    pub action: String,
    /// Each resource a create makes, as `LogicalId (AWS::Type)`.
    pub resources: Vec<String>,
    /// What an update changes: the template, a parameter, a tag.
    pub changes: Vec<String>,
    pub parameters: BTreeMap<String, String>,
    /// What the apply sets on the stack besides a change set: `stack policy`,
    /// `termination protection`. A create gets both; an existing stack, what
    /// it lacks, as when a run stopped before setting them.
    #[serde(default)]
    pub sets: Vec<String>,
    /// The stack policy the apply sets: its file's, naming only the resources
    /// the stack makes under these parameters. The digest covers it.
    #[serde(default)]
    pub policy: String,
}

/// `aws.bootstrap`'s result: the plan, and whether it was applied.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AwsBootstrapResult {
    pub account: String,
    pub region: String,
    pub stacks: Vec<AwsBootstrapStack>,
    /// What the read-only checks found that the operator should know.
    pub warnings: Vec<String>,
    /// The plan's digest, which `apply` names.
    pub digest: String,
    /// Some stack is created or changed, or gets a policy or termination
    /// protection it lacks.
    pub changes: bool,
    pub applied: bool,
    /// What the operator does next.
    pub next: Vec<String>,
}

/// What a refused `aws.bootstrap` needs first, in the error's `needs`: an account in the settings.
pub const NEEDS_ACCOUNT: &str = "account";

impl AwsBootstrapResult {
    /// It as every setup's plan (issue 168), named by its digest. Nothing of it is an agent's to do: it is the person's account
    /// and their money. `with` is what the command was given, as it is typed again.
    pub fn plan(&self, with: &str) -> crate::setup::Plan {
        use crate::setup::{Plan, State, Step};
        let bound = format!(
            "AWS account {} in {} is in the settings",
            self.account, self.region
        );
        let mut steps = vec![Step::new("account", bound, State::Done)];
        let what = |s: &AwsBootstrapStack| match s.action.as_str() {
            "create" => format!(
                "create {} ({} resources, {})",
                s.stack,
                s.resources.len(),
                s.region
            ),
            "none" => format!("set what {} lacks: {}", s.stack, s.sets.join(", ")),
            _ => format!("change {} ({})", s.stack, s.region),
        };
        let all: Vec<String> = (self.stacks.iter())
            .filter(|s| s.action != "none" || !s.sets.is_empty())
            .map(what)
            .collect();
        steps.push(match self.changes {
            false => Step::new("stacks", "its stacks are as this build has them", State::Done),
            true => Step::yours(
                "stacks",
                all.join("; "),
                &format!(
                    "This writes Theseus's own stacks into your AWS account {}: {}. They cost about ten cents a month while nothing \
                     runs. `theseus aws bootstrap` shows every resource before it asks you.",
                    self.account,
                    all.join("; ")
                ),
                &format!("theseus aws bootstrap --apply {}{with}", self.digest),
                "`theseus aws bootstrap --plan --json` has `stacks` as done",
            ),
        });
        Plan::new("theseus aws bootstrap", &self.digest, steps)
    }

    /// The plan where the settings name no account: that comes first, and is the person's own.
    pub fn no_account() -> crate::setup::Plan {
        use crate::setup::{Plan, State, Step};
        let step = Step {
            say: Some(
                "Theseus works only in an AWS account you put into its settings: the account's number and the names of its two \
                 keys, never the keys themselves. `theseusd example-config` shows the lines, under [aws.accounts.<id>]. Then \
                 Theseus has to be started again."
                    .into(),
            ),
            check: Some("`theseus aws bootstrap --plan --json` has `account` as done".into()),
            ..Step::new("account", "no AWS account is in Theseus's settings", State::Yours)
        };
        Plan::new("theseus aws bootstrap", "none", vec![step])
    }
}

/// `aws.confirm_alerts`'s params (theseus-9p40): the token from SNS's
/// confirmation email, which the core confirms with
/// `AuthenticateOnUnsubscribe`. A secret: never printed, logged, or kept.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AwsConfirmAlertsParams {
    /// The account, when several are bound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub account: Option<String>,
    /// The token, or the whole confirmation link (copied, never opened).
    pub token: String,
    /// The presser, as the Discord binding read it off the owner's own press
    /// (issue 59): judged as every press is. None from the CLI.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<crate::DiscordOrigin>,
}

impl std::fmt::Debug for AwsConfirmAlertsParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AwsConfirmAlertsParams")
            .field("account", &self.account)
            .field("token", &"<withheld>")
            .field("author", &self.author)
            .field("discord", &self.discord)
            .finish()
    }
}

/// `aws.confirm_alerts`'s result: the subscription, as SNS read it back.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AwsConfirmAlertsResult {
    pub account: String,
    /// The alerts topic's ARN.
    pub topic: String,
    /// The subscription's ARN.
    pub subscription: String,
    /// SNS's `ConfirmationWasAuthenticated`: only the account can
    /// unsubscribe it.
    pub authenticated: bool,
    /// SNS's `PendingConfirmation`.
    pub pending: bool,
    /// The subscribed address, its local part masked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub endpoint: Option<String>,
    /// The confirmation's request id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub request_id: Option<String>,
}

/// An account's hands (AWS design §3.3, "Watching a hundred hands"; step 40
/// part 2): the hands running by backend, the oldest, what they hold
/// reserved, the hour's meter against its line, and the TTL reaper's
/// failures read off the completion queue. Amounts in micro-dollars.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AwsHandsStatus {
    /// The groups whose call has not settled.
    pub groups_open: u32,
    pub running_lambda: u32,
    pub running_fargate: u32,
    /// When the oldest running hand was launched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub oldest_unix_ms: Option<u64>,
    /// What the running hands hold reserved against their sessions' budgets.
    pub reserved_micros: u64,
    /// The hour's meter: what the AWS actions dispatched this hour reserve
    /// (those still running) and spent (those settled).
    pub hour_micros: u64,
    /// The hour's line (`hourly_alert_usd`): past it, one alert that hour.
    pub hour_line_micros: u64,
    /// The start of the hour whose alert fired, when this hour's has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub alerted_hour_unix_ms: Option<u64>,
    /// Runaway mode (theseus-ext.12), while it holds: until when, and in
    /// words. New AWS actions that reserve are refused until then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub runaway_until_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub runaway: Option<String>,
    /// The reaper's failure records taken off the queue since the start, and
    /// the last one's words.
    pub reaper_failures: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub reaper_last_failure: Option<String>,
    /// When this was read.
    pub read_at_unix_ms: u64,
}
