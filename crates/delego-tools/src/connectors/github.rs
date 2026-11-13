//! The repository connector: it creates files in one repository of the account (M4, W2). The
//! only module that names its service (ADR-027 amendment); its tool, through the shared egress
//! client, arrives at T4.3 (`sources.md`, GitHub REST API, read 13 Nov 2026).

use super::ConnectorInfo;

pub(super) const CONNECTOR: ConnectorInfo = ConnectorInfo {
    id: "github.contents",
    label: "GitHub repository: create files",
    destination_label: "Repository (owner/name)",
    check_destination: check_repository,
};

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
}
