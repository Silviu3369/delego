//! The desktop shell's command surface (M3 T3.2, gate Q8).
//!
//! The WebView is untrusted (ADR-008): every call it makes is treated as if an attacker wrote
//! it. A call names one of [`COMMANDS`] and carries its arguments as a JSON object; it becomes
//! exactly one protocol message, or it is rejected here and nothing reaches Core. Core checks
//! the message again; this surface only makes sure that what reaches Core is well-formed, small
//! and of a command the shell offers.
//!
//! The checks, in order: the command is listed; the arguments are a JSON object; they parse as
//! the protocol body of that command, which rejects unknown fields and wrong types; every text
//! field passes its rule ([`check_identifier`], [`check_url`], [`check_free_text`]); the whole
//! message is at most [`MAX_ARGUMENT_BYTES`]. An answer reaches the WebView only if it is of the
//! kind the command expects, or Core's typed error.
//!
//! Watching a run (T3.3) is the one subscription: [`watch`] passes the run's events to a sink
//! (the desktop's Tauri channel) and resumes after a lost connection from the last event it
//! passed on.
//!
//! Not on this surface, on purpose: deciding an approval (T3.4, completed in a native
//! confirmation), anything that names a file (T3.7, chosen in a native dialog), anything with a
//! key (T3.8), and the worker's messages.

use crate::wire::{WireError, read_envelope, request, write_envelope};
use crate::{CoreLink, LinkError};
use delego_protocol::{
    ApprovalList, DataPolicyGet, DataPolicySet, Envelope, ErrorBody, EventsVerify, HealthGet,
    Message, ModelEnable, ModelQualify, ProviderAdd, ProviderList, ProviderModels,
    ProviderSetEnabled, ProviderTest, RunCancel, RunCheck, RunEvents, RunGet, RunList, RunWatch,
    SkillEnable, SkillList, TaskSubmit,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::time::Duration;

/// Every command the shell offers the WebView, in the order the screens use them. The desktop
/// registers exactly these and its capability grants exactly these (the Q8 tests check both).
pub const COMMANDS: &[&str] = &[
    "health",
    "task_submit",
    "run_get",
    "run_cancel",
    "run_check",
    "run_list",
    "run_watch",
    "approval_list",
    "events_verify",
    "provider_list",
    "provider_add",
    "provider_set_enabled",
    "provider_models",
    "provider_test",
    "model_enable",
    "model_qualify",
    "skill_list",
    "skill_enable",
    "data_policy_get",
    "data_policy_set",
];

/// The largest message a call may become, in bytes of JSON. Far below the pipe's 4 MiB: the
/// WebView sends goals, ids and small configurations, never documents.
pub const MAX_ARGUMENT_BYTES: usize = 64 * 1024;
/// Ids, names, classes, digests, credential references: printable ASCII, no spaces.
pub const MAX_IDENTIFIER_CHARS: usize = 256;
pub const MAX_URL_CHARS: usize = 2048;
/// A task's goal: any text without control characters except line breaks and tabs.
pub const MAX_GOAL_CHARS: usize = 8000;
/// The localities of one data class: LOCAL, LAN, REMOTE.
pub const MAX_LOCALITIES: usize = 3;

/// Why a call got no answer, as the WebView receives it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Rejection {
    /// `unknown_command`, `invalid_argument`, `refused_server`, `core_unavailable`,
    /// `connection_failed`, `unexpected_answer`, or one of Core's error codes.
    pub code: String,
    pub message: String,
}

impl Rejection {
    fn new(code: &str, message: impl Into<String>) -> Rejection {
        Rejection {
            code: code.to_string(),
            message: message.into(),
        }
    }

    fn invalid(message: impl Into<String>) -> Rejection {
        Rejection::new("invalid_argument", message)
    }
}

/// A call that passed every check: the message to send and the kind of answer it expects.
#[derive(Clone, Debug, PartialEq)]
pub struct Prepared {
    pub message: Message,
    pub answer_kind: &'static str,
}

/// Turns one call of the WebView into the message it asks for, or rejects it.
pub fn prepare(command: &str, args: Value) -> Result<Prepared, Rejection> {
    if !COMMANDS.contains(&command) {
        return Err(Rejection::new(
            "unknown_command",
            format!("the shell has no command `{}`", shorten(command)),
        ));
    }
    if !args.is_object() {
        return Err(Rejection::invalid("the arguments must be a JSON object"));
    }
    let (message, answer_kind) = match command {
        "health" => (
            Message::HealthGet(parse::<HealthGet>(args)?),
            "health.status",
        ),
        "task_submit" => {
            let task: TaskSubmit = parse(args)?;
            check_free_text("goal", &task.goal, MAX_GOAL_CHARS)?;
            if !task.config.is_object() {
                return Err(Rejection::invalid("config must be a JSON object"));
            }
            if !(task.acceptance.is_object() || task.acceptance.is_null()) {
                return Err(Rejection::invalid("acceptance must be a JSON object"));
            }
            if task.deadline_at_ms.is_some_and(|at| at < 0) {
                return Err(Rejection::invalid("deadline_at_ms must not be negative"));
            }
            (Message::TaskSubmit(task), "task.submitted")
        }
        "run_get" => {
            let get: RunGet = parse(args)?;
            check_identifier("run_id", &get.run_id)?;
            (Message::RunGet(get), "run.state")
        }
        "run_cancel" => {
            let cancel: RunCancel = parse(args)?;
            check_identifier("run_id", &cancel.run_id)?;
            (Message::RunCancel(cancel), "run.cancel_requested")
        }
        "run_check" => {
            let check: RunCheck = parse(args)?;
            check_identifier("run_id", &check.run_id)?;
            (Message::RunCheck(check), "run.checked")
        }
        "run_list" => (Message::RunList(parse::<RunList>(args)?), "run.listing"),
        "run_watch" => {
            let watch: RunWatch = parse(args)?;
            check_identifier("run_id", &watch.run_id)?;
            if watch.after_gseq < 0 {
                return Err(Rejection::invalid("after_gseq must not be negative"));
            }
            (Message::RunWatch(watch), "run.events")
        }
        "approval_list" => (
            Message::ApprovalList(parse::<ApprovalList>(args)?),
            "approval.pending",
        ),
        "events_verify" => {
            let verify: EventsVerify = parse(args)?;
            check_identifier("stream", &verify.stream)?;
            (Message::EventsVerify(verify), "events.verified")
        }
        "provider_list" => (
            Message::ProviderList(parse::<ProviderList>(args)?),
            "provider.listing",
        ),
        "provider_add" => {
            let add: ProviderAdd = parse(args)?;
            check_identifier("provider_id", &add.provider_id)?;
            check_identifier("protocol", &add.protocol)?;
            check_url("base_url", &add.base_url)?;
            check_identifier("auth", &add.auth)?;
            if let Some(reference) = &add.credential_ref {
                check_identifier("credential_ref", reference)?;
            }
            if let Some(locality) = &add.locality {
                check_identifier("locality", locality)?;
            }
            (Message::ProviderAdd(add), "provider.added")
        }
        "provider_set_enabled" => {
            let set: ProviderSetEnabled = parse(args)?;
            check_identifier("provider_id", &set.provider_id)?;
            (Message::ProviderSetEnabled(set), "provider.updated")
        }
        "provider_models" => {
            let models: ProviderModels = parse(args)?;
            check_identifier("provider_id", &models.provider_id)?;
            (Message::ProviderModels(models), "provider.model_list")
        }
        "provider_test" => {
            let test: ProviderTest = parse(args)?;
            check_identifier("provider_id", &test.provider_id)?;
            check_identifier("model_id", &test.model_id)?;
            (Message::ProviderTest(test), "provider.tested")
        }
        "model_enable" => {
            let enable: ModelEnable = parse(args)?;
            check_identifier("provider_id", &enable.provider_id)?;
            check_identifier("model_id", &enable.model_id)?;
            (Message::ModelEnable(enable), "model.enabled")
        }
        "model_qualify" => {
            let qualify: ModelQualify = parse(args)?;
            check_identifier("provider_id", &qualify.provider_id)?;
            check_identifier("model_id", &qualify.model_id)?;
            (Message::ModelQualify(qualify), "model.qualified")
        }
        "skill_list" => (
            Message::SkillList(parse::<SkillList>(args)?),
            "skill.listing",
        ),
        "skill_enable" => {
            let enable: SkillEnable = parse(args)?;
            check_identifier("digest", &enable.digest)?;
            (Message::SkillEnable(enable), "skill.enabled")
        }
        "data_policy_get" => (
            Message::DataPolicyGet(parse::<DataPolicyGet>(args)?),
            "data_policy.state",
        ),
        "data_policy_set" => {
            let set: DataPolicySet = parse(args)?;
            check_identifier("data_class", &set.data_class)?;
            if set.localities.len() > MAX_LOCALITIES {
                return Err(Rejection::invalid(format!(
                    "localities: at most {MAX_LOCALITIES}"
                )));
            }
            for locality in &set.localities {
                check_identifier("localities", locality)?;
            }
            (Message::DataPolicySet(set), "data_policy.state")
        }
        // Listed in COMMANDS but without a mapping: a mistake in this file, refused all the same.
        other => {
            return Err(Rejection::new(
                "unknown_command",
                format!("`{other}` has no mapping"),
            ));
        }
    };
    check_size(&message)?;
    Ok(Prepared {
        message,
        answer_kind,
    })
}

/// What reaches the WebView from Core's answer: `{"kind", "body"}` of the expected kind, or
/// Core's typed error as a rejection. Anything else is withheld.
pub fn answer(prepared: &Prepared, answer: &Envelope) -> Result<Value, Rejection> {
    if let Message::Error(error) = &answer.message {
        return Err(core_rejection(error));
    }
    if answer.message.kind() != prepared.answer_kind {
        return Err(Rejection::new(
            "unexpected_answer",
            format!(
                "Core answered `{}` where `{}` was expected",
                answer.message.kind(),
                prepared.answer_kind
            ),
        ));
    }
    let body = answer.message.body().map_err(|error| {
        Rejection::new("unexpected_answer", format!("unreadable answer: {error}"))
    })?;
    Ok(serde_json::json!({"kind": answer.message.kind(), "body": body}))
}

/// One call, end to end: checked here, sent through the link, its answer checked.
pub async fn call(link: &CoreLink, command: &str, args: Value) -> Result<Value, Rejection> {
    if command == "run_watch" {
        return Err(Rejection::new(
            "unknown_command",
            "`run_watch` is a subscription: it needs a channel for its events",
        ));
    }
    let prepared = prepare(command, args)?;
    let envelope = link
        .request(prepared.message.clone())
        .await
        .map_err(link_rejection)?;
    answer(&prepared, &envelope)
}

/// How many times in a row a watch may lose its connection before any event arrives, before it
/// stops: a Core that accepts and closes at once must not make the shell spin.
const MAX_LOSSES_IN_A_ROW: u32 = 10;
const FIRST_RESUME_PAUSE: Duration = Duration::from_millis(100);
const LONGEST_RESUME_PAUSE: Duration = Duration::from_secs(2);

/// Passes a run's events to `sink`, in order, as they are recorded (T3.3, architecture.md
/// §10.4): `run.events` batches (first the replay of every event after `after_gseq`, then each
/// new batch), `link.lost` when the connection to Core breaks, and `link.resumed` when the
/// watch continues, asking Core again from the last event it passed on, so no event is lost or
/// passed on twice. The link starts Core again if it stopped.
///
/// Ends with `{"finished": true, "after_gseq"}` when the run has finished, with
/// `{"finished": false, "after_gseq"}` when `sink` returns false (the window went away), or
/// with a rejection: Core's error, a refused server, Core unreachable for longer than the link
/// waits, or too many losses in a row. A window that gets a rejection watches again later with
/// the last `after_gseq` it saw.
pub async fn watch(
    link: &CoreLink,
    args: Value,
    sink: &mut (dyn FnMut(Value) -> bool + Send),
) -> Result<Value, Rejection> {
    let prepared = prepare("run_watch", args)?;
    let Message::RunWatch(asked) = prepared.message else {
        return Err(Rejection::new(
            "internal",
            "run_watch prepared another message",
        ));
    };
    let mut after = asked.after_gseq;
    let mut losses = 0;
    let mut pause = FIRST_RESUME_PAUSE;
    loop {
        let mut pipe = link.connect().await.map_err(link_rejection)?;
        if losses > 0 && !sink(json!({"kind": "link.resumed", "body": {"after_gseq": after}})) {
            return Ok(json!({"finished": false, "after_gseq": after}));
        }
        let sent = request(Message::RunWatch(RunWatch {
            run_id: asked.run_id.clone(),
            after_gseq: after,
        }));
        let mut connected = write_envelope(&mut pipe, &sent).await.is_ok();
        while connected {
            let envelope = match read_envelope(&mut pipe).await {
                Ok(Some(envelope)) => envelope,
                Ok(None) | Err(WireError::Io(_)) => {
                    connected = false;
                    continue;
                }
                Err(WireError::Protocol(error)) => {
                    return Err(Rejection::new(
                        "unexpected_answer",
                        format!("unreadable answer: {error}"),
                    ));
                }
            };
            if envelope.corr != sent.id && !envelope.corr.is_nil() {
                continue;
            }
            let batch = match envelope.message {
                Message::RunEvents(batch) => batch,
                Message::Error(error) => return Err(core_rejection(&error)),
                other => {
                    return Err(Rejection::new(
                        "unexpected_answer",
                        format!(
                            "Core answered `{}` where `run.events` was expected",
                            other.kind()
                        ),
                    ));
                }
            };
            losses = 0;
            pause = FIRST_RESUME_PAUSE;
            // Core sends only events after `after`; anything else would be passed on twice.
            let fresh: Vec<_> = batch
                .events
                .into_iter()
                .filter(|e| e.gseq > after)
                .collect();
            if let Some(last) = fresh.last() {
                after = last.gseq;
            }
            if !fresh.is_empty() || batch.finished {
                let body = serde_json::to_value(RunEvents {
                    run_id: batch.run_id,
                    events: fresh,
                    finished: batch.finished,
                })
                .map_err(|error| Rejection::new("internal", error.to_string()))?;
                if !sink(json!({"kind": "run.events", "body": body})) {
                    return Ok(json!({"finished": false, "after_gseq": after}));
                }
            }
            if batch.finished {
                return Ok(json!({"finished": true, "after_gseq": after}));
            }
        }
        // The connection broke: say so, then reconnect and resume after the last event passed on.
        losses += 1;
        if losses > MAX_LOSSES_IN_A_ROW {
            return Err(Rejection::new(
                "connection_failed",
                format!("the connection to Core broke {MAX_LOSSES_IN_A_ROW} times in a row"),
            ));
        }
        if !sink(json!({"kind": "link.lost", "body": {"reason": "the connection to Core broke"}})) {
            return Ok(json!({"finished": false, "after_gseq": after}));
        }
        tokio::time::sleep(pause).await;
        pause = (pause * 2).min(LONGEST_RESUME_PAUSE);
    }
}

/// Core's typed error, as the WebView receives it.
fn core_rejection(error: &ErrorBody) -> Rejection {
    let code = serde_json::to_value(error.code)
        .ok()
        .and_then(|code| code.as_str().map(str::to_string))
        .unwrap_or_else(|| "internal".to_string());
    Rejection {
        code,
        message: error.message.clone(),
    }
}

fn link_rejection(error: LinkError) -> Rejection {
    let code = match &error {
        LinkError::Refused(_) => "refused_server",
        LinkError::Unavailable(_) => "core_unavailable",
        LinkError::Wire(_) => "connection_failed",
    };
    Rejection::new(code, error.to_string())
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T, Rejection> {
    serde_json::from_value(args).map_err(|error| Rejection::invalid(error.to_string()))
}

fn check_size(message: &Message) -> Result<(), Rejection> {
    let body = message
        .body()
        .map_err(|error| Rejection::invalid(error.to_string()))?;
    let bytes = serde_json::to_vec(&body)
        .map_err(|error| Rejection::invalid(error.to_string()))?
        .len();
    if bytes > MAX_ARGUMENT_BYTES {
        return Err(Rejection::invalid(format!(
            "the arguments are {bytes} bytes; at most {MAX_ARGUMENT_BYTES}"
        )));
    }
    Ok(())
}

/// An id, a name, a class, a digest or a credential reference: 1 to 256 printable ASCII
/// characters, no spaces.
pub fn check_identifier(field: &str, value: &str) -> Result<(), Rejection> {
    check_ascii(field, value, MAX_IDENTIFIER_CHARS)
}

/// A provider's base URL: 1 to 2048 printable ASCII characters, no spaces. Its scheme and
/// address are checked by the model gateway when it connects (security.md §9).
pub fn check_url(field: &str, value: &str) -> Result<(), Rejection> {
    check_ascii(field, value, MAX_URL_CHARS)
}

fn check_ascii(field: &str, value: &str, max: usize) -> Result<(), Rejection> {
    if value.is_empty() || value.len() > max {
        return Err(Rejection::invalid(format!(
            "{field}: 1 to {max} characters"
        )));
    }
    if !value.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(Rejection::invalid(format!(
            "{field}: printable ASCII characters only, no spaces"
        )));
    }
    Ok(())
}

/// Text a person wrote: 1 to `max` characters, no control characters except line breaks and
/// tabs (no escape sequences, no NUL).
pub fn check_free_text(field: &str, value: &str, max: usize) -> Result<(), Rejection> {
    let chars = value.chars().count();
    if value.trim().is_empty() || chars > max {
        return Err(Rejection::invalid(format!(
            "{field}: 1 to {max} characters"
        )));
    }
    if value
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(Rejection::invalid(format!(
            "{field}: no control characters except line breaks and tabs"
        )));
    }
    Ok(())
}

/// At most 64 characters of untrusted text, for messages.
fn shorten(text: &str) -> String {
    let short: String = text.chars().take(64).filter(|c| !c.is_control()).collect();
    if text.chars().count() > 64 {
        format!("{short}…")
    } else {
        short
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_listed_command_has_a_mapping() {
        for command in COMMANDS {
            let rejection = prepare(command, json!({"surely_not_a_field": 1}));
            assert_ne!(
                rejection.map_err(|r| r.code),
                Err("unknown_command".to_string()),
                "{command}"
            );
        }
    }

    #[test]
    fn identifiers_are_printable_ascii_without_spaces() {
        assert!(check_identifier("id", "delego/provider/local").is_ok());
        assert!(check_identifier("id", "sha256:0123abcd").is_ok());
        for bad in ["", " ", "a b", "a\u{0}b", "é", "a\u{1b}b", &"x".repeat(257)] {
            assert!(check_identifier("id", bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn free_text_keeps_line_breaks_and_tabs_only() {
        assert!(check_free_text("goal", "Line one\nline two\tend. Ünïcode ok", 100).is_ok());
        for bad in [
            "",
            "   \n",
            "a\u{0}b",
            "a\u{1b}[2Jb",
            "a\u{85}b",
            "a\u{7f}b",
        ] {
            assert!(check_free_text("goal", bad, 100).is_err(), "{bad:?}");
        }
        assert!(check_free_text("goal", &"y".repeat(101), 100).is_err());
    }

    #[test]
    fn an_unknown_command_is_named_shortly_and_without_control_characters() {
        let long = format!("{}\u{1b}[2J", "c".repeat(500));
        let rejection = prepare(&long, json!({})).expect_err("unknown");
        assert_eq!(rejection.code, "unknown_command");
        assert!(
            rejection.message.chars().count() < 120,
            "{}",
            rejection.message
        );
        assert!(!rejection.message.contains('\u{1b}'));
    }
}
