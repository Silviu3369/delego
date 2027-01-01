//! `ctl`: the command-line client to Core, for development, tests and diagnostics.
//!
//! It checks Core before sending anything (security.md §6) and prints every answer as one line
//! of JSON. `approval decide` exists only in development builds (`dev-approvals`, ADR-012).

use crate::paths::Paths;
use clap::{Subcommand, ValueEnum};
use delego_client::wire::{read_envelope, request, to_json, write_envelope};
use delego_protocol::{
    AccountAdd, AccountGet, AccountList, AccountRemove, AccountResume, AgentAdd, AgentGet,
    AgentLimits, AgentList, AgentModel, AgentRetire, AgentUpdate, ApprovalList, ArtifactGet,
    ArtifactList, DataPolicyGet, DataPolicySet, DocumentAdd, DocumentList, EventsVerify, HealthGet,
    InboxAdd, Message, ModelEnable, ModelQualify, PassageGet, ProviderAdd, ProviderGet,
    ProviderList, ProviderModels, ProviderRemove, ProviderSetEnabled, ProviderTest, RunAnswer,
    RunCancel, RunCheck, RunGet, RunList, RunWatch, SkillEnable, SkillImport, SkillList, SourceAdd,
    SourceGet, SourceList, SourceRemove, SourceSync, TaskBrief, TaskSubmit, ToolList, WatchedItem,
    WatchlistGet, WatchlistSet,
};
use std::path::PathBuf;
use tokio::net::windows::named_pipe::NamedPipeClient;

#[derive(Debug, Subcommand)]
pub enum CtlCommand {
    /// Core's health.
    Health,
    #[command(subcommand)]
    Task(TaskCommand),
    #[command(subcommand)]
    Run(RunCommand),
    #[command(subcommand)]
    Approval(ApprovalCommand),
    #[command(subcommand)]
    Events(EventsCommand),
    #[command(subcommand)]
    Provider(ProviderCommand),
    #[command(subcommand)]
    Account(AccountCommand),
    /// Sources that sync (M9 T9.7, ADR-036): a folder of an account's repository, kept fresh.
    #[command(subcommand)]
    Source(SourceCommand),
    #[command(subcommand)]
    Agent(AgentCommand),
    #[command(subcommand)]
    Grant(GrantCommand),
    #[command(subcommand)]
    Memory(MemoryCommand),
    #[command(subcommand)]
    Routine(RoutineCommand),
    #[command(subcommand)]
    Plan(PlanCommand),
    #[command(subcommand)]
    Toolserver(ToolServerCommand),
    #[command(subcommand)]
    Model(ModelCommand),
    #[command(subcommand)]
    Document(DocumentCommand),
    #[command(subcommand)]
    Inbox(InboxCommand),
    #[command(subcommand)]
    Skill(SkillCommand),
    #[command(subcommand)]
    DataPolicy(DataPolicyCommand),
    #[command(subcommand)]
    Watchlist(WatchlistCommand),
    #[command(subcommand)]
    Tool(ToolCommand),
    #[command(subcommand)]
    Artifact(ArtifactCommand),
    #[command(subcommand)]
    Passage(PassageCommand),
    #[command(subcommand)]
    Backup(BackupCommand),
    /// How long a run's content is kept after the run ends, and the last sweep (M7 T7.9).
    #[command(subcommand)]
    Retention(RetentionCommand),
    /// The keys and tokens Delego needs, and whether each is stored on this computer (M7 T7.4).
    #[command(subcommand)]
    Key(KeyCommand),
    /// Update packages (M7 T7.7, ADR-030), checked here without Core.
    #[command(subcommand)]
    Package(PackageCommand),
    /// Updates (M7 T7.8): installed only from the desktop's "Install an update from a file…".
    #[command(subcommand)]
    Update(UpdateCommand),
    /// Diagnostics (M7 T7.11): versions, the database, stored files found damaged, backups, the
    /// last retention sweep, the logs' size and the warnings and errors of the last 7 days by
    /// kind; never a log line, key, token, document, task content or folder path. With `--to`,
    /// also written to that file, which must not exist yet.
    Diagnostics {
        #[arg(long)]
        to: Option<PathBuf>,
    },
    /// The database (M7 T7.11).
    #[command(subcommand)]
    Database(DatabaseCommand),
    /// The relationship view (M7 T7.13).
    #[command(subcommand)]
    Relations(RelationsCommand),
    /// The entity layer (M8 T8.4, ADR-035): entities, relations and knowledge schemas, read only;
    /// nothing secret.
    #[command(subcommand)]
    Knowledge(KnowledgeCommand),
    /// Development builds only: reads `health` and `call <command> <JSON>` lines from stdin and
    /// answers each, as one JSON line, through the desktop shell's link
    /// (`delego_client::CoreLink`, which starts Core when none runs) and its command surface
    /// (`delego_client::shell`). The link's tests drive it (T3.1, T3.2).
    #[cfg(feature = "dev-fakes")]
    LinkProbe,
}

#[derive(Debug, Subcommand)]
pub enum KeyCommand {
    /// Every provider's key and account's token by name, each `STORED`, `MISSING` or
    /// `UNREADABLE`; never a value. A key is stored with `save-key.ps1`, never on a command line.
    List,
}

#[derive(Debug, Subcommand)]
pub enum PackageCommand {
    /// Checks an update package against the key this build trusts and the version it runs, as
    /// Core's update does (T7.8), and prints the result; exit code 1 when it is refused.
    Check { file: PathBuf },
}

#[derive(Debug, Subcommand)]
pub enum UpdateCommand {
    /// The version Core runs, the key it trusts, the package it checked and has not installed,
    /// and how the last update ended (`INSTALLED`, `NOT_INSTALLED` or `NOT_STARTED`).
    Show,
}

#[derive(Debug, Subcommand)]
pub enum ArtifactCommand {
    /// The latest artifacts (reports), newest first.
    List,
    /// One artifact with its content, checked against its hash.
    Show { id: String },
}

#[derive(Debug, Subcommand)]
pub enum BackupCommand {
    /// Makes a backup now (M7 T7.3): in the data folder's `backups`, where the newest 7
    /// automatic and requested ones are kept; or in `--to <folder>`, outside the data folder,
    /// where it holds the documents in clear and Delego never removes it.
    Now {
        #[arg(long)]
        to: Option<PathBuf>,
    },
    /// The backups, newest first, and the last automatic one that failed.
    List,
    /// Checks a backup folder against its manifest: a file missing, changed or added.
    Verify { folder: PathBuf },
}

#[derive(Debug, Subcommand)]
pub enum RelationsCommand {
    /// The relations of a run, an output or a document at most two steps away, as Delego's
    /// records state them: at most 50, with `more` when there are more; none secret.
    Show {
        /// `run`, `artifact` or `document`.
        kind: String,
        /// The run's or the output's id, or one of the document's versions' id.
        id: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum KnowledgeCommand {
    /// The entities, with their names and the rows or passages they rest on; with `--kind`,
    /// only those of a kind; 500 at most, from `--offset` (M8 T8.7).
    Entities {
        #[arg(long)]
        kind: Option<String>,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// One entity (the one kept, if it was merged into another) and its current relations.
    Entity { id: String },
    /// The current relations; with `--entity`, only that entity's.
    Relations {
        #[arg(long)]
        entity: Option<String>,
    },
    /// Every version of one relation, oldest first.
    Relation { id: String },
    /// The workspace's knowledge schemas; at most one is enabled.
    Schemas,
    /// Adds or enables a knowledge schema (M8 T8.5).
    #[command(subcommand)]
    Schema(KnowledgeSchemaCommand),
    /// What importing a CSV document with the maps in a JSON file would make, refuse and no
    /// longer state (M8 T8.5); with no map file, its header and first rows. Writes nothing.
    Preview {
        source: String,
        maps: Option<std::path::PathBuf>,
    },
    /// Imports a CSV document with the maps in a JSON file (`{"maps": [{"from": {"column",
    /// "kind"}, "to": {...}, "relation"}]}`; M8 T8.5, ADR-035 3). Development builds only:
    /// release builds import in the desktop's native confirmation.
    #[cfg(feature = "dev-approvals")]
    Import {
        source: String,
        maps: std::path::PathBuf,
    },
    /// What waits for the person (M8 T8.7): proposals, relations whose document changed, merges
    /// runs proposed.
    Review,
    /// The organization's relations resting on a document version, or those a run proposed, as
    /// they stand now; at most 50 (M8 T8.7).
    Related {
        #[arg(long, conflicts_with = "run", required_unless_present = "run")]
        document: Option<String>,
        #[arg(long)]
        run: Option<String>,
    },
    /// What a decision would do, as its native confirmation shows it: CONFIRM the relation
    /// versions given, LOOK at them, CORRECT one (`--kind --from --to`), MERGE two entities
    /// (`--kept --merged [--proposal]`). A decision on relations names each newer document
    /// version (`--newer`) and each removal (`--removed`) the review shows them needing a look
    /// for (M9 T9.8). Writes nothing (M8 T8.7).
    Decision {
        action: String,
        ids: Vec<String>,
        #[arg(long)]
        newer: Vec<String>,
        #[arg(long)]
        removed: Vec<String>,
        #[arg(long)]
        kind: Option<String>,
        #[arg(long)]
        from: Option<String>,
        #[arg(long)]
        to: Option<String>,
        #[arg(long)]
        kept: Option<String>,
        #[arg(long)]
        merged: Option<String>,
        #[arg(long)]
        proposal: Option<String>,
    },
    /// Confirms proposals, and the names their runs stated from the same documents (M8 T8.7),
    /// with the newer versions (`--newer`) and removals (`--removed`) the review shows them
    /// needing a look for (M9 T9.8). Development builds only: release builds confirm in the
    /// desktop's native confirmation.
    #[cfg(feature = "dev-approvals")]
    Confirm {
        ids: Vec<String>,
        #[arg(long)]
        newer: Vec<String>,
        #[arg(long)]
        removed: Vec<String>,
    },
    /// Says decided relations still hold against their documents' newer versions (`--newer`)
    /// and removals (`--removed`), each named as the review shows them (M8 T8.7; M9 T9.8).
    /// Development builds only.
    #[cfg(feature = "dev-approvals")]
    Look {
        ids: Vec<String>,
        #[arg(long, required_unless_present = "removed")]
        newer: Vec<String>,
        #[arg(long)]
        removed: Vec<String>,
    },
    /// The person's statement in place of a relation version: a kind between two existing
    /// entities (M8 T8.7), with what the review shows it needing a look for, as `confirm`.
    /// Development builds only.
    #[cfg(feature = "dev-approvals")]
    Correct {
        id: String,
        kind: String,
        from: String,
        to: String,
        #[arg(long)]
        newer: Vec<String>,
        #[arg(long)]
        removed: Vec<String>,
    },
    /// Rejects a relation's current version; it needs no confirmation (M8 T8.7).
    Reject { id: String },
    /// Merges entity `merged` into `kept`, perhaps as a run's proposal said (M8 T8.7).
    /// Development builds only.
    #[cfg(feature = "dev-approvals")]
    Merge {
        kept: String,
        merged: String,
        #[arg(long)]
        proposal: Option<String>,
    },
    /// Undoes the merge that made an entity read as another; it needs no confirmation.
    MergeUndo { merged: String },
    /// Rejects a run's merge proposal; it needs no confirmation.
    MergeReject { proposal: String },
}

#[derive(Debug, Subcommand)]
pub enum KnowledgeSchemaCommand {
    /// Adds a knowledge schema from its JSON file, not yet enabled.
    Add { file: std::path::PathBuf },
    /// Enables the schema of this digest, and no other.
    Enable { digest: String },
}

#[derive(Debug, Subcommand)]
pub enum DatabaseCommand {
    /// "Check the database": SQLite's integrity check, at most 20 problems; exit 1 when it finds
    /// any.
    Check,
}

#[derive(Debug, Subcommand)]
pub enum RetentionCommand {
    /// The rule (how many days a run's content is kept after the run ends), how long logs are
    /// kept, and the last sweep.
    Show,
    /// Sets the rule: 30, 90 or 365 days, or never (always kept). It widens nothing.
    Set { rule: String },
}

#[derive(Debug, Subcommand)]
pub enum InboxCommand {
    /// Copies a file (.md, .txt, .csv or .json, at most 1 MiB, UTF-8; or .pdf, .docx or .xlsx,
    /// at most 16 MiB) into the inbox, where a run reads it by name with `inbox.read` (T3.9,
    /// M10 T10.7). Its content stays external.
    Add { path: PathBuf },
}

#[derive(Debug, Subcommand)]
pub enum PassageCommand {
    /// One passage of a source, by its ordinal, as a citation names it.
    Show { source_id: String, passage: u32 },
}

#[derive(Debug, Subcommand)]
pub enum DataPolicyCommand {
    /// Where each data class may be sent for inference (security.md §9).
    Show,
    /// Sets where one data class may be sent: any of LOCAL, LAN, REMOTE; none: nowhere.
    /// Secret data is never sent anywhere.
    Set {
        class: String,
        localities: Vec<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum WatchlistCommand {
    /// The objects pinned to stay in view, in their order (T3.6b).
    Show,
    /// Replaces the watchlist: each item is `<kind>:<id>` (`run`, `artifact`, `skill`,
    /// `document`, `model`, `provider`, `agent`); none clears it.
    Set { items: Vec<String> },
}

#[derive(Debug, Subcommand)]
pub enum DocumentCommand {
    /// Adds a workspace document (.md, .txt, .csv, .json, .pdf, .docx or .xlsx): stored by
    /// content, indexed for search. Adding it again after it changed makes a new version.
    Add {
        path: PathBuf,
        /// `PUBLIC`, `INTERNAL` (default) or `CONFIDENTIAL`.
        #[arg(long)]
        class: Option<String>,
    },
    /// Reads the file of a PDF, Word or Excel document again, with the reader of this build: a
    /// new version when it now reads differently (M10 T10.7).
    ReadAgain { id: String },
    /// Each document once, at its latest version, by its file name (T3.7).
    List,
}

#[derive(Debug, Subcommand)]
pub enum ToolCommand {
    /// The tools of this build: what each may do, its origin, the skills that request it and
    /// its use from the record (T3.7).
    List,
    /// Disables a tool: no call of it runs from now on, in any task (M5 T5.13).
    Disable { id: String },
    /// Enables a disabled tool again. Development builds only: release builds do it in the
    /// desktop's native confirmation.
    #[cfg(feature = "dev-approvals")]
    Enable { id: String },
}

#[derive(Debug, Subcommand)]
pub enum SkillCommand {
    /// Imports a skill package from its folder and validates it; it is not enabled yet.
    Import { path: PathBuf },
    /// The stored skill packages, with their status and any problems.
    List,
    /// Enables a validated package by its digest; the skill's previous version is deprecated.
    Enable { digest: String },
    /// Writes a skill from a template, as Agent Studio does, from a JSON file (`template`,
    /// `name`, `description`, `procedure`, `tools`) (M5 T5.13).
    Write { file: PathBuf },
    /// Starts a trial task of a written skill's version, from a JSON file (`digest`, `goal`,
    /// `data_class`, `model` or, in development builds, `model_script`) (M5 T5.13).
    Trial { file: PathBuf },
}

#[derive(Debug, Subcommand)]
pub enum ProviderCommand {
    /// Adds a provider. Its endpoint never changes; to point elsewhere, add another provider.
    Add {
        id: String,
        /// A protocol family id (`provider list` shows the ones this build has).
        #[arg(long)]
        protocol: String,
        #[arg(long)]
        base_url: String,
        /// `none`, `bearer` or `x-api-key`.
        #[arg(long)]
        auth: String,
        /// The entry in Credential Manager holding the key: `delego/provider/<name>`. Never the
        /// key itself.
        #[arg(long)]
        credential: Option<String>,
        /// `LOCAL`, `LAN` or `REMOTE`: may only make the locality stricter.
        #[arg(long)]
        locality: Option<String>,
    },
    /// The models a provider lists (one request with its key); `model enable` takes one.
    Models {
        id: String,
    },
    /// Providers, their models, and the protocol families this build has.
    List,
    /// One provider's record: the key it names (never the key), its models and their
    /// qualification (T3.8).
    Show {
        id: String,
    },
    /// One short call to a model of a provider (it need not be enabled yet).
    Test {
        id: String,
        model: String,
    },
    Enable {
        id: String,
    },
    /// Runs pinned to a disabled provider wait until it is enabled again.
    Disable {
        id: String,
    },
    /// Gone for use and for good, its key deleted; its record and id are kept (M5 T5.20).
    Remove {
        id: String,
    },
    /// After its key was stored (`save-key.ps1`): the runs waiting for it go on (M7 T7.4).
    Resume {
        id: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum AccountCommand {
    /// Adds an account for a connector (`account list` shows this build's). Its token is
    /// stored as `delego/account/<name>`: from the desktop, "Enter the token…"; without it,
    /// `save-key.ps1 -Target delego/account/<name>`. Never on this command line.
    Add {
        name: String,
        #[arg(long)]
        connector: String,
        /// The one destination the account may write to, as its connector describes it.
        #[arg(long)]
        destination: String,
    },
    /// The active accounts and the connectors of this build.
    List,
    /// One account's record, by the id `account list` shows: the token it names, never the token.
    Show { id: String },
    /// Stops Delego from using the account and deletes its token from this computer. Revokes
    /// nothing at the service.
    Remove { id: String },
    /// After a new token was stored with `save-key.ps1` (the desktop's "Enter the token…" does
    /// this itself): the runs waiting for the account go on, each asking again for its
    /// authority (ADR-033).
    Resume { id: String },
}

#[derive(Debug, Subcommand)]
pub enum SourceCommand {
    /// Adds a source: one folder of one branch of the account's repository, every file of it of
    /// one data class (never SECRET). Development builds only; the desktop adds one in its native
    /// confirmation. Its first sync follows at once.
    Add {
        name: String,
        /// An account whose connector syncs folders (`account list`).
        #[arg(long)]
        account: String,
        /// The folder in the repository, with `/`; empty for its root.
        #[arg(long)]
        folder: String,
        /// PUBLIC, INTERNAL or CONFIDENTIAL.
        #[arg(long)]
        class: String,
        /// The branch it reads (Silviu, 21 Dec 2026: `main` unless named).
        #[arg(long, default_value = "main")]
        branch: String,
    },
    /// The active sources, each with its latest sync.
    List,
    /// One source, also a removed one: its latest syncs and what the latest changed.
    Show { id: String },
    /// Syncs a source now ("Sync now"); `source show` follows it. Refused, with nothing sent,
    /// while its account waits or a sync of it runs.
    Sync { id: String },
    /// Removes a source: its documents are marked removed; nothing is deleted.
    Remove { id: String },
}

/// The limits of an agent, all five together.
#[derive(Debug, clap::Args)]
pub struct LimitArgs {
    #[arg(long)]
    model_calls: Option<u32>,
    #[arg(long)]
    tool_calls: Option<u32>,
    #[arg(long)]
    total_tokens: Option<u64>,
    #[arg(long)]
    max_output_tokens: Option<u32>,
    #[arg(long)]
    model_attempts: Option<u32>,
}

impl LimitArgs {
    /// `None` when none is given; all five when one is (an agent's limits are set together).
    fn limits(&self) -> Result<Option<AgentLimits>, String> {
        match (
            self.model_calls,
            self.tool_calls,
            self.total_tokens,
            self.max_output_tokens,
            self.model_attempts,
        ) {
            (None, None, None, None, None) => Ok(None),
            (Some(model_calls), Some(tool_calls), Some(total_tokens), Some(max_output_tokens), Some(model_attempts)) => {
                Ok(Some(AgentLimits {
                    model_calls,
                    tool_calls,
                    total_tokens,
                    max_output_tokens,
                    model_attempts,
                }))
            }
            _ => Err("give all five limits together: --model-calls, --tool-calls, --total-tokens, --max-output-tokens, --model-attempts".to_string()),
        }
    }
}

/// A default model: both or neither.
fn agent_model(
    provider: &Option<String>,
    model: &Option<String>,
) -> Result<Option<AgentModel>, String> {
    match (provider, model) {
        (None, None) => Ok(None),
        (Some(provider_id), Some(model_id)) => Ok(Some(AgentModel {
            provider_id: provider_id.clone(),
            model_id: model_id.clone(),
        })),
        _ => Err("give --provider and --model together".to_string()),
    }
}

#[derive(Debug, Subcommand)]
pub enum AgentCommand {
    /// The active agents, each at its latest version, with the authority Core derives.
    List,
    /// One agent at its latest version.
    Show { id: String },
    /// Adds an agent that follows an enabled skill and may only narrow it.
    Add {
        name: String,
        #[arg(long)]
        skill: String,
        #[arg(long, default_value = "")]
        role: String,
        #[arg(long, default_value = "")]
        purpose: String,
        /// Some of the skill's tools, comma-separated; without it, all of them.
        #[arg(long, value_delimiter = ',')]
        tools: Option<Vec<String>>,
        /// Its default model (with --model); a task may choose another.
        #[arg(long)]
        provider: Option<String>,
        #[arg(long)]
        model: Option<String>,
        #[command(flatten)]
        limits: LimitArgs,
    },
    /// Writes the next version of an agent: what is given changes, the rest stays.
    Update {
        id: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        role: Option<String>,
        #[arg(long)]
        purpose: Option<String>,
        #[arg(long, value_delimiter = ',')]
        tools: Option<Vec<String>>,
        /// Back to all of the skill's tools.
        #[arg(long)]
        all_tools: bool,
        #[arg(long)]
        provider: Option<String>,
        #[arg(long)]
        model: Option<String>,
        /// No default model any more.
        #[arg(long)]
        clear_model: bool,
        #[command(flatten)]
        limits: LimitArgs,
    },
    /// Retires an agent: no new task follows it; its versions stay for its runs.
    Retire { id: String },
}

#[derive(Debug, Subcommand)]
pub enum ModelCommand {
    /// Enables a model by the id you give (from the provider's documentation or listing).
    Enable {
        provider: String,
        model: String,
        /// Its context window in tokens, from the provider's documentation; without it the
        /// engine keeps calls within its conservative default (M5 T5.5).
        #[arg(long)]
        context_window: Option<u32>,
    },
    /// Runs the qualification scenarios live with the provider's key and stores the report.
    /// Without --runs: the full numbers (about 90 calls); fewer make a smoke run.
    Qualify {
        provider: String,
        model: String,
        #[arg(long)]
        runs: Option<u32>,
        /// Pause before each call, for providers that limit requests per minute.
        #[arg(long)]
        pause_ms: Option<u64>,
    },
}

#[derive(Debug, Subcommand)]
pub enum TaskCommand {
    /// Submits the task in a JSON file (`goal`, `acceptance`, `config`, `deadline_at_ms`).
    Submit { file: PathBuf },
    /// What Core would make of the task in a JSON file, without creating it: where its data may
    /// go, what each tool may do, its limits (T3.6b).
    Brief { file: PathBuf },
}

#[derive(Debug, Subcommand)]
pub enum RunCommand {
    /// Every unfinished run and the latest finished ones, newest first.
    List,
    Show {
        id: String,
    },
    /// Prints the run's events as they are recorded, until it finishes.
    Watch {
        id: String,
    },
    Cancel {
        id: String,
    },
    /// Answers the question a waiting run asked (`USER_INPUT`); `step` is the `step_key` that
    /// `run show` gives in the waiting detail.
    Answer {
        id: String,
        step: String,
        answer: String,
    },
    /// Judges a finished run by code against the skill it pinned: the report and its
    /// citations, a context manifest per model call, nothing above R2, the event chain.
    Check {
        id: String,
    },
    /// Writes the run's bundle, its proof (M7 T7.10): a new folder inside `folder`, which must be
    /// outside the data folder. It holds the run's content in clear, at its data class.
    Export {
        id: String,
        folder: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
pub enum ApprovalCommand {
    /// Approvals waiting for the user, with exactly what each authorises.
    List,
    /// Decides an approval. Development builds only (ADR-012). With approve, --grant-days
    /// 7|30|90 also allows the same action without asking for that long (M5 T5.17); with
    /// --any-question as well, any question the tool sends to the same server, for an approval
    /// that offers it (M5 T5.12).
    #[cfg(feature = "dev-approvals")]
    Decide {
        id: String,
        decision: Answer,
        #[arg(long)]
        grant_days: Option<u32>,
        #[arg(long, requires = "grant_days")]
        any_question: bool,
    },
}

/// A person's decision on one tool of a tool server.
#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum ToolChoice {
    Approve,
    Refuse,
}

#[derive(Debug, Subcommand)]
pub enum ToolServerCommand {
    /// Adds a remote MCP tool server by its `https://` address and lists its tools for review.
    /// It widens what agents may do: release builds complete it in the desktop's native
    /// confirmation, `ctl` only in development builds (M5 T5.11).
    Add { name: String, url: String },
    /// The active tool servers, each tool with its status and review.
    List,
    /// Lists a server's tools again: a changed tool is blocked until it is reviewed again.
    Refresh { id: String },
    /// Stops Delego from using the server; its record stays.
    Remove { id: String },
    /// Reviews one tool. Approving names the class and the digest the person saw, and in
    /// release builds completes only in the desktop's native confirmation; refusing needs
    /// neither.
    Review {
        id: String,
        tool: String,
        decision: ToolChoice,
        /// With approve: R1 (reads only), R2 (writes inside Delego) or R3 (acts outside Delego).
        #[arg(long)]
        class: Option<String>,
        /// With approve: the digest `toolserver list` shows for the tool.
        #[arg(long)]
        digest: Option<String>,
        /// With approve: what the model is told, in place of the server's description.
        #[arg(long)]
        description: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum GrantCommand {
    /// The workspace's standing grants, active, expired or revoked, with their uses (M5 T5.17).
    List,
    /// Withdraws a grant: what it covered asks again.
    Revoke { id: String },
}

/// Routines (M5 T5.9): an agent's task on a schedule.
#[derive(Debug, Subcommand)]
pub enum RoutineCommand {
    /// Adds the routine in a JSON file (`name`, `agent_id`, `goal`, `config`, `acceptance`,
    /// `trigger`, `time_zone`, `missed`, `retries`) as a draft.
    Add { file: PathBuf },
    /// Writes the next version of a routine from a JSON file, as a draft.
    Update { id: String, file: PathBuf },
    /// Every version of every routine, with its status and next firing.
    List,
    /// A routine's versions and its latest firings.
    Show { id: String },
    /// Enables the latest version. Development builds only: release builds enable a routine
    /// in the desktop's native confirmation.
    #[cfg(feature = "dev-approvals")]
    Enable { id: String, version: u32 },
    /// Pauses a routine.
    Disable { id: String },
}

/// Plans (M6 T6.1, ADR-034): agents working together on one piece of work, step by step.
#[derive(Debug, Subcommand)]
pub enum PlanCommand {
    /// Adds the plan in a JSON file (`name`, `steps`, `limits`) as version 1.
    Add { file: PathBuf },
    /// Writes the next version of a plan from a JSON file.
    Update { id: String, file: PathBuf },
    /// The latest version of every plan, and every plan run.
    List,
    /// A plan's versions and its runs.
    Show { id: String },
    /// One plan run with its notes, the issues its coordinators found and their moves.
    Detail { run: String },
    /// Starts a run of the latest version, its fan-outs over a sync given the documents sync
    /// `--sync` added or changed (M9 T9.8). Development builds only: release builds start one in
    /// the desktop's native confirmation.
    #[cfg(feature = "dev-approvals")]
    Run {
        id: String,
        version: u32,
        #[arg(long)]
        sync: Option<String>,
    },
    /// The items a run of this version would give its fan-outs over sync `--sync`: one per
    /// document it added or changed (M9 T9.8). Starts nothing.
    Items {
        id: String,
        version: u32,
        #[arg(long)]
        sync: String,
    },
    /// Stops a plan run and cancels its steps' runs.
    Stop { run: String },
    /// Tries a failed step of a plan run that waits again: a new run of the step's task.
    Retry { run: String, step: String },
    /// Saves a planning agent's run's proposal as a new plan, a draft (M6 T6.7), with the model
    /// every step that names none uses.
    Propose {
        run: String,
        #[arg(long, requires = "model")]
        provider: Option<String>,
        #[arg(long, requires = "provider")]
        model: Option<String>,
        /// A model script for every step, in a JSON file. Development builds only.
        #[cfg(feature = "dev-fakes")]
        #[arg(long)]
        model_script: Option<PathBuf>,
    },
}

/// Curated memory (M5 T5.7): what models proposed and the person decided.
#[derive(Debug, Subcommand)]
pub enum MemoryCommand {
    /// Every version of every memory item, with its status.
    List,
    /// Keeps an item, optionally for N days, with the newer document versions (`--newer`) and
    /// removals (`--removed`) the list shows it needing a look for (M9 T9.8). Development
    /// builds only: release builds keep one in the desktop's native confirmation (M5 T5.8).
    #[cfg(feature = "dev-approvals")]
    Keep {
        id: String,
        #[arg(long)]
        expires_days: Option<u32>,
        #[arg(long)]
        newer: Vec<String>,
        #[arg(long)]
        removed: Vec<String>,
    },
    /// Rejects an item: later runs are not told it.
    Reject { id: String },
    /// Proposes note N of a plan run, an observation, as a memory candidate with exactly its
    /// text (M6 T6.8). It is kept only by `memory keep`.
    FromNote { plan_run: String, seq: i64 },
    /// Corrects an item: a new version with this statement, kept; the old one superseded.
    /// Development builds only, as keeping.
    #[cfg(feature = "dev-approvals")]
    Correct {
        id: String,
        statement: String,
        #[arg(long)]
        expires_days: Option<u32>,
        #[arg(long)]
        newer: Vec<String>,
        #[arg(long)]
        removed: Vec<String>,
    },
}

/// An import's maps from a JSON file (M8 T8.5): `{"maps": [...]}` and nothing else.
fn import_maps_in(
    file: &std::path::Path,
) -> Result<Vec<delego_protocol::KnowledgeImportMap>, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    let only_maps = value
        .as_object()
        .is_some_and(|object| object.len() == 1 && object.contains_key("maps"));
    if !only_maps {
        return Err(format!(
            "{}: a map file holds `{{\"maps\": [...]}}` and nothing else",
            file.display()
        ));
    }
    serde_json::from_value(value["maps"].clone()).map_err(|e| format!("{}: {e}", file.display()))
}

/// A routine's definition from a JSON file (M5 T5.9).
fn definition_in(file: &std::path::Path) -> Result<delego_protocol::RoutineDefinition, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))
}

/// A plan's definition from a JSON file (M6 T6.1).
/// The person's choices for a proposal's steps (M6 T6.7): a model, and in development builds a
/// model script read from a JSON file.
fn proposal_choices(
    provider: &Option<String>,
    model: &Option<String>,
    script: Option<&std::path::Path>,
) -> Result<serde_json::Value, String> {
    let mut chosen = serde_json::Map::new();
    if let (Some(provider), Some(model)) = (provider, model) {
        chosen.insert(
            "model".to_string(),
            serde_json::json!({"provider": provider, "model": model}),
        );
    }
    if let Some(file) = script {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let script: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
        chosen.insert("model_script".to_string(), script);
    }
    Ok(serde_json::Value::Object(chosen))
}

fn plan_in(file: &std::path::Path) -> Result<delego_protocol::PlanDefinition, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))
}

/// Now plus `days`, in Unix milliseconds.
#[cfg(feature = "dev-approvals")]
fn days_from_now(days: Option<u32>) -> Option<i64> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis();
    days.map(|days| i64::try_from(now).unwrap_or(i64::MAX) + i64::from(days) * 86_400_000)
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum Answer {
    Approve,
    Deny,
}

#[derive(Debug, Subcommand)]
pub enum EventsCommand {
    /// Verifies the hash chain of a stream (a run id). With `--head <bundle folder>` (M7
    /// T7.10), also that the stream still holds the head a run bundle exported earlier recorded:
    /// what the chain alone cannot see, its newest events cut off. The bundle is checked first.
    Verify {
        stream: String,
        #[arg(long)]
        head: Option<PathBuf>,
    },
}

/// Opens the pipe and checks the server: the current user first, then this executable.
pub async fn connect(paths: &Paths) -> Result<NamedPipeClient, String> {
    let own_exe = std::env::current_exe().map_err(|e| format!("executable: {e}"))?;
    delego_client::connect(&paths.data, &own_exe)
        .await
        .map_err(|error| error.to_string())
}

/// The desktop shell's link, driven from stdin (development builds only).
#[cfg(feature = "dev-fakes")]
async fn link_probe(paths: &Paths) -> Result<u8, String> {
    use delego_protocol::HealthGet;
    use std::io::BufRead;
    let own_exe = std::env::current_exe().map_err(|e| format!("executable: {e}"))?;
    let link = delego_client::CoreLink::new(paths.data.clone(), own_exe);
    for line in std::io::stdin().lock().lines() {
        let line = line.map_err(|e| format!("stdin: {e}"))?;
        // `watch <arguments as JSON>`: the shell's run subscription, one line per item, then the
        // outcome.
        if let Some(args) = line.strip_prefix("watch ") {
            let args: serde_json::Value = serde_json::from_str(args)
                .map_err(|e| format!("watch: the arguments are not JSON: {e}"))?;
            let mut print = |item: serde_json::Value| {
                println!("{}", serde_json::json!({ "item": item }));
                true
            };
            let line = match delego_client::shell::watch(&link, args, &mut print).await {
                Ok(done) => serde_json::json!({ "done": done }),
                Err(rejection) => serde_json::json!({"ok": false, "rejection": rejection}),
            };
            println!("{line}");
            continue;
        }
        // `restore <folder>` (M7 T7.4): the window's first start on this data folder. Its link
        // is held when the folder has no workspace, as the shell's is; the folder stands in for
        // the one chosen in the shell's dialog. Then the outcome, and the Core the link started.
        if let Some(folder) = line.strip_prefix("restore ") {
            let own_exe = std::env::current_exe().map_err(|e| format!("executable: {e}"))?;
            let first = if delego_client::holds_workspace(&paths.data) {
                delego_client::CoreLink::new(paths.data.clone(), own_exe)
            } else {
                delego_client::CoreLink::held(paths.data.clone(), own_exe)
            };
            let chosen = std::path::PathBuf::from(folder);
            let choose = |_: delego_client::shell::Pick| {
                let (sender, receiver) = tokio::sync::oneshot::channel();
                let _ = sender.send(Some(chosen.clone()));
                Ok(receiver)
            };
            let answer =
                delego_client::shell::restore_from(&first, serde_json::json!({}), &choose).await;
            let started_pid = first.started_core().await.map(|(pid, _)| pid);
            let line = match answer {
                Ok(answer) => {
                    serde_json::json!({"ok": true, "answer": answer, "started_pid": started_pid})
                }
                Err(rejection) => serde_json::json!({
                    "ok": false, "rejection": rejection, "started_pid": started_pid, "held": first.is_held()
                }),
            };
            println!("{line}");
            continue;
        }
        // `update <confirm|cancel> <package>` (M7 T7.8): the shell's "Install an update from a
        // file…", the package standing in for the file chosen in its dialog and the word for the
        // person's answer in its native confirmation. The installer is opened and checked as the
        // desktop does before it starts it, then recorded instead of started. The link is then
        // asked for Core once more, as the window would.
        if let Some(rest) = line.strip_prefix("update ") {
            println!("{}", update_probe(&link, rest).await?);
            continue;
        }
        // `call <command> <arguments as JSON>`: through the shell's command surface.
        if let Some(rest) = line.strip_prefix("call ") {
            let (command, args) = rest.split_once(' ').unwrap_or((rest, "{}"));
            let args: serde_json::Value = serde_json::from_str(args)
                .map_err(|e| format!("call {command}: the arguments are not JSON: {e}"))?;
            let line = match delego_client::shell::call(&link, command, args).await {
                Ok(answer) => serde_json::json!({"ok": true, "answer": answer}),
                Err(rejection) => serde_json::json!({"ok": false, "rejection": rejection}),
            };
            println!("{line}");
            continue;
        }
        if line.trim() != "health" {
            println!(
                "{}",
                serde_json::json!({"ok": false, "error": "only `health`, `call`, `watch` and `restore` are known"})
            );
            continue;
        }
        let answer = link.request(Message::HealthGet(HealthGet {})).await;
        let started = link.started_core().await;
        let started_pid = started.map(|(pid, _)| pid);
        let detachment = started.map(|(_, detachment)| format!("{detachment:?}"));
        let line = match answer {
            Ok(envelope) => serde_json::json!({
                "ok": true,
                "kind": envelope.message.kind(),
                "started_pid": started_pid,
                "detachment": detachment,
            }),
            Err(error) => serde_json::json!({
                "ok": false,
                "error": error.to_string(),
                "started_pid": started_pid,
                "detachment": detachment,
            }),
        };
        println!("{line}");
    }
    Ok(0)
}

/// One `update <confirm|cancel|confirm-when-released> <package>` line of `link_probe` (M7 T7.8),
/// as one JSON value: the outcome, what the native confirmation showed, the installer that would
/// start, whether the link holds off Core, what a request after it got, and any Core the link
/// started. `confirm-when-released` writes `probe-confirm.shown` in the data folder once the
/// confirmation is shown, and confirms once `probe-confirm.hold` is gone from it (at most a
/// minute), so a test can act while a person reads the confirmation.
#[cfg(feature = "dev-fakes")]
async fn update_probe(
    link: &delego_client::CoreLink,
    rest: &str,
) -> Result<serde_json::Value, String> {
    use delego_client::shell::{ConfirmationText, Installer, Pick, Rejection};
    use delego_protocol::HealthGet;
    use serde_json::{Value, json};
    use std::sync::Mutex;
    let (word, package) = rest
        .split_once(' ')
        .ok_or("update: `confirm` or `cancel`, then the package")?;
    let (yes, held_by) = match word {
        "confirm" => (true, None),
        "cancel" => (false, None),
        "confirm-when-released" => (true, Some(link.data_dir().to_path_buf())),
        other => {
            return Err(format!(
                "update: `{other}` is not `confirm`, `cancel` or `confirm-when-released`"
            ));
        }
    };
    let chosen = std::path::PathBuf::from(package);
    let choose = |_: Pick| {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let _ = sender.send(Some(chosen.clone()));
        Ok(receiver)
    };
    let shown: Mutex<Option<Value>> = Mutex::new(None);
    let confirm = |text: ConfirmationText| {
        if let Ok(mut shown) = shown.lock() {
            *shown = Some(json!({
                "title": text.title,
                "instruction": text.instruction,
                "content": text.content,
                "confirm_label": text.confirm_label,
                "verification": text.verification,
            }));
        }
        let (sender, receiver) = tokio::sync::oneshot::channel();
        match &held_by {
            None => {
                let _ = sender.send(yes);
            }
            Some(data) => {
                let _ = std::fs::write(data.join("probe-confirm.shown"), b"");
                let hold = data.join("probe-confirm.hold");
                std::thread::spawn(move || {
                    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
                    while hold.exists() && std::time::Instant::now() < until {
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    let _ = sender.send(yes);
                });
            }
        }
        Ok(receiver)
    };
    let started: Mutex<Option<Value>> = Mutex::new(None);
    let start = |installer: &Installer| -> Result<(), Rejection> {
        // As the desktop: opened so that nothing can write it, checked, and held while it would
        // start. Whether a writer is refused meanwhile is recorded.
        let held = delego_client::shell::open_installer(installer)?;
        let write_refused = std::fs::OpenOptions::new()
            .write(true)
            .open(&installer.path)
            .is_err();
        drop(held);
        if let Ok(mut started) = started.lock() {
            *started = Some(json!({
                "installer": installer.path.display().to_string(),
                "arguments": installer.arguments,
                "bytes": installer.bytes,
                "sha256": installer.sha256,
                "write_refused": write_refused,
            }));
        }
        Ok(())
    };
    let outcome =
        delego_client::shell::install_update(link, json!({}), &choose, &confirm, &start).await;
    let held = link.is_updating();
    let after = match link.request(Message::HealthGet(HealthGet {})).await {
        Ok(envelope) => envelope.message.kind().to_string(),
        Err(error) => error.to_string(),
    };
    let after_started_pid = link.started_core().await.map(|(pid, _)| pid);
    let taken = |cell: &Mutex<Option<Value>>| {
        cell.lock()
            .ok()
            .and_then(|mut value| value.take())
            .unwrap_or(Value::Null)
    };
    let (confirmation, started) = (taken(&shown), taken(&started));
    let mut line = match outcome {
        Ok(answer) => json!({"ok": true, "answer": answer}),
        Err(rejection) => json!({"ok": false, "rejection": rejection}),
    };
    line["confirmation"] = confirmation;
    line["started"] = started;
    line["held"] = json!(held);
    line["after"] = json!(after);
    line["after_started_pid"] = json!(after_started_pid);
    Ok(line)
}

/// The head a run bundle recorded of `stream` (M7 T7.10), once the bundle verifies.
fn head_of(bundle: &std::path::Path, stream: &str) -> Result<delego_protocol::ChainHead, String> {
    let verified = delego_bundle::verify(bundle)
        .map_err(|problem| format!("the bundle {} does not verify: {problem}", bundle.display()))?;
    let found = verified
        .streams
        .iter()
        .find(|held| held.stream_id == stream)
        .ok_or_else(|| {
            format!(
                "the bundle {} holds no stream `{stream}`; it holds the run {}",
                bundle.display(),
                verified.run_id
            )
        })?;
    Ok(delego_protocol::ChainHead {
        seq: found.head_seq,
        hash: found.head_hash.clone(),
    })
}

/// Writes `bytes` to `path`, which must not exist (M7 T7.11: `diagnostics --to`).
fn write_new(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write as _;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The data class `run show` gives the run, if Core knows the run.
async fn data_class_of(paths: &Paths, run: &str) -> Result<Option<String>, String> {
    let mut pipe = connect(paths).await?;
    write_envelope(
        &mut pipe,
        &request(Message::RunGet(RunGet {
            run_id: run.to_string(),
        })),
    )
    .await
    .map_err(|e| e.to_string())?;
    let answer = read_envelope(&mut pipe)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Core closed the connection")?;
    Ok(match answer.message {
        Message::RunState(state) => state.pinned["data_class"].as_str().map(str::to_string),
        _ => None,
    })
}

fn absolute(path: &std::path::Path) -> Result<String, String> {
    std::path::absolute(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .into_os_string()
        .into_string()
        .map_err(|_| format!("{}: not a Unicode path", path.display()))
}

/// Runs one command; the exit code is 1 when Core answers with an error.
pub async fn run(paths: Paths, command: CtlCommand) -> Result<u8, String> {
    let message = match &command {
        CtlCommand::Health => Message::HealthGet(HealthGet {}),
        CtlCommand::Task(TaskCommand::Submit { file }) => {
            let text =
                std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
            let task: TaskSubmit =
                serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
            Message::TaskSubmit(task)
        }
        CtlCommand::Task(TaskCommand::Brief { file }) => {
            let text =
                std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
            let task: TaskBrief =
                serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
            Message::TaskBrief(task)
        }
        CtlCommand::Run(RunCommand::List) => Message::RunList(RunList {}),
        CtlCommand::Run(RunCommand::Show { id }) => Message::RunGet(RunGet { run_id: id.clone() }),
        CtlCommand::Run(RunCommand::Watch { id }) => Message::RunWatch(RunWatch {
            run_id: id.clone(),
            after_gseq: 0,
        }),
        CtlCommand::Run(RunCommand::Check { id }) => {
            Message::RunCheck(RunCheck { run_id: id.clone() })
        }
        CtlCommand::Run(RunCommand::Cancel { id }) => {
            Message::RunCancel(RunCancel { run_id: id.clone() })
        }
        CtlCommand::Run(RunCommand::Export { id, folder }) => {
            // Said before anything is written (M7 T7.10).
            if let Some(class) = data_class_of(&paths, id).await? {
                eprintln!(
                    "The proof holds this task's content in clear, at its data class {class}: \
                     anyone who can open the folder can read it."
                );
            }
            Message::RunExport(delego_protocol::RunExport {
                run_id: id.clone(),
                to: absolute(folder)?,
            })
        }
        CtlCommand::Run(RunCommand::Answer { id, step, answer }) => Message::RunAnswer(RunAnswer {
            run_id: id.clone(),
            step_key: step.clone(),
            answer: answer.clone(),
        }),
        CtlCommand::Approval(ApprovalCommand::List) => Message::ApprovalList(ApprovalList {}),
        #[cfg(feature = "dev-fakes")]
        CtlCommand::LinkProbe => return link_probe(&paths).await,
        CtlCommand::Package(PackageCommand::Check { file }) => {
            let (answer, code) = crate::package::check(file);
            println!("{answer}");
            return Ok(code);
        }
        #[cfg(feature = "dev-approvals")]
        CtlCommand::Approval(ApprovalCommand::Decide {
            id,
            decision,
            grant_days,
            any_question,
        }) => {
            use delego_protocol::{ApprovalAnswer, ApprovalDecide};
            Message::ApprovalDecide(ApprovalDecide {
                approval_id: id.clone(),
                // ctl shows no confirmation; development builds accept its decisions anyway.
                confirmed_digest: None,
                decision: match decision {
                    Answer::Approve => ApprovalAnswer::Approve,
                    Answer::Deny => ApprovalAnswer::Deny,
                },
                grant_days: *grant_days,
                grant_scope: any_question.then_some(delego_protocol::GrantScope::AnyQuestion),
            })
        }
        CtlCommand::Grant(GrantCommand::List) => Message::GrantList(delego_protocol::GrantList {}),
        CtlCommand::Routine(RoutineCommand::Add { file }) => {
            Message::RoutineAdd(delego_protocol::RoutineAdd {
                routine: definition_in(file)?,
            })
        }
        CtlCommand::Routine(RoutineCommand::Update { id, file }) => {
            Message::RoutineUpdate(delego_protocol::RoutineUpdate {
                routine_id: id.clone(),
                routine: definition_in(file)?,
            })
        }
        CtlCommand::Routine(RoutineCommand::List) => {
            Message::RoutineList(delego_protocol::RoutineList {})
        }
        CtlCommand::Routine(RoutineCommand::Show { id }) => {
            Message::RoutineGet(delego_protocol::RoutineGet {
                routine_id: id.clone(),
            })
        }
        #[cfg(feature = "dev-approvals")]
        CtlCommand::Routine(RoutineCommand::Enable { id, version }) => {
            Message::RoutineEnable(delego_protocol::RoutineEnable {
                routine_id: id.clone(),
                version: *version,
                confirmed: None,
            })
        }
        CtlCommand::Routine(RoutineCommand::Disable { id }) => {
            Message::RoutineDisable(delego_protocol::RoutineDisable {
                routine_id: id.clone(),
            })
        }
        CtlCommand::Plan(PlanCommand::Add { file }) => Message::PlanAdd(delego_protocol::PlanAdd {
            plan: plan_in(file)?,
        }),
        CtlCommand::Plan(PlanCommand::Update { id, file }) => {
            Message::PlanUpdate(delego_protocol::PlanUpdate {
                plan_id: id.clone(),
                plan: plan_in(file)?,
            })
        }
        CtlCommand::Plan(PlanCommand::List) => Message::PlanList(delego_protocol::PlanList {}),
        CtlCommand::Plan(PlanCommand::Show { id }) => Message::PlanGet(delego_protocol::PlanGet {
            plan_id: id.clone(),
        }),
        CtlCommand::Plan(PlanCommand::Detail { run }) => {
            Message::PlanRunGet(delego_protocol::PlanRunGet {
                plan_run_id: run.clone(),
            })
        }
        #[cfg(feature = "dev-approvals")]
        CtlCommand::Plan(PlanCommand::Run { id, version, sync }) => {
            Message::PlanStart(delego_protocol::PlanStart {
                plan_id: id.clone(),
                version: *version,
                sync_id: sync.clone(),
                confirmed: None,
            })
        }
        CtlCommand::Plan(PlanCommand::Items { id, version, sync }) => {
            Message::PlanItemsPreview(delego_protocol::PlanItemsPreview {
                plan_id: id.clone(),
                version: *version,
                sync_id: sync.clone(),
            })
        }
        CtlCommand::Plan(PlanCommand::Stop { run }) => {
            Message::PlanStop(delego_protocol::PlanStop {
                plan_run_id: run.clone(),
            })
        }
        CtlCommand::Plan(PlanCommand::Retry { run, step }) => {
            Message::PlanRetry(delego_protocol::PlanRetry {
                plan_run_id: run.clone(),
                step: step.clone(),
            })
        }
        #[cfg(feature = "dev-fakes")]
        CtlCommand::Plan(PlanCommand::Propose {
            run,
            provider,
            model,
            model_script,
        }) => Message::PlanPropose(delego_protocol::PlanPropose {
            run_id: run.clone(),
            config: proposal_choices(provider, model, model_script.as_deref())?,
        }),
        #[cfg(not(feature = "dev-fakes"))]
        CtlCommand::Plan(PlanCommand::Propose {
            run,
            provider,
            model,
        }) => Message::PlanPropose(delego_protocol::PlanPropose {
            run_id: run.clone(),
            config: proposal_choices(provider, model, None)?,
        }),
        CtlCommand::Memory(MemoryCommand::List) => {
            Message::MemoryList(delego_protocol::MemoryList {})
        }
        #[cfg(feature = "dev-approvals")]
        CtlCommand::Memory(MemoryCommand::Keep {
            id,
            expires_days,
            newer,
            removed,
        }) => Message::MemoryKeep(delego_protocol::MemoryKeep {
            memory_item_id: id.clone(),
            expires_at_ms: days_from_now(*expires_days),
            newer_versions: newer.clone(),
            removals: removed.clone(),
            confirmed: None,
        }),
        CtlCommand::Memory(MemoryCommand::Reject { id }) => {
            Message::MemoryReject(delego_protocol::MemoryReject {
                memory_item_id: id.clone(),
            })
        }
        CtlCommand::Memory(MemoryCommand::FromNote { plan_run, seq }) => {
            Message::MemoryProposeNote(delego_protocol::MemoryProposeNote {
                plan_run_id: plan_run.clone(),
                seq: *seq,
            })
        }
        #[cfg(feature = "dev-approvals")]
        CtlCommand::Memory(MemoryCommand::Correct {
            id,
            statement,
            expires_days,
            newer,
            removed,
        }) => Message::MemoryCorrect(delego_protocol::MemoryCorrect {
            memory_item_id: id.clone(),
            statement: statement.clone(),
            expires_at_ms: days_from_now(*expires_days),
            newer_versions: newer.clone(),
            removals: removed.clone(),
            confirmed: None,
        }),
        CtlCommand::Grant(GrantCommand::Revoke { id }) => {
            Message::GrantRevoke(delego_protocol::GrantRevoke {
                grant_id: id.clone(),
            })
        }
        CtlCommand::Toolserver(ToolServerCommand::Add { name, url }) => {
            Message::ToolServerAdd(delego_protocol::ToolServerAdd {
                name: name.clone(),
                url: url.clone(),
                confirmed: None,
            })
        }
        CtlCommand::Toolserver(ToolServerCommand::List) => {
            Message::ToolServerList(delego_protocol::ToolServerList {})
        }
        CtlCommand::Toolserver(ToolServerCommand::Refresh { id }) => {
            Message::ToolServerRefresh(delego_protocol::ToolServerRefresh {
                server_id: id.clone(),
            })
        }
        CtlCommand::Toolserver(ToolServerCommand::Remove { id }) => {
            Message::ToolServerRemove(delego_protocol::ToolServerRemove {
                server_id: id.clone(),
            })
        }
        CtlCommand::Toolserver(ToolServerCommand::Review {
            id,
            tool,
            decision,
            class,
            digest,
            description,
        }) => Message::ToolReview(delego_protocol::ToolReview {
            server_id: id.clone(),
            tool: tool.clone(),
            decision: match decision {
                ToolChoice::Approve => delego_protocol::ToolDecision::Approve,
                ToolChoice::Refuse => delego_protocol::ToolDecision::Refuse,
            },
            digest: digest.clone(),
            class: class.clone(),
            description: description.clone(),
            confirmed: None,
        }),
        CtlCommand::Events(EventsCommand::Verify { stream, head }) => {
            Message::EventsVerify(EventsVerify {
                stream: stream.clone(),
                head: head
                    .as_deref()
                    .map(|bundle| head_of(bundle, stream))
                    .transpose()?,
            })
        }
        CtlCommand::Provider(ProviderCommand::Add {
            id,
            protocol,
            base_url,
            auth,
            credential,
            locality,
        }) => Message::ProviderAdd(ProviderAdd {
            provider_id: id.clone(),
            protocol: protocol.clone(),
            base_url: base_url.clone(),
            auth: auth.clone(),
            credential_ref: credential.clone(),
            locality: locality.clone(),
            // ctl has no native confirmation: Core takes this only in development builds.
            confirmed: None,
        }),
        CtlCommand::Provider(ProviderCommand::List) => Message::ProviderList(ProviderList {}),
        CtlCommand::Account(AccountCommand::Add {
            name,
            connector,
            destination,
        }) => Message::AccountAdd(AccountAdd {
            name: name.clone(),
            connector: connector.clone(),
            destination: destination.clone(),
            confirmed: None,
        }),
        CtlCommand::Account(AccountCommand::List) => Message::AccountList(AccountList {}),
        CtlCommand::Source(SourceCommand::Add {
            name,
            account,
            folder,
            class,
            branch,
        }) => Message::SourceAdd(SourceAdd {
            name: name.clone(),
            account_id: account.clone(),
            branch: branch.clone(),
            folder: folder.clone(),
            data_class: class.clone(),
            // ctl has no native confirmation: Core takes this only in development builds.
            confirmed: None,
        }),
        CtlCommand::Source(SourceCommand::List) => Message::SourceList(SourceList {}),
        CtlCommand::Source(SourceCommand::Show { id }) => Message::SourceGet(SourceGet {
            sync_source_id: id.clone(),
        }),
        CtlCommand::Source(SourceCommand::Sync { id }) => Message::SourceSync(SourceSync {
            sync_source_id: id.clone(),
        }),
        CtlCommand::Source(SourceCommand::Remove { id }) => Message::SourceRemove(SourceRemove {
            sync_source_id: id.clone(),
        }),
        CtlCommand::Account(AccountCommand::Show { id }) => Message::AccountGet(AccountGet {
            account_id: id.clone(),
        }),
        CtlCommand::Account(AccountCommand::Remove { id }) => {
            Message::AccountRemove(AccountRemove {
                account_id: id.clone(),
            })
        }
        CtlCommand::Agent(AgentCommand::List) => Message::AgentList(AgentList {}),
        CtlCommand::Agent(AgentCommand::Show { id }) => Message::AgentGet(AgentGet {
            agent_id: id.clone(),
        }),
        CtlCommand::Agent(AgentCommand::Add {
            name,
            skill,
            role,
            purpose,
            tools,
            provider,
            model,
            limits,
        }) => Message::AgentAdd(AgentAdd {
            name: name.clone(),
            role: role.clone(),
            purpose: purpose.clone(),
            skill_id: skill.clone(),
            tools: tools.clone(),
            model: agent_model(provider, model)?,
            limits: limits.limits()?,
        }),
        CtlCommand::Agent(AgentCommand::Update {
            id,
            name,
            role,
            purpose,
            tools,
            all_tools,
            provider,
            model,
            clear_model,
            limits,
        }) => Message::AgentUpdate(AgentUpdate {
            agent_id: id.clone(),
            name: name.clone(),
            role: role.clone(),
            purpose: purpose.clone(),
            tools: tools.clone(),
            all_tools: *all_tools,
            model: agent_model(provider, model)?,
            clear_model: *clear_model,
            limits: limits.limits()?,
        }),
        CtlCommand::Agent(AgentCommand::Retire { id }) => Message::AgentRetire(AgentRetire {
            agent_id: id.clone(),
        }),
        CtlCommand::Account(AccountCommand::Resume { id }) => {
            Message::AccountResume(AccountResume {
                account_id: id.clone(),
            })
        }
        CtlCommand::Provider(ProviderCommand::Show { id }) => Message::ProviderGet(ProviderGet {
            provider_id: id.clone(),
        }),
        CtlCommand::Provider(ProviderCommand::Models { id }) => {
            Message::ProviderModels(ProviderModels {
                provider_id: id.clone(),
            })
        }
        CtlCommand::Provider(ProviderCommand::Test { id, model }) => {
            Message::ProviderTest(ProviderTest {
                provider_id: id.clone(),
                model_id: model.clone(),
            })
        }
        CtlCommand::Provider(ProviderCommand::Enable { id }) => {
            Message::ProviderSetEnabled(ProviderSetEnabled {
                provider_id: id.clone(),
                enabled: true,
            })
        }
        CtlCommand::Provider(ProviderCommand::Disable { id }) => {
            Message::ProviderSetEnabled(ProviderSetEnabled {
                provider_id: id.clone(),
                enabled: false,
            })
        }
        CtlCommand::Provider(ProviderCommand::Remove { id }) => {
            Message::ProviderRemove(ProviderRemove {
                provider_id: id.clone(),
            })
        }
        CtlCommand::Provider(ProviderCommand::Resume { id }) => {
            Message::ProviderResume(delego_protocol::ProviderResume {
                provider_id: id.clone(),
            })
        }
        CtlCommand::Update(UpdateCommand::Show) => {
            Message::UpdateGet(delego_protocol::UpdateGet {})
        }
        CtlCommand::Key(KeyCommand::List) => {
            Message::CredentialList(delego_protocol::CredentialList {})
        }
        CtlCommand::Model(ModelCommand::Enable {
            provider,
            model,
            context_window,
        }) => Message::ModelEnable(ModelEnable {
            provider_id: provider.clone(),
            model_id: model.clone(),
            context_window: *context_window,
        }),
        CtlCommand::Model(ModelCommand::Qualify {
            provider,
            model,
            runs,
            pause_ms,
        }) => Message::ModelQualify(ModelQualify {
            provider_id: provider.clone(),
            model_id: model.clone(),
            runs: *runs,
            pause_ms: *pause_ms,
        }),
        // Paths go to Core whole: Core does not share this process's working directory.
        CtlCommand::Document(DocumentCommand::List) => Message::DocumentList(DocumentList {}),
        CtlCommand::Tool(ToolCommand::List) => Message::ToolList(ToolList {}),
        CtlCommand::Tool(ToolCommand::Disable { id }) => {
            Message::ToolDisable(delego_protocol::ToolDisable {
                tool_id: id.clone(),
            })
        }
        #[cfg(feature = "dev-approvals")]
        CtlCommand::Tool(ToolCommand::Enable { id }) => {
            Message::ToolEnable(delego_protocol::ToolEnable {
                tool_id: id.clone(),
                confirmed: None,
            })
        }
        CtlCommand::Document(DocumentCommand::Add { path, class }) => {
            Message::DocumentAdd(DocumentAdd {
                path: absolute(path)?,
                data_class: class.clone(),
            })
        }
        CtlCommand::Document(DocumentCommand::ReadAgain { id }) => {
            Message::DocumentReadAgain(delego_protocol::DocumentReadAgain {
                source_id: id.clone(),
            })
        }
        CtlCommand::Inbox(InboxCommand::Add { path }) => Message::InboxAdd(InboxAdd {
            path: absolute(path)?,
        }),
        CtlCommand::Backup(BackupCommand::Now { to }) => {
            Message::BackupMake(delego_protocol::BackupMake {
                to: to.as_deref().map(absolute).transpose()?,
            })
        }
        CtlCommand::Backup(BackupCommand::List) => {
            Message::BackupList(delego_protocol::BackupList {})
        }
        CtlCommand::Retention(RetentionCommand::Show) => {
            Message::RetentionGet(delego_protocol::RetentionGet {})
        }
        CtlCommand::Diagnostics { to } => {
            // Refused before Core is asked: a file is never written over.
            if let Some(to) = to
                && to.exists()
            {
                return Err(format!("{}: the file already exists", to.display()));
            }
            Message::DiagnosticsGet(delego_protocol::DiagnosticsGet {})
        }
        CtlCommand::Database(DatabaseCommand::Check) => {
            Message::DatabaseCheck(delego_protocol::DatabaseCheck {})
        }
        CtlCommand::Knowledge(KnowledgeCommand::Entities { kind, offset }) => {
            Message::KnowledgeEntityList(delego_protocol::KnowledgeEntityList {
                kind: kind.clone(),
                offset: *offset,
            })
        }
        CtlCommand::Knowledge(KnowledgeCommand::Review) => {
            Message::KnowledgeReview(delego_protocol::KnowledgeReview {})
        }
        CtlCommand::Knowledge(KnowledgeCommand::Related { document, run }) => {
            Message::KnowledgeRelated(delego_protocol::KnowledgeRelated {
                source_id: document.clone(),
                run_id: run.clone(),
            })
        }
        CtlCommand::Knowledge(KnowledgeCommand::Decision {
            action,
            ids,
            newer,
            removed,
            kind,
            from,
            to,
            kept,
            merged,
            proposal,
        }) => Message::KnowledgeDecisionPreview(delego_protocol::KnowledgeDecisionPreview {
            action: action.to_uppercase(),
            relation_version_ids: ids.clone(),
            newer_versions: newer.clone(),
            removals: removed.clone(),
            kind: kind.clone(),
            from: from.clone(),
            to: to.clone(),
            kept: kept.clone(),
            merged: merged.clone(),
            merge_proposal_id: proposal.clone(),
        }),
        #[cfg(feature = "dev-approvals")]
        CtlCommand::Knowledge(KnowledgeCommand::Confirm {
            ids,
            newer,
            removed,
        }) => Message::KnowledgeConfirm(delego_protocol::KnowledgeConfirm {
            relation_version_ids: ids.clone(),
            newer_versions: newer.clone(),
            removals: removed.clone(),
            confirmed: None,
        }),
        #[cfg(feature = "dev-approvals")]
        CtlCommand::Knowledge(KnowledgeCommand::Look {
            ids,
            newer,
            removed,
        }) => Message::KnowledgeLook(delego_protocol::KnowledgeLook {
            relation_version_ids: ids.clone(),
            newer_versions: newer.clone(),
            removals: removed.clone(),
            confirmed: None,
        }),
        #[cfg(feature = "dev-approvals")]
        CtlCommand::Knowledge(KnowledgeCommand::Correct {
            id,
            kind,
            from,
            to,
            newer,
            removed,
        }) => Message::KnowledgeCorrect(delego_protocol::KnowledgeCorrect {
            relation_version_id: id.clone(),
            kind: kind.clone(),
            from: from.clone(),
            to: to.clone(),
            newer_versions: newer.clone(),
            removals: removed.clone(),
            confirmed: None,
        }),
        CtlCommand::Knowledge(KnowledgeCommand::Reject { id }) => {
            Message::KnowledgeReject(delego_protocol::KnowledgeReject {
                relation_version_id: id.clone(),
            })
        }
        #[cfg(feature = "dev-approvals")]
        CtlCommand::Knowledge(KnowledgeCommand::Merge {
            kept,
            merged,
            proposal,
        }) => Message::KnowledgeMerge(delego_protocol::KnowledgeMerge {
            kept: kept.clone(),
            merged: merged.clone(),
            merge_proposal_id: proposal.clone(),
            confirmed: None,
        }),
        CtlCommand::Knowledge(KnowledgeCommand::MergeUndo { merged }) => {
            Message::KnowledgeMergeUndo(delego_protocol::KnowledgeMergeUndo {
                merged: merged.clone(),
            })
        }
        CtlCommand::Knowledge(KnowledgeCommand::MergeReject { proposal }) => {
            Message::KnowledgeMergeReject(delego_protocol::KnowledgeMergeReject {
                merge_proposal_id: proposal.clone(),
            })
        }
        CtlCommand::Knowledge(KnowledgeCommand::Entity { id }) => {
            Message::KnowledgeEntityShow(delego_protocol::KnowledgeEntityShow {
                entity_id: id.clone(),
            })
        }
        CtlCommand::Knowledge(KnowledgeCommand::Relations { entity }) => {
            Message::KnowledgeRelationList(delego_protocol::KnowledgeRelationList {
                entity_id: entity.clone(),
            })
        }
        CtlCommand::Knowledge(KnowledgeCommand::Relation { id }) => {
            Message::KnowledgeRelationShow(delego_protocol::KnowledgeRelationShow {
                relation_id: id.clone(),
            })
        }
        CtlCommand::Knowledge(KnowledgeCommand::Schemas) => {
            Message::KnowledgeSchemaList(delego_protocol::KnowledgeSchemaList {})
        }
        CtlCommand::Knowledge(KnowledgeCommand::Schema(KnowledgeSchemaCommand::Add { file })) => {
            Message::KnowledgeSchemaAdd(delego_protocol::KnowledgeSchemaAdd {
                path: absolute(file)?,
            })
        }
        CtlCommand::Knowledge(KnowledgeCommand::Schema(KnowledgeSchemaCommand::Enable {
            digest,
        })) => Message::KnowledgeSchemaEnable(delego_protocol::KnowledgeSchemaEnable {
            digest: digest.clone(),
        }),
        CtlCommand::Knowledge(KnowledgeCommand::Preview { source, maps }) => {
            Message::KnowledgeImportPreview(delego_protocol::KnowledgeImportPreview {
                source_id: source.clone(),
                maps: match maps {
                    Some(file) => import_maps_in(file)?,
                    None => Vec::new(),
                },
            })
        }
        #[cfg(feature = "dev-approvals")]
        CtlCommand::Knowledge(KnowledgeCommand::Import { source, maps }) => {
            Message::KnowledgeImport(delego_protocol::KnowledgeImport {
                source_id: source.clone(),
                maps: import_maps_in(maps)?,
                confirmed: None,
            })
        }
        CtlCommand::Relations(RelationsCommand::Show { kind, id }) => {
            Message::RelationsNeighbourhood(delego_protocol::RelationsNeighbourhood {
                kind: kind.to_uppercase(),
                id: id.clone(),
            })
        }
        CtlCommand::Retention(RetentionCommand::Set { rule }) => {
            let run_content = match rule.as_str() {
                "30" | "90" | "365" => format!("DAYS_{rule}"),
                "never" => "NEVER".to_string(),
                _ => {
                    return Err(format!(
                        "`{rule}` is not a retention rule: 30, 90, 365 or never"
                    ));
                }
            };
            Message::RetentionSet(delego_protocol::RetentionSet { run_content })
        }
        CtlCommand::Backup(BackupCommand::Verify { folder }) => {
            Message::BackupVerify(delego_protocol::BackupVerify {
                backup_id: None,
                folder: Some(absolute(folder)?),
            })
        }
        CtlCommand::Skill(SkillCommand::Import { path }) => Message::SkillImport(SkillImport {
            path: absolute(path)?,
        }),
        CtlCommand::Skill(SkillCommand::List) => Message::SkillList(SkillList {}),
        CtlCommand::DataPolicy(DataPolicyCommand::Show) => Message::DataPolicyGet(DataPolicyGet {}),
        CtlCommand::Watchlist(WatchlistCommand::Show) => Message::WatchlistGet(WatchlistGet {}),
        CtlCommand::Watchlist(WatchlistCommand::Set { items }) => {
            let mut pinned = Vec::new();
            for item in items {
                let (kind, id) = item
                    .split_once(':')
                    .ok_or_else(|| format!("`{item}`: an item is `<kind>:<id>`"))?;
                pinned.push(WatchedItem {
                    kind: kind.to_string(),
                    id: id.to_string(),
                });
            }
            Message::WatchlistSet(WatchlistSet { items: pinned })
        }
        CtlCommand::Artifact(ArtifactCommand::List) => Message::ArtifactList(ArtifactList {}),
        CtlCommand::Artifact(ArtifactCommand::Show { id }) => Message::ArtifactGet(ArtifactGet {
            artifact_id: id.clone(),
        }),
        CtlCommand::Passage(PassageCommand::Show { source_id, passage }) => {
            Message::PassageGet(PassageGet {
                source_id: source_id.clone(),
                passage: *passage,
            })
        }
        CtlCommand::DataPolicy(DataPolicyCommand::Set { class, localities }) => {
            Message::DataPolicySet(DataPolicySet {
                data_class: class.clone(),
                localities: localities.clone(),
                confirmed: None,
            })
        }
        CtlCommand::Skill(SkillCommand::Enable { digest }) => Message::SkillEnable(SkillEnable {
            digest: digest.clone(),
        }),
        CtlCommand::Skill(SkillCommand::Write { file }) => {
            let text =
                std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
            Message::SkillWrite(
                serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?,
            )
        }
        CtlCommand::Skill(SkillCommand::Trial { file }) => {
            let text =
                std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
            Message::SkillTrial(
                serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?,
            )
        }
    };
    let watching = matches!(message, Message::RunWatch(_));
    let mut pipe = connect(&paths).await?;
    write_envelope(&mut pipe, &request(message))
        .await
        .map_err(|e| e.to_string())?;
    loop {
        let answer = read_envelope(&mut pipe)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("Core closed the connection")?;
        println!("{}", to_json(&answer).map_err(|e| e.to_string())?);
        if let (CtlCommand::Diagnostics { to: Some(to) }, Message::DiagnosticsState(state)) =
            (&command, &answer.message)
        {
            write_new(to, &delego_client::diagnostics::file_bytes(state))?;
        }
        match &answer.message {
            Message::Error(_) => return Ok(1),
            Message::DatabaseChecked(checked) if !checked.ok => return Ok(1),
            Message::ProviderTested(tested) if !tested.ok => return Ok(1),
            Message::ProviderModelList(listed) if listed.error.is_some() => return Ok(1),
            Message::RunChecked(checked) if !checked.passed => return Ok(1),
            Message::BackupVerified(verified) if !verified.ok => return Ok(1),
            Message::EventsVerified(verified) if verified.broken.is_some() => return Ok(1),
            Message::RunEvents(events) if watching && !events.finished => continue,
            _ => return Ok(0),
        }
    }
}
