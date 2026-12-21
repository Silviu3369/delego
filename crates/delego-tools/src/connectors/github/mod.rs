//! The repository connector (M4, W2): it publishes one artifact version as a new file of the
//! account's one repository on GitHub. The only module that names its service (ADR-027
//! amendment). Facts from GitHub's REST documentation, read 13 Nov 2026 (`sources.md`).
//!
//! Invariants protected here:
//! - **Where:** only the account's repository, which the dispatcher gives as the action's
//!   destination (never the model or content), and only at a path derived from the operation:
//!   `delego/<idempotency key>/<file name>`. The model names an artifact, nothing else.
//! - **What:** exactly the bytes of the artifact version the action digest binds, read back from
//!   the content store and checked against its hash before sending.
//! - **Once:** the file is created without `sha`, so a path that exists is never overwritten
//!   (GitHub refuses it); a second create of the same operation therefore finds the first one,
//!   which is looked up, never written again.
//! - **No guess:** an answer that leaves the outcome open (a timeout, a lost connection, a server
//!   error after sending) is ambiguous, and the operation is reconciled by reading the path:
//!   [`Tool::query`] finds the same bytes (it happened), nothing in a repository it can see (it
//!   did not), or anything else (still unknown).
//! - **The account:** a refusal a new token can fix, answered before anything was written (401:
//!   the token refused; 403 that is not a rate limit: a permission missing; 404: the repository
//!   not visible to the token), is an account failure: the operation waits for the person's new
//!   token, then needs a new decision (ADR-033). Any other 4xx is definite.
//! - **Egress:** HTTPS to GitHub's API on the internet only, through the model gateway's one
//!   reviewed client (security.md §11: no proxy, addresses checked when connecting, redirects
//!   within the origin, bounded sizes and times). The token goes only in the `Authorization`
//!   header, which is never logged, and never into a receipt or a failure text.

#[cfg(feature = "dev-fakes")]
mod fake;
mod read;

#[cfg(feature = "dev-fakes")]
pub use fake::{FakeChange, FakeRepository, Lies, RepositoryFault, SeenRequest};
pub use read::{
    FileRead, FolderTree, Head, HeadAt, ReadStop, Reading, RepositoryReader, TREE_ANSWER_BYTES,
    reader_limits,
};

use super::ConnectorInfo;
use super::base64;
use crate::tool::{
    BoxFuture, DispatchToken, QueryOutcome, Tool, ToolDescriptor, ToolFailure, ToolInvocation,
    ToolOutcome,
};
use delego_artifacts::store::{ArtifactRecord, ContentStore, Kind};
use delego_domain::{Locality, SideEffectClass};
#[cfg(feature = "dev-fakes")]
use delego_models::egress::Lookup;
use delego_models::egress::{
    EgressError, EgressLimits, EgressRules, HttpClient, HttpRequest, Method, SystemLookup,
};
use delego_secrets::Secret;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::Duration;

pub(super) const CONNECTOR: ConnectorInfo = ConnectorInfo {
    id: "github.contents",
    label: "GitHub repository: create files",
    destination_label: "Repository (owner/name)",
    tool: TOOL_ID,
    check_destination: check_repository,
    syncs_folders: true,
};

/// The tool's id: named by what it does (skills name it), not by its service.
pub const TOOL_ID: &str = "repository.publish";
/// GitHub's REST API.
const API: &str = "https://api.github.com";
/// The API version the connector pins (`X-GitHub-Api-Version`).
const API_VERSION: &str = "2026-03-10";
/// The folder of every file Delego publishes.
const FOLDER: &str = "delego";

/// The longest owner name Delego accepts, and the longest repository name.
const MAX_OWNER: usize = 39;
const MAX_REPOSITORY: usize = 100;

/// A repository as `owner/name`. Delego's own rule, narrower than the service may allow: the
/// owner is letters, digits and single inner hyphens (at most 39 characters); the name is
/// letters, digits, `.`, `_` and `-` (at most 100), and not `.` or `..`. Anything else is
/// refused, never corrected, so the destination shown is the one written to.
fn check_repository(destination: &str) -> Result<(), String> {
    let refused = || {
        Err(format!(
            "repository `{destination}`: owner/name, the owner letters, digits and inner hyphens \
             (at most {MAX_OWNER}), the name letters, digits, `.`, `_` and `-` (at most {MAX_REPOSITORY})"
        ))
    };
    let Some((owner, name)) = destination.split_once('/') else {
        return refused();
    };
    let owner_ok = !owner.is_empty()
        && owner.len() <= MAX_OWNER
        && owner.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        && !owner.starts_with('-')
        && !owner.ends_with('-')
        && !owner.contains("--");
    let name_ok = !name.is_empty()
        && name.len() <= MAX_REPOSITORY
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && name != "."
        && name != "..";
    if owner_ok && name_ok {
        Ok(())
    } else {
        refused()
    }
}

/// The file's name: the last segment of the artifact's path, with anything but letters, digits,
/// `.`, `_` and `-` replaced by `_`; `artifact` if nothing is left.
fn file_name(artifact: &ArtifactRecord) -> String {
    let last = artifact.path_id.rsplit('/').next().unwrap_or("");
    let name: String = last
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if name.is_empty() || name.chars().all(|c| c == '.') {
        "artifact".to_string()
    } else {
        name
    }
}

/// Where an operation's file goes: from the operation's idempotency key, never from the model.
fn file_path(idempotency_key: &str, artifact: &ArtifactRecord) -> String {
    format!("{FOLDER}/{idempotency_key}/{}", file_name(artifact))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Text for a commit message: no control characters, at most 200 characters.
fn plain(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(200).collect()
}

/// The egress limits of a connector call: small files, answers in a minute.
pub fn connector_limits() -> EgressLimits {
    EgressLimits {
        connect: Duration::from_secs(10),
        first_byte: Duration::from_secs(60),
        idle: Duration::from_secs(60),
        total: Duration::from_secs(120),
        max_request_bytes: 8 * 1024 * 1024,
        max_response_bytes: 8 * 1024 * 1024,
        max_redirects: 3,
    }
}

/// The tool [`TOOL_ID`] (R3): publishes one artifact version as a new file of the account's
/// repository.
pub struct RepositoryPublish {
    store: Arc<ContentStore>,
    client: HttpClient,
    api: String,
}

/// What an operation's call is about, once its inputs are checked.
struct Target<'a> {
    repository: &'a str,
    path: String,
    artifact: &'a ArtifactRecord,
    token: &'a Secret,
}

/// What the file at an operation's path is, when read back.
enum Found {
    /// The artifact's bytes: the effect happened; the receipt from the file's record.
    Same(Value),
    /// Other bytes.
    Other,
    /// No file, in a repository the token can see.
    Absent,
    /// Could not be told.
    Unknown,
}

impl RepositoryPublish {
    /// The tool as Delego runs it: HTTPS to GitHub's API on the internet only.
    pub fn new(store: Arc<ContentStore>) -> Result<Self, String> {
        let client = HttpClient::new(
            EgressRules::https(&[Locality::Remote]),
            connector_limits(),
            Arc::new(SystemLookup),
        )
        .map_err(|error| error.to_string())?;
        Ok(RepositoryPublish {
            store,
            client,
            api: API.to_string(),
        })
    }

    /// The same tool against another API address with its own rules, limits and name
    /// resolution: development builds and tests only (a fake repository on loopback).
    #[cfg(feature = "dev-fakes")]
    pub fn with_api(
        store: Arc<ContentStore>,
        api: &str,
        rules: EgressRules,
        limits: EgressLimits,
        lookup: Arc<dyn Lookup>,
    ) -> Result<Self, String> {
        let client = HttpClient::new(rules, limits, lookup).map_err(|error| error.to_string())?;
        Ok(RepositoryPublish {
            store,
            client,
            api: api.trim_end_matches('/').to_string(),
        })
    }

    /// The checked inputs of a call: the account's repository, one artifact, the token.
    fn target<'a>(&self, invocation: &ToolInvocation<'a>) -> Result<Target<'a>, String> {
        let repository = invocation
            .destination
            .ok_or("the account names no repository")?;
        check_repository(repository)?;
        let [artifact] = invocation.artifacts else {
            return Err("exactly one artifact is published per call".to_string());
        };
        let token = invocation
            .credential
            .ok_or("the account has no token; enter it in Connections, Accounts")?;
        Ok(Target {
            repository,
            path: file_path(invocation.idempotency_key, artifact),
            artifact,
            token,
        })
    }

    fn request(&self, method: Method, url: String, token: &Secret, body: Vec<u8>) -> HttpRequest {
        let mut headers = vec![
            (
                "Accept".to_string(),
                "application/vnd.github+json".to_string(),
            ),
            (
                "Authorization".to_string(),
                format!("Bearer {}", token.expose()),
            ),
            ("X-GitHub-Api-Version".to_string(), API_VERSION.to_string()),
        ];
        if method == Method::Put {
            headers.push(("Content-Type".to_string(), "application/json".to_string()));
        }
        HttpRequest {
            method,
            url,
            headers,
            body,
        }
    }

    fn contents_url(&self, repository: &str, path: &str) -> String {
        format!("{}/repos/{repository}/contents/{path}", self.api)
    }

    /// The receipt of a file found at the target's path, from the service's file record.
    fn receipt(target: &Target<'_>, file: &Value, commit: Option<&str>, by: &str) -> Value {
        json!({
            "repository": target.repository,
            "path": target.path,
            "commit": commit,
            "blob": file["sha"].as_str(),
            "size": file["size"].as_u64(),
            "address": file["html_url"].as_str(),
            "artifact_id": target.artifact.id,
            "artifact_version": target.artifact.version,
            "artifact_sha256": hex(&target.artifact.sha256),
            "api_version": API_VERSION,
            "found_by": by,
        })
    }

    /// Reads the target's path back and compares it with the artifact's bytes.
    async fn look_up(&self, target: &Target<'_>) -> Found {
        let url = self.contents_url(target.repository, &target.path);
        let Ok(response) = self
            .client
            .send(self.request(Method::Get, url, target.token, Vec::new()))
            .await
        else {
            return Found::Unknown;
        };
        let status = response.status;
        let Ok(body) = response.body().await else {
            return Found::Unknown;
        };
        match status {
            200 => {
                let Ok(file) = serde_json::from_slice::<Value>(&body) else {
                    return Found::Unknown;
                };
                let bytes = (file["type"] == "file" && file["encoding"] == "base64")
                    .then(|| file["content"].as_str().and_then(base64::decode))
                    .flatten();
                match bytes {
                    Some(bytes) => {
                        let found: [u8; 32] = Sha256::digest(&bytes).into();
                        if found == target.artifact.sha256 {
                            Found::Same(Self::receipt(target, &file, None, "lookup"))
                        } else {
                            Found::Other
                        }
                    }
                    None => Found::Other,
                }
            }
            // No file there; "absent" only if the repository itself can be seen, since GitHub
            // also answers 404 for a repository the token may not see.
            404 => {
                let url = format!("{}/repos/{}", self.api, target.repository);
                match self
                    .client
                    .send(self.request(Method::Get, url, target.token, Vec::new()))
                    .await
                {
                    Ok(response) if response.status == 200 => Found::Absent,
                    _ => Found::Unknown,
                }
            }
            _ => Found::Unknown,
        }
    }

    /// Creates the target's file; see the module documentation for what each answer means.
    async fn create(&self, target: &Target<'_>) -> Result<ToolOutcome, ToolFailure> {
        // The exact bytes the digest binds, checked against their hash by the store.
        let bytes = self
            .store
            .read(Kind::Artifact, &target.artifact.sha256)
            .map_err(|error| {
                ToolFailure::Definite(format!("the artifact's bytes cannot be read: {error}"))
            })?;
        let body = json!({
            "message": plain(&format!(
                "Delego: publish {} (version {}, operation {})",
                target.artifact.path_id,
                target.artifact.version,
                target.path.split('/').nth(1).unwrap_or("")
            )),
            "content": base64::encode(&bytes),
        });
        let url = self.contents_url(target.repository, &target.path);
        let request = self.request(
            Method::Put,
            url,
            target.token,
            body.to_string().into_bytes(),
        );
        let response = match self.client.send(request).await {
            Ok(response) => response,
            Err(error) => return Err(sent_error(&error)),
        };
        let status = response.status;
        let rate_limited = response.headers.iter().any(|(name, value)| {
            (name.eq_ignore_ascii_case("x-ratelimit-remaining") && value.trim() == "0")
                || name.eq_ignore_ascii_case("retry-after")
        });
        let body = response.body().await;
        match status {
            200 | 201 => {
                // Created. An answer that cannot be read gives no receipt to trust: the
                // operation is reconciled by reading the path back.
                let answer: Option<Value> = body
                    .ok()
                    .and_then(|bytes| serde_json::from_slice(&bytes).ok());
                match answer {
                    Some(answer) if answer["content"].is_object() => {
                        let receipt = Self::receipt(
                            target,
                            &answer["content"],
                            answer["commit"]["sha"].as_str(),
                            "create",
                        );
                        Ok(ToolOutcome::Done { receipt })
                    }
                    _ => Err(ToolFailure::Ambiguous(format!(
                        "GitHub answered {status} but its answer could not be read"
                    ))),
                }
            }
            // A file is already at the path: the first create of this operation, or another
            // file. Never overwritten: looked up.
            422 => match self.look_up(target).await {
                Found::Same(receipt) => Ok(ToolOutcome::Done { receipt }),
                Found::Other => Err(ToolFailure::Definite(format!(
                    "a different file is already at {} in {}; nothing was overwritten",
                    target.path, target.repository
                ))),
                Found::Absent => Err(ToolFailure::Definite(
                    "GitHub refused the file (422); nothing was written".to_string(),
                )),
                Found::Unknown => Err(ToolFailure::Ambiguous(
                    "GitHub refused the create (422) and the path could not be read back"
                        .to_string(),
                )),
            },
            // ADR-033: refusals a new token can fix make the operation wait for its account.
            401 => Err(ToolFailure::Account(
                "GitHub refused the account's token (401): it may have expired or been revoked; enter a new token in Connections, Accounts".to_string(),
            )),
            403 | 429 if rate_limited || status == 429 => Err(ToolFailure::Transient(format!(
                "GitHub's rate limit ({status}); nothing was written"
            ))),
            403 => Err(ToolFailure::Account(
                "the account's token may not write to this repository (403): it needs Contents: Read and write; enter a token that has it in Connections, Accounts".to_string(),
            )),
            404 => Err(ToolFailure::Account(format!(
                "GitHub does not show the repository {} to this token (404): enter a token that can see it in Connections, Accounts",
                target.repository
            ))),
            400..=499 => Err(ToolFailure::Definite(format!(
                "GitHub refused the file ({status}); nothing was written"
            ))),
            // A server error after the request was sent: the file may or may not exist.
            _ => Err(ToolFailure::Ambiguous(format!(
                "GitHub answered {status} after the request was sent"
            ))),
        }
    }
}

/// A failure of the egress client while sending: refused before reaching a host, or too large
/// to send, is definite (nothing left); anything after sending started is ambiguous.
fn sent_error(error: &EgressError) -> ToolFailure {
    match error {
        EgressError::Refused(reason) => {
            ToolFailure::Definite(format!("refused by Delego's egress rules: {reason}"))
        }
        EgressError::Config(reason) => {
            ToolFailure::Definite(format!("the request could not be made: {reason}"))
        }
        EgressError::TooLarge("request body") => {
            ToolFailure::Definite("the file is too large to publish".to_string())
        }
        EgressError::TooLarge(what) => ToolFailure::Ambiguous(format!("too large: {what}")),
        EgressError::Timeout(phase) => {
            ToolFailure::Ambiguous(format!("no answer in time ({phase})"))
        }
        EgressError::Transport(_) => {
            ToolFailure::Ambiguous("the connection to GitHub failed".to_string())
        }
    }
}

impl Tool for RepositoryPublish {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            id: TOOL_ID.to_string(),
            version: "1".to_string(),
            operation: "publish".to_string(),
            description: "Publishes one artifact version, named by its artifact id, as a new file \
                          of the repository of the account this run uses. The repository and \
                          the file's path are not yours to choose, and an existing file is \
                          never overwritten. Answers the file's address and commit."
                .to_string(),
            class: SideEffectClass::R3,
            egress: true,
            // The destination is the account's repository, never an argument.
            destination_argument: None,
            schema: json!({
                "type": "object",
                "description": "Publishes one artifact version as a new file of the repository of the account this run uses. Name the artifact by its id; the repository and the file's path are not yours to choose.",
                "properties": {
                    "artifact": {"type": "string", "minLength": 1, "maxLength": 128}
                },
                "required": ["artifact"],
                "additionalProperties": false
            }),
            // A call repeated with the same key goes to the same path, where a second create is
            // refused and the first one found: no second effect.
            idempotent: true,
            queryable: true,
            artifact_arguments: vec!["artifact".to_string()],
            artifact_path_argument: None,
        }
    }

    fn invoke<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
        Box::pin(async move {
            let target = self.target(&invocation).map_err(ToolFailure::Definite)?;
            self.create(&target).await
        })
    }

    fn query<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, QueryOutcome> {
        Box::pin(async move {
            let Ok(target) = self.target(&invocation) else {
                return QueryOutcome::StillUnknown;
            };
            match self.look_up(&target).await {
                Found::Same(receipt) => QueryOutcome::Happened { receipt },
                Found::Absent => QueryOutcome::DidNotHappen,
                Found::Other | Found::Unknown => QueryOutcome::StillUnknown,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_destination_is_one_repository_as_owner_and_name() {
        for good in [
            "Silviu3369/delego-w2-test",
            "a/b",
            "octo-cat/repo.name_1",
            &format!("{}/{}", "o".repeat(39), "r".repeat(100)),
        ] {
            assert!(check_repository(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "owner",
            "owner/",
            "/name",
            "owner/name/more",
            "owner/..",
            "owner/.",
            "-owner/name",
            "owner-/name",
            "ow--ner/name",
            "own er/name",
            "owner/na me",
            "owner/name\n",
            "owner/ñame",
            "https://example.test/owner/name",
            &format!("{}/r", "o".repeat(40)),
            &format!("o/{}", "r".repeat(101)),
        ] {
            assert!(check_repository(bad).is_err(), "{bad:?}");
        }
    }

    fn artifact(path_id: &str) -> ArtifactRecord {
        ArtifactRecord {
            id: "a1".to_string(),
            workspace_id: "w".to_string(),
            run_id: None,
            version: 2,
            sha256: [7; 32],
            media_type: "application/json".to_string(),
            taint: false,
            path_id: path_id.to_string(),
        }
    }

    #[test]
    fn the_path_comes_from_the_operation_and_the_artifacts_plain_file_name() {
        assert_eq!(
            file_path("delego-op-0190", &artifact("reports/q3.json")),
            "delego/delego-op-0190/q3.json"
        );
        assert_eq!(
            file_path("delego-op-0190", &artifact("reports/rapport été.md")),
            "delego/delego-op-0190/rapport__t_.md"
        );
        for odd in ["", "reports/", "..", "reports/.."] {
            assert_eq!(
                file_path("delego-op-0190", &artifact(odd)),
                "delego/delego-op-0190/artifact",
                "{odd:?}"
            );
        }
    }
}
