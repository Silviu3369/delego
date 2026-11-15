//! Who may record an approval decision (ADR-012, security.md §5.3; M3 T3.4).
//!
//! The WebView can ask the shell to decide; it cannot complete a decision. For "approve" the
//! shell shows a native confirmation rendered from Core's own record of the approval, and sends
//! the digest it showed. Core records an approval only when that confirmed digest is exactly the
//! approval's digest, and only from the desktop executable: the engine executable (`ctl`, the
//! worker) has no confirmation to show. A denial needs no confirmation: denying is always safe.
//! Development builds (`dev-approvals`) also take decisions from `ctl`, for tests.
//!
//! This guards against a compromised WebView, not against code of the same user, which can
//! start the real executables (security.md §1).

/// Which executable sent a request, as Core's client check identified it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Client {
    /// `delego-desktop.exe` or `Delego.exe`: the shell, which shows the native confirmation.
    Desktop,
    /// `delego-engine.exe`: `ctl` or the worker.
    Engine,
}

/// What was asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Approve,
    Deny,
}

/// Whether Core may record `answer` for the approval whose action digest is `digest`.
/// `confirmed` is the digest the shell's native confirmation showed, if one was shown.
/// `dev_approvals` is true only in development builds.
pub fn may_decide(
    client: Client,
    answer: Answer,
    confirmed: Option<&str>,
    digest: &str,
    dev_approvals: bool,
) -> Result<(), String> {
    // A confirmation, when one is sent, must be of this very action, whoever sends it.
    if let Some(confirmed) = confirmed
        && confirmed != digest
    {
        return Err(
            "the confirmation was for another action: its digest is not this approval's"
                .to_string(),
        );
    }
    match (client, answer) {
        (Client::Desktop, Answer::Deny) => Ok(()),
        (Client::Desktop, Answer::Approve) => match confirmed {
            Some(_) => Ok(()),
            None => Err("an approval is completed only in the native confirmation".to_string()),
        },
        (Client::Engine, _) if dev_approvals => Ok(()),
        (Client::Engine, _) => Err(
            "approval decisions are made in the desktop, in its native confirmation (ADR-012)"
                .to_string(),
        ),
    }
}

/// Whether Core may apply a change that widens where workspace data may go (ADR-012 amendment,
/// M5 T5.16): adding a provider or an account, or allowing a data class to a new locality.
/// `subject` is the change Core received (`delego_protocol::change_subject`); `confirmed` is
/// what the shell's native confirmation showed, if one was shown.
///
/// Invariant: from the desktop, only a change its native confirmation showed exactly; from the
/// engine executable (`ctl`), only in development builds (`dev_approvals`).
pub fn may_change(
    client: Client,
    confirmed: Option<&serde_json::Value>,
    subject: &serde_json::Value,
    dev_approvals: bool,
) -> Result<(), String> {
    // A confirmation, when one is sent, must be of this very change, whoever sends it.
    if let Some(confirmed) = confirmed
        && confirmed != subject
    {
        return Err("the confirmation was for another change".to_string());
    }
    match client {
        Client::Desktop if confirmed.is_some() => Ok(()),
        Client::Desktop => Err(
            "this change widens where your data may go; it is completed only in the native \
             confirmation (ADR-012)"
                .to_string(),
        ),
        Client::Engine if dev_approvals => Ok(()),
        Client::Engine => Err(
            "this change widens where your data may go: make it in the desktop, in its native \
             confirmation (ADR-012); ctl makes it only in development builds"
                .to_string(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const DIGEST: &str = "4f1c0de2b7a94a3e9d58e0c1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5";
    const OTHER: &str = "0000000000000000000000000000000000000000000000000000000000000000";

    #[test]
    fn q08_an_approval_completes_only_with_the_native_confirmation_of_its_own_digest() {
        for dev in [false, true] {
            let decide =
                |confirmed| may_decide(Client::Desktop, Answer::Approve, confirmed, DIGEST, dev);
            assert_eq!(decide(Some(DIGEST)), Ok(()));
            assert!(decide(None).is_err(), "no confirmation (dev {dev})");
            assert!(decide(Some(OTHER)).is_err(), "another digest (dev {dev})");
            assert!(decide(Some("")).is_err(), "an empty digest (dev {dev})");
            assert!(
                decide(Some(&DIGEST[..12])).is_err(),
                "only the prefix the window shows (dev {dev})"
            );
        }
    }

    #[test]
    fn q08_a_release_build_takes_no_decision_from_the_engine_executable() {
        for answer in [Answer::Approve, Answer::Deny] {
            for confirmed in [None, Some(DIGEST)] {
                assert!(
                    may_decide(Client::Engine, answer, confirmed, DIGEST, false).is_err(),
                    "{answer:?} {confirmed:?}"
                );
            }
        }
    }

    #[test]
    fn a_denial_needs_no_confirmation_but_a_wrong_one_is_still_refused() {
        assert_eq!(
            may_decide(Client::Desktop, Answer::Deny, None, DIGEST, false),
            Ok(())
        );
        assert!(may_decide(Client::Desktop, Answer::Deny, Some(OTHER), DIGEST, false).is_err());
    }

    // M5 T5.16 (ADR-012 amendment): a change that widens where data may go.

    fn provider() -> Value {
        json!({"change": "provider.add", "provider_id": "remote", "base_url": "https://models.example.test/v1"})
    }

    #[test]
    fn q08_a_widening_change_completes_only_with_the_native_confirmation_of_that_change() {
        for dev in [false, true] {
            let change = |confirmed: Option<&Value>| {
                may_change(Client::Desktop, confirmed, &provider(), dev)
            };
            assert_eq!(change(Some(&provider())), Ok(()));
            assert!(change(None).is_err(), "no confirmation (dev {dev})");
            let mut other = provider();
            other["base_url"] = json!("https://elsewhere.example.test/v1");
            assert!(change(Some(&other)).is_err(), "another change (dev {dev})");
            assert!(
                change(Some(&json!({}))).is_err(),
                "an empty one (dev {dev})"
            );
        }
    }

    #[test]
    fn q08_a_release_build_takes_no_widening_change_from_the_engine_executable() {
        for confirmed in [None, Some(provider())] {
            let refused = may_change(Client::Engine, confirmed.as_ref(), &provider(), false)
                .expect_err("ctl in a release build");
            assert!(refused.contains("native confirmation"), "{refused}");
        }
        assert_eq!(may_change(Client::Engine, None, &provider(), true), Ok(()));
        let mut other = provider();
        other["provider_id"] = json!("another");
        assert!(may_change(Client::Engine, Some(&other), &provider(), true).is_err());
    }

    #[test]
    fn development_builds_also_take_decisions_from_ctl() {
        for answer in [Answer::Approve, Answer::Deny] {
            assert_eq!(
                may_decide(Client::Engine, answer, None, DIGEST, true),
                Ok(())
            );
        }
        assert!(may_decide(Client::Engine, Answer::Approve, Some(OTHER), DIGEST, true).is_err());
    }
}
