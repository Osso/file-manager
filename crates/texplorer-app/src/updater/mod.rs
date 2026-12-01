pub mod github;

pub use github::{
    CURRENT_VERSION, REPO_URL, StagedUpdate, UpdateInfo, UpdateState, check_for_updates,
    cleanup_previous_update_artifacts, download_and_stage_update, format_download_bytes,
    open_url_in_browser, spawn_detached_updater, take_wait_pid_arg,
};
