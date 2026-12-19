//! Skill packages (architecture.md §12, M2 T2.15): import, validation and digests.
//!
//! A skill is a folder that follows the Agent Skills specification (`SKILL.md`: frontmatter
//! with `name` and `description`, then the procedure) plus Delego's enforceable manifest
//! (`delego.yaml`). Invariants protected here:
//! - A package is read only through the path rules: no reparse point, no odd name, bounded
//!   in files and bytes. Scripts are stored, never executed.
//! - A manifest requires model capabilities by name, never a provider or a model (ADR-027,
//!   gate Q20): anything the manifest schema does not name is refused.
//! - A skill is pinned by the digest of all its files: changed content is a new version.
//! - The experimental `allowed-tools` field of `SKILL.md` is recorded, never treated as a grant;
//!   tools come only from the manifest, and the run's envelope still decides.

pub mod acceptance;
pub mod evals;
mod names;
pub mod package;
pub mod skill;
pub mod store;
pub mod yaml;

pub use package::{
    Package, PackageError, READABLE_FOLDERS, ReadableFile, SKILL_READ_TOOL, read_package,
};
pub use skill::{Skill, SkillLimits, validate};
