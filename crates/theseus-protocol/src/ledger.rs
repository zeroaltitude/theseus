//! The ledger's kinds (theseus-j6qn, C2): every kind a row is written
//! under, by the kernel, the core, a binding, or a tool beside the daemon,
//! as one registry. A writer names a variant, so a test lists every kind,
//! and a misspelt kind fails the build instead of starting a new one.
//!
//! A row's `kind` stays a string on the wire (`LedgerEntry::kind`) and in
//! the store, so a row of a kind this build does not know (an older build's,
//! a newer one's) still reads, and a query names a kind by its string. A
//! kind renamed after rows were stored under its old name is in
//! `LedgerKind::RENAMED`, and a query for either name reads both.

macro_rules! ledger_kinds {
    ($($variant:ident = $name:literal,)*) => {
        /// A ledger row's kind.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum LedgerKind {
            $($variant,)*
        }

        impl LedgerKind {
            /// Every kind, in the registry's order.
            pub const ALL: &[LedgerKind] = &[$(LedgerKind::$variant,)*];

            /// Its name, as rows are written under it.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(LedgerKind::$variant => $name,)*
                }
            }

            /// The kind a name is, if this build writes it. An old name
            /// (`RENAMED`) is the kind it became.
            pub fn parse(name: &str) -> Option<LedgerKind> {
                let name = Self::RENAMED
                    .iter()
                    .find(|(_, before)| *before == name)
                    .map_or(name, |(now, _)| now.as_str());
                match name {
                    $($name => Some(LedgerKind::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

ledger_kinds! {
    ActionAuthorized = "action.authorized",
    ActionCancel = "action.cancel",
    ActionCancelUncertain = "action.cancel_uncertain",
    ActionCancelUnsupported = "action.cancel_unsupported",
    ActionCancelVerified = "action.cancel_verified",
    ActionCancelled = "action.cancelled",
    ActionConfirmAnswered = "action.confirm_answered",
    ActionConfirmed = "action.confirmed",
    ActionDeclined = "action.declined",
    ActionDispatched = "action.dispatched",
    ActionExpired = "action.expired",
    ActionFailed = "action.failed",
    ActionOutcomeUnknown = "action.outcome_unknown",
    ActionPlanned = "action.planned",
    ActionResolved = "action.resolved",
    ActionSucceeded = "action.succeeded",
    ApprovalRefused = "approval.refused",
    AwsBudgetReconciled = "aws.budget.reconciled",
    AwsMonthWarning = "aws.month_warning",
    AwsMonthStopped = "aws.month_stopped",
    AwsCalled = "aws.called",
    AwsHandsLaunched = "aws.hands.launched",
    AwsHandsSettled = "aws.hands.settled",
    AwsHourAlert = "aws.hour.alert",
    AwsReaperFailed = "aws.reaper.failed",
    AwsRunaway = "aws.runaway",
    AwsSessionMinted = "aws.session.minted",
    AwsTrailChecked = "aws.trail.checked",
    BudgetAsked = "budget.asked",
    BudgetCarved = "budget.carved",
    BudgetLimitChanged = "budget.limit_changed",
    BudgetOverLimit = "budget.over_limit",
    BudgetReached = "budget.reached",
    BudgetReopened = "budget.reopened",
    BudgetReset = "budget.reset",
    CardAnswered = "card.answered",
    CardObserved = "card.observed",
    CardProposed = "card.proposed",
    CompletionDuplicate = "completion.duplicate",
    CompletionLateAfterCancel = "completion.late_after_cancel",
    CompletionQuarantined = "completion.quarantined",
    ConfigChanged = "config.changed",
    ConfigDeclined = "config.declined",
    ConfigHeld = "config.held",
    ConfigInvalid = "config.invalid",
    ConfigRolledBack = "config.rolled_back",
    ConfigUndone = "config.undone",
    ConfigUnreachable = "config.unreachable",
    ContentJudged = "content.judged",
    ContentRemoved = "content.removed",
    ContentUnjudged = "content.unjudged",
    ContextCompiled = "context.compiled",
    ContextTurn = "context.turn",
    ContextDetoured = "context.detoured",
    ContextCleared = "context.cleared",
    ContextFileMissing = "context.file_missing",
    ContextOverflow = "context.overflow",
    ContextOverage = "context.overage",
    ContextRecompiled = "context.recompiled",
    ContextUnadmitted = "context.unadmitted",
    DefconAcked = "defcon.acked",
    DefconDecayed = "defcon.decayed",
    DefconLocked = "defcon.locked",
    DefconRaised = "defcon.raised",
    DefconRead = "defcon.read",
    DiscordBound = "discord.bound",
    DiscordCommand = "discord.command",
    DiscordConfirm = "discord.confirm",
    DiscordDisconnected = "discord.disconnected",
    DiscordError = "discord.error",
    DiscordIgnored = "discord.ignored",
    DiscordLabel = "discord.label",
    DiscordMessageIn = "discord.message.in",
    DiscordMessageOut = "discord.message.out",
    DiscordMissed = "discord.missed",
    DiscordReady = "discord.ready",
    DiscordTighten = "discord.tighten",
    DiskBelowFloor = "disk.below_floor",
    DiskCleared = "disk.cleared",
    DiskLow = "disk.low",
    DiskOk = "disk.ok",
    DriverStarted = "driver.started",
    DurabilityShipped = "durability.shipped",
    ExecutionBlocked = "execution.blocked",
    ExecutionCancelled = "execution.cancelled",
    ExecutionComplete = "execution.complete",
    ExecutionDismissed = "execution.dismissed",
    ExecutionFailed = "execution.failed",
    ExecutionInterrupted = "execution.interrupted",
    ExecutionOpened = "execution.opened",
    ExecutionQueued = "execution.queued",
    ExecutionResultsConsumed = "execution.results_consumed",
    ExecutionRunning = "execution.running",
    ExecutionStopNotTaken = "execution.stop_not_taken",
    ExecutionStopped = "execution.stopped",
    ExecutionStoppedAll = "execution.stopped_all",
    ExecutionWaiting = "execution.waiting",
    ExtendAcked = "extend.acked",
    ExtendDeclined = "extend.declined",
    ExtendHandsLaunched = "extend.hands.launched",
    ExtendHandsRefused = "extend.hands.refused",
    ExtendHandsSettled = "extend.hands.settled",
    ExtendLoaded = "extend.loaded",
    ExtendProposed = "extend.proposed",
    ExtendRevoked = "extend.revoked",
    ExtendTested = "extend.tested",
    FactCorrected = "fact.corrected",
    FactRetracted = "fact.retracted",
    FanOutCue = "fan_out.cue",
    FileRead = "file.read",
    FilesRestored = "files.restored",
    FlowLoaded = "flow.loaded",
    FlowRan = "flow.ran",
    FlowRetired = "flow.retired",
    GlidePosted = "glide.posted",
    HostKeyMismatch = "host.key_mismatch",
    HostReached = "host.reached",
    HostUnreachable = "host.unreachable",
    ImageNotShown = "image.not_shown",
    ImportBatch = "import.batch",
    ImportErased = "import.erased",
    ImportErasing = "import.erasing",
    ImportPeople = "import.people",
    ImportSynced = "import.synced",
    ImportTopics = "import.topics",
    IndexRebuild = "index.rebuild",
    IndexTender = "index.tender",
    InitiativeRated = "initiative.rated",
    InitiativeSpoke = "initiative.spoke",
    JobNotStarted = "job.not_started",
    JobRefused = "job.refused",
    JobStoppedAtLaunch = "job.stopped_at_launch",
    JobStoppedBelowFloor = "job.stopped_below_floor",
    JobWrapperGone = "job.wrapper_gone",
    JobWrapperLost = "job.wrapper_lost",
    JudgeAudit = "judge.audit",
    JudgeBackfill = "judge.backfill",
    JudgeBlockBooked = "judge.block_booked",
    JudgeCall = "judge.call",
    JudgeCircuit = "judge.circuit",
    JudgeLabel = "judge.label",
    JudgeOverLine = "judge.over_line",
    JudgePaused = "judge.paused",
    JudgeProposal = "judge.proposal",
    JudgeReplay = "judge.replay",
    JudgeReport = "judge.report",
    JudgeResumed = "judge.resumed",
    GithubActed = "github.acted",
    GithubGranted = "github.granted",
    // Issue 98: a group's press, a call it covered, a standing grant ended, and a result's line naming the typed acts.
    GroupGranted = "group.granted",
    GroupCovered = "group.covered",
    GrantEnded = "grant.ended",
    TodoNoted = "todo.noted",
    ToolHinted = "tool.hinted",
    GoogleAuthLapsed = "google.auth_lapsed",
    GoogleAuthorized = "google.authorized",
    GoogleCalled = "google.called",
    GoogleRevoked = "google.revoked",
    // This state has an identity, or another one than it had (372): the public half alone.
    IdentitySet = "identity.set",
    PartnerPaired = "partner.paired",
    PartnerEnded = "partner.ended",
    PartnerCall = "partner.call",
    PartnerRefused = "partner.refused",
    JudgeShed = "judge.shed",
    JudgeSpendSuppressed = "judge.spend.suppressed",
    LedgerChainStarted = "ledger.chain_started",
    LedgerHistoryPinned = "ledger.history_pinned",
    LedgerUnverified = "ledger.unverified",
    ListCleared = "list.cleared",
    ListUncleared = "list.uncleared",
    LoopCapReached = "loop.cap_reached",
    LoopEnded = "loop.ended",
    LoopStarted = "loop.started",
    RouteDecided = "route.decided",
    RoutineChanged = "routine.changed",
    RouteCorrected = "route.corrected",
    // A rubric's stored version, and which version a build wires (issue 118; theseus-core's `judge::rubrics`).
    RubricLive = "rubric.live",
    RubricVersion = "rubric.version",
    LspConnected = "lsp.connected",
    LspFailed = "lsp.failed",
    LspTimeout = "lsp.timeout",
    McpExited = "mcp.exited",
    McpFailed = "mcp.failed",
    McpPromptChanged = "mcp.prompt_changed",
    McpReady = "mcp.ready",
    McpServerCall = "mcp_server.call",
    McpServerRefused = "mcp_server.refused",
    McpStarted = "mcp.started",
    McpToolSetAside = "mcp.tool_set_aside",
    McpToolsChanged = "mcp.tools_changed",
    McpToolsWithheld = "mcp.tools_withheld",
    MemoryArm = "memory.arm",
    MemoryCited = "memory.cited",
    MemoryGated = "memory.gated",
    MemoryLabel = "memory.label",
    MemoryLabeled = "memory.labeled",
    MemorySorted = "memory.sorted",
    MemoryRead = "memory.read",
    MemoryUsed = "memory.used",
    OntoFiled = "onto.filed",
    OntoNamed = "onto.named",
    OntologyCategory = "ontology.category",
    OntologyGuidance = "ontology.guidance",
    OntologyKind = "ontology.kind",
    OntologyMembership = "ontology.membership",
    OntologyMerged = "ontology.merged",
    OntologyUndo = "ontology.undo",
    PackEvent = "pack.event",
    PackMode = "pack.mode",
    PackVersion = "pack.version",
    PeopleExtracted = "people.extracted",
    PeopleSwept = "people.swept",
    PersonaChanged = "persona.changed",
    PersonaEngaged = "persona.engaged",
    PersonaImported = "persona.imported",
    PersonaMigrated = "persona.migrated",
    PersonaSoul = "persona.soul",
    OwnFileAccepted = "own_file.accepted",
    OwnFileChanged = "own_file.changed",
    OwnerProofChanged = "owner.proof.changed",
    OwnerProofChecked = "owner.proof.checked",
    OwnerProofLocked = "owner.proof.locked",
    OwnerProofWindowOpened = "owner.proof.window_opened",
    OwnerProofWindowUsed = "owner.proof.window_used",
    PlacePublished = "place.published",
    PlaceViewed = "place.viewed",
    PlaceWarned = "place.warned",
    PolicyTightened = "policy.tightened",
    PolicyUntightened = "policy.untightened",
    PrivacyWarned = "privacy.warned",
    ProfileAsked = "profile.asked",
    ProfileChanged = "profile.changed",
    ProjectChanged = "project.changed",
    ProjectTrust = "project.trust",
    PromiseGuarded = "promise.guarded",
    PromiseKept = "promise.kept",
    PromiseUnkept = "promise.unkept",
    ProviderCall = "provider.call",
    ProviderCut = "provider.cut",
    ProviderEffortRefused = "provider.effort_refused",
    ProviderError = "provider.error",
    ProviderFallback = "provider.fallback",
    ProviderRefusal = "provider.refusal",
    ProviderRefusalRetry = "provider.refusal_retry",
    ProviderRoutedBack = "provider.routed_back",
    PursuitAsked = "pursuit.asked",
    PursuitDriven = "pursuit.driven",
    PursuitEnded = "pursuit.ended",
    PursuitOpened = "pursuit.opened",
    ReaskHeld = "reask.held",
    ReaskPassed = "reask.passed",
    RecallRan = "recall.ran",
    Reconcile = "reconcile",
    RequestRedacted = "request.redacted",
    ResidentPeak = "resident.peak",
    SandboxEgress = "sandbox.egress",
    SandboxEgressRefused = "sandbox.egress_refused",
    SandboxLimitHit = "sandbox.limit_hit",
    SandboxStarted = "sandbox.started",
    SecretGranted = "secret.granted",
    SecretWithheld = "secret.withheld",
    SecretsFailed = "secrets.failed",
    SecretsResolved = "secrets.resolved",
    SelfRootInstall = "self.root_install",
    SelfJoined = "self.joined",
    ServerCrashed = "server.crashed",
    ServerServing = "server.serving",
    ServerStarted = "server.started",
    ServerStopping = "server.stopping",
    SessionForked = "session.forked",
    SessionMode = "session.mode",
    SessionOpened = "session.opened",
    SessionProfileSet = "session.profile_set",
    SessionProject = "session.project",
    SessionReopened = "session.reopened",
    SessionRetired = "session.retired",
    SessionSuperseded = "session.superseded",
    SigningPreset = "signing.preset",
    SigningReady = "signing.ready",
    SigningRefused = "signing.refused",
    SigningSigned = "signing.signed",
    SpeechSynthesized = "speech.synthesized",
    SpeechTranscribed = "speech.transcribed",
    SpendCeiling = "spend.ceiling",
    SpendDayWarning = "spend.day_warning",
    SpoolSwept = "spool.swept",
    SweepStopping = "sweep.stopping",
    StartupStep = "startup.step",
    ThreadCreated = "thread.created",
    ThreadDone = "thread.done",
    ThreadEdited = "thread.edited",
    ThreadMerged = "thread.merged",
    ThreadPaused = "thread.paused",
    ThreadReopened = "thread.reopened",
    ThreadResumed = "thread.resumed",
    ThreadSealDismissed = "thread.seal_dismissed",
    ThreadSealProposed = "thread.seal_proposed",
    ThreadSealed = "thread.sealed",
    ThreadUnsealed = "thread.unsealed",
    ThreadLinked = "thread.linked",
    ThreadUnlinked = "thread.unlinked",
    ThreadLinkProposed = "thread.link_proposed",
    ThreadRouted = "thread.routed",
    ThreadMoved = "thread.moved",
    ThreadSplit = "thread.split",
    ThreadUnsplit = "thread.unsplit",
    ThreadUnmerged = "thread.unmerged",
    ThreadUnclaimed = "thread.unclaimed",
    SynthesisChecked = "synthesis.checked",
    SynthesisProposed = "synthesis.proposed",
    StoreCorrupt = "store.corrupt",
    StoreIndexReplaced = "store.index_replaced",
    StoreRestored = "store.restored",
    TaskArranged = "task.arranged",
    TaskArrangementRefused = "task.arrangement_refused",
    TaskChangeAccepted = "task.change_accepted",
    TaskChangeDeclined = "task.change_declined",
    TaskChangeExpired = "task.change_expired",
    TaskChangeProposed = "task.change_proposed",
    TaskCheckOpened = "task.check_opened",
    TaskCheckRefused = "task.check_refused",
    TaskClaimed = "task.claimed",
    TaskClosed = "task.closed",
    TaskCreated = "task.created",
    TaskEnded = "task.ended",
    TaskLeaseExpired = "task.lease_expired",
    TaskMessageRead = "task.message_read",
    TaskMessaged = "task.messaged",
    TaskPanel = "task.panel",
    TaskPaused = "task.paused",
    TaskRehomed = "task.rehomed",
    TaskReportWake = "task.report_wake",
    TaskReportsRead = "task.reports_read",
    TaskRescheduled = "task.rescheduled",
    TaskResumed = "task.resumed",
    TaskRetried = "task.retried",
    TaskSplit = "task.split",
    TaskStaleRefused = "task.stale_refused",
    TaskStartedByOwner = "task.started_by_owner",
    TaskUpdated = "task.updated",
    TaskWaitEnded = "task.wait.ended",
    TaskWaitStarted = "task.wait.started",
    TermClosed = "term.closed",
    TermLeft = "term.left",
    TermOpened = "term.opened",
    ToolConfirmRequested = "tool.confirm_requested",
    ToolHeld = "tool.held",
    ToolHoldAllowed = "tool.hold_allowed",
    ToolHoldOverridden = "tool.hold_overridden",
    ToolInvalidInput = "tool.invalid_input",
    ToolJobStarted = "tool.job_started",
    ToolLateResult = "tool.late_result",
    ToolNotified = "tool.notified",
    ToolRaised = "tool.raised",
    ToolsMissed = "tools.missed",
    ToolsSearched = "tools.searched",
    ToolsUsed = "tools.used",
    TurnEndNoted = "turn.end_noted",
    TurnEnded = "turn.ended",
    TurnFailed = "turn.failed",
    TurnNext = "turn.next",
    TurnNudged = "turn.nudged",
    TurnProgress = "turn.progress",
    TurnRefused = "turn.refused",
    TurnReplayed = "turn.replayed",
    TurnStarted = "turn.started",
    TurnSteered = "turn.steered",
    TurnAnsweredBeside = "turn.answered_beside",
    TurnTrace = "turn.trace",
    VaultKeep = "vault.keep",
    VaultLent = "vault.lent",
    VoiceBargeIn = "voice.barge_in",
    VoiceCut = "voice.cut",
    VoiceDeaf = "voice.deaf",
    VoiceFailed = "voice.failed",
    VoiceJoined = "voice.joined",
    VoiceLeft = "voice.left",
    VoiceRejoined = "voice.rejoined",
    VoiceResumed = "voice.resumed",
    VoiceUnlisted = "voice.unlisted",
    WakeCancelled = "wake.cancelled",
    WakeDone = "wake.done",
    WakeEnded = "wake.ended",
    WakeFired = "wake.fired",
    WakeMoved = "wake.moved",
    WakePaused = "wake.paused",
    WakeResumed = "wake.resumed",
    WakeSet = "wake.set",
    WakeSkipped = "wake.skipped",
    WakeSnoozed = "wake.snoozed",
    WatchChecked = "watch.checked",
    WatchExpired = "watch.expired",
    WatchFailing = "watch.failing",
    WatchMet = "watch.met",
    WebDevOrigin = "web.dev_origin",
    WebRefused = "web.refused",
}

impl LedgerKind {
    /// Kinds renamed after rows were stored under the old name, as (now,
    /// before). A query for either name reads both.
    pub const RENAMED: &[(LedgerKind, &str)] = &[(LedgerKind::ActionDeclined, "action.denied")];

    /// Kinds this build writes no more, whose stored rows a query still finds by name (issue 176; the standing records', build 315; a label
    /// raised on a conversation, build 316).
    pub const GONE: &[&str] = &[
        "content.labelled",
        "recall.shadow",
        "route.replay.judged",
        "rubric.created",
        "standing.added",
        "standing.answered",
        "standing.asked",
        "standing.candidate",
        "standing.captured",
        "standing.proposal_answered",
        "standing.repeated",
        "standing.revoked",
        "synthesis.scored",
        "task.draft",
    ];
}

impl std::fmt::Display for LedgerKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl serde::Serialize for LedgerKind {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

// ---------------------------------------------------------------- reading the ledger

/// `ledger.tail`'s params: the newest `n` rows, or the first `n` after a position.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LedgerTailParams {
    #[serde(default)]
    pub n: Option<usize>,
    /// Only rows of this kind (e.g. "turn.ended", "provider.error"). A renamed
    /// kind also reads the rows stored under its old name.
    #[serde(default)]
    pub kind: Option<String>,
    /// Only rows of these kinds, beside `kind`: a view of a few kinds reads
    /// them however far back they lie, and not the rows between (branch 339).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<String>>", optional))]
    pub kinds: Vec<String>,
    /// Kinds whose rows come without their large fields (over 512 bytes): a
    /// copy of the newest rows holds what its views read, and the whole row
    /// is a read of it alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<String>>", optional))]
    pub brief: Vec<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    /// Only rows after this WAL position, and the first `n` of them, where
    /// without it the read is the newest `n` (theseus-xo0m). A walk over the
    /// whole ledger passes 0, then each answer's `next`; a poll passes the
    /// last position it has. A read, as the rest of `ledger.tail` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub after: Option<u64>,
    /// Only rows before this WAL position: a page back from the newest, the
    /// newest `n` of them (theseus-vm3n.5). A walk back passes each answer's
    /// `older`. Positions never move, so rows written meanwhile neither
    /// repeat a row nor skip one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub before: Option<u64>,
    /// Only rows written at this time or after (unix ms), and with
    /// `until_ms` at it or before. A row counts at its kind's clock in the
    /// store, the newest time a row had been written at, so a host clock
    /// that steps back never splits a window; each row still says its own
    /// `at_unix_ms`. Read through the store's index of time, not a scan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub since_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub until_ms: Option<u64>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LedgerEntry {
    pub position: u64,
    pub at_unix_ms: u64,
    pub kind: String,
    pub session_id: Option<String>,
    pub turn_id: Option<String>,
    #[cfg_attr(test, ts(type = "unknown"))]
    pub data: serde_json::Value,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LedgerTailResult {
    pub rows: Vec<LedgerEntry>,
    pub total: u64,
    /// With `after`: the `after` for the next page while more rows may
    /// follow (the last row read, whether or not a filter kept it); absent
    /// at the ledger's end, and without `after`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub next: Option<u64>,
    /// With `before`: the `before` for the next page back while older rows
    /// match (the first row of this page); absent once none do, and
    /// without `before`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub older: Option<u64>,
}

// ---------------------------------------------------------------- reading spend

/// `ledger.spend`'s params (issue 86): what the sessions' own turns cost in a window, as ONE read for the
/// agent's `look.theseus spend`, `theseus budgets --by`, and any surface that wants it, so that they agree to the
/// cent. A turn's cost is the figure its `turn.ended` (or `turn.failed`) row booked in its session: the same sum
/// `budget.list` shows as each session's lifetime.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LedgerSpendParams {
    /// Only turns booked at this time or after (unix ms); with `until_ms`, at or before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub since_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub until_ms: Option<u64>,
    /// How to group: `day` (the daemon's local day), `place`, `session`, `model`, `person`, `topic` or `part`
    /// (what it was for: a place, work or upkeep). None: the total alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub by: Option<String>,
    /// Only this session's turns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub session_id: Option<String>,
    /// At most this many groups, the costliest first (default 20, most 200); `day` is in date order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, type = "number"))]
    pub limit: Option<usize>,
}

/// One group of `ledger.spend`.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SpendGroup {
    /// The group's key: a date, a place, a session id, a model, a person's category id (a handle no person
    /// holds, as it is) or a topic's category id.
    pub key: String,
    /// What to call it: the person's or topic's name, else the key.
    pub label: String,
    pub usd: f64,
    pub turns: u64,
    /// Live sessions that spent in it.
    pub sessions: u64,
    /// How many sessions a person or topic holds in all (any time; imported ones too, which have no cost
    /// recorded): beside `sessions`, the live ones that spent in this window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, type = "number"))]
    pub held: Option<u64>,
    /// `by=part`: `place`, `work` or `upkeep`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub part: Option<String>,
    /// `by=part`: the newest session of it, for a click.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub open: Option<String>,
    /// `by=part`: the tool calls of its turns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, type = "number"))]
    pub tools: Option<u64>,
    /// `by=part`: when its newest turn was booked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, type = "number"))]
    pub last_ms: Option<u64>,
    /// `by=part`: this many names past `limit`, as one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, type = "number"))]
    pub folded: Option<u64>,
    /// `by=part`: its dollars and tokens by model; they add up to `usd`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<SpendFlow>>", optional))]
    pub flows: Vec<SpendFlow>,
}

/// One model's share of a `by=part` group.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SpendFlow {
    pub model: String,
    pub usd: f64,
    /// Turns; of what no turn booked, calls.
    pub turns: u64,
    /// As recorded: nothing where only the dollars are.
    pub usage: crate::Usage,
}

/// `ledger.spend`'s answer. **Live spend only**: an imported session was never run here, so it has no cost
/// recorded (not zero); `no_cost_recorded` says the session asked for is one.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LedgerSpendResult {
    pub by: String,
    pub groups: Vec<SpendGroup>,
    /// Groups left out by `limit`, and what they cost together.
    pub more: u64,
    pub more_usd: f64,
    /// Every turn in the window, and its cost: equal to the sum of the sessions' lifetime costs
    /// (`budget.list`) when the window is whole.
    pub total_usd: f64,
    pub turns: u64,
    pub sessions: u64,
    /// Turns whose cost was not known (a model the catalog does not price): in the count, not in the dollars.
    pub turns_without_cost: u64,
    /// The session asked for is imported: no cost recorded.
    pub no_cost_recorded: bool,
    /// The window's ends as read, unix ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, type = "number"))]
    pub since_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, type = "number"))]
    pub until_ms: Option<u64>,
    /// `by=person` or `topic`: the group counts a session under each it holds, so groups can add to more than
    /// the total.
    pub overlaps: bool,
    /// `by=part`: what no turn booked, in the groups and not in `total_usd`: upkeep, and speech (with the place or the
    /// task it was said in). Absent while upkeep's past is still being read, once after an install: both are left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub beside_usd: Option<f64>,
    /// What of that is the most some calls may have cost: a restart cut them off, and nobody knows their bill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub at_most_usd: Option<f64>,
    /// The ledger's index is being rebuilt: nothing was read, ask again.
    pub building: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows of the kinds the cut stopped writing (issue 44: `session.recompile`'s request, a view's hand-back;
    /// issue 46: `channel.read`'s read) still read: a row's kind is a string, and the registry no longer names
    /// them.
    #[test]
    fn rows_of_retired_kinds_still_read() {
        for kind in [
            "context.recompile_requested",
            "context.view_fallback",
            "recall.withheld",
            "glide.read",
            // The sealed holdout sets' rows (issue 124: the sets are gone).
            "self.sealed.scored",
            "self.sealed.checked",
            "self.sealed.drift",
        ] {
            let old = format!(
                r#"{{"position":41,"at_unix_ms":1790000000041,"kind":"{kind}","session_id":"ses_00000000000000000000000000000041","turn_id":null,"data":{{"strategy":"transcript","by":"the CLI"}}}}"#
            );
            let row: LedgerEntry = serde_json::from_str(&old).unwrap();
            assert_eq!(row.kind, kind);
            assert_eq!(LedgerKind::parse(kind), None);
        }
    }

    /// Each kind has one name, of a kind's form, and its name parses back to
    /// it; an old name parses to the kind it became, and an unknown one to
    /// none.
    #[test]
    fn every_kind_has_one_name_that_parses_back() {
        let mut names: Vec<&str> = LedgerKind::ALL.iter().map(|k| k.as_str()).collect();
        let n = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), n, "a name given to two kinds");
        for k in LedgerKind::ALL {
            let name = k.as_str();
            assert!(
                name.split('.')
                    .all(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_lowercase() || c == '_')),
                "`{name}` is not a kind's form"
            );
            assert_eq!(LedgerKind::parse(name), Some(*k));
        }
        assert_eq!(
            LedgerKind::parse("action.denied"),
            Some(LedgerKind::ActionDeclined)
        );
        assert_eq!(LedgerKind::parse("no.such_kind"), None);
    }
}
