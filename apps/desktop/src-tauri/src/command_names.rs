// The shell's commands (T3.2), included by `build.rs` (which generates `allow-<command>`
// permissions for them, so the runtime rejects every command no capability grants) and by
// `lib.rs`. Exactly `delego_client::shell::COMMANDS`: the Q8 tests compare them, and compare
// `capabilities/default.json` with this list.
pub const COMMANDS: &[&str] = &[
    "health",
    "task_submit",
    "task_brief",
    "run_get",
    "run_cancel",
    "run_answer",
    "run_check",
    "run_list",
    "run_watch",
    "approval_list",
    "approval_decide",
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
    "artifact_list",
    "artifact_get",
    "passage_get",
    "data_policy_get",
    "data_policy_set",
    "watchlist_get",
    "watchlist_set",
];
