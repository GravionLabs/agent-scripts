//! Agent scripts: saved agent calls as Markdown files with YAML frontmatter, and the runner that
//! executes them (ADR 0019 of GravionLabs/poimen).
//!
//! - [`format`](mod@format): parses and validates the text of one script file.
//! - [`expand`](mod@expand): fills the variables of a prompt.
//! - [`gh_aw`]: reads a GitHub Agentic Workflow file as a script (poimen ADR 0038).
//! - [`dir`]: loads script files, lists the project and user scripts and writes new ones.
//! - [`harness`]: the harness definitions and the argv of a call.
//! - [`prompt`]: asks for the missing inputs of a run somebody watches.
//! - [`run`](mod@run): runs a script with its harness in print mode, or says what a run would do.
//! - [`triggered`]: the limits of a run a host starts without a user action.

pub mod dir;
pub mod expand;
pub mod format;
pub mod gh_aw;
pub mod harness;
pub mod prompt;
pub mod run;
pub mod triggered;

mod changes;
mod events;
mod file_id;
mod origin;
mod output;
mod process;
mod retention;

/// The version of the crate, as written in `Cargo.toml` (the release pipeline sets it).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::VERSION;

    #[test]
    fn version_is_semver() {
        let parts: Vec<&str> = VERSION.split(['.', '-', '+']).collect();
        assert!(
            parts.len() >= 3,
            "version {VERSION} has no major.minor.patch"
        );
        for part in &parts[..3] {
            part.parse::<u64>()
                .unwrap_or_else(|_| panic!("version {VERSION}: {part} is not a number"));
        }
    }
}
