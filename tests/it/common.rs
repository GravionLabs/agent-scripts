//! What the tests share.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Variables of agent-scripts, of its fake harness, of the agent CLIs, of `git`, of GitHub and of
/// the tools that run agents: by prefix.
const PREFIXES: &[&str] = &[
    "AGENT_EVENTS_",
    "AGENT_SCRIPTS_",
    "CLAUDE",
    "COPILOT_",
    "FAKE_",
    "GH_",
    "GITHUB_",
    "GIT_",
    "HERDR_",
    "POIMEN_",
];

/// The variable a runner puts on the processes of its run. The processes of the tests keep the one
/// of an outer run, so that this run can still end them.
const MARK: &str = "AGENT_SCRIPTS_RUN_";

/// Removes from `command` everything of the machine that the binary, `git` or a harness would read,
/// and points the home and the user directories at `home`. A caller sets its own values after.
pub fn isolate<'a>(command: &'a mut Command, home: &Path) -> &'a mut Command {
    for (name, _) in env::vars_os() {
        let upper = name.to_string_lossy().to_ascii_uppercase();
        if !upper.starts_with(MARK) && PREFIXES.iter().any(|prefix| upper.starts_with(prefix)) {
            command.env_remove(&name);
        }
    }
    command
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_STATE_HOME", home.join(".local/state"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("APPDATA", home)
        .env("LOCALAPPDATA", home)
}

/// A home for the processes that need none of their own; nothing creates it.
pub fn no_home() -> PathBuf {
    env::temp_dir().join("agent-scripts-no-home")
}
