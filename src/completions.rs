//! The shell completions and the man page of the command line.
//!
//! `completions/` and `man/` hold what these functions give, and the release archives take them from
//! there; a test of this module fails when they are stale.

use clap::Command;
use clap_complete::Shell;

/// Writes the completion script of `shell` for `command` into `out`.
pub fn completions(shell: Shell, command: &mut Command, out: &mut Vec<u8>) {
    let name = command.get_name().to_owned();
    clap_complete::generate(shell, command, name, out);
}

/// Writes the one man page of `command` and its subcommands into `out`. It names no version.
///
/// The page of `clap_mangen` refers to a page per subcommand, which there is not: each subcommand is
/// a section of this one instead.
#[cfg(test)]
pub fn man_page(command: Command, out: &mut Vec<u8>) -> std::io::Result<()> {
    use std::io::Write;

    let mut command = command.disable_help_subcommand(true);
    command.build();
    let man = clap_mangen::Man::new(command.clone()).source(command.get_name());
    man.render_title(out)?;
    man.render_name_section(out)?;
    man.render_synopsis_section(out)?;
    man.render_description_section(out)?;
    man.render_options_section(out)?;
    for sub in command.get_subcommands().filter(|sub| !sub.is_hide_set()) {
        let man = clap_mangen::Man::new(sub.clone());
        let mut sections = Vec::new();
        man.render_synopsis_section(&mut sections)?;
        man.render_description_section(&mut sections)?;
        if sub.get_arguments().any(|arg| !arg.is_hide_set()) {
            man.render_options_section(&mut sections)?;
        }
        let name = sub.get_name().to_ascii_uppercase();
        writeln!(out, ".SH \"COMMAND {name}\"")?;
        for line in String::from_utf8_lossy(&sections).lines() {
            match line.strip_prefix(".SH ") {
                Some(heading) => writeln!(out, ".SS {heading}")?,
                None => writeln!(out, "{line}")?,
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;

    use clap::{CommandFactory, ValueEnum};
    use clap_complete::Generator;

    use super::*;
    use crate::Cli;

    fn script(shell: Shell) -> String {
        let mut out = Vec::new();
        completions(shell, &mut Cli::command(), &mut out);
        String::from_utf8(out).unwrap()
    }

    fn page() -> String {
        let mut out = Vec::new();
        man_page(Cli::command(), &mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    /// The committed files by their path below the root of the repository.
    fn generated() -> BTreeMap<String, String> {
        let mut files: BTreeMap<String, String> = Shell::value_variants()
            .iter()
            .map(|&shell| {
                let file = shell.file_name("agent-scripts");
                (format!("completions/{file}"), script(shell))
            })
            .collect();
        files.insert("man/agent-scripts.1".to_owned(), page());
        files
    }

    fn committed() -> BTreeMap<String, String> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        ["completions", "man"]
            .iter()
            .flat_map(|dir| {
                std::fs::read_dir(root.join(dir))
                    .into_iter()
                    .flatten()
                    .map(move |entry| {
                        let entry = entry.unwrap();
                        let name = entry.file_name().to_string_lossy().into_owned();
                        let text = std::fs::read_to_string(entry.path()).unwrap();
                        (format!("{dir}/{name}"), text)
                    })
            })
            .collect()
    }

    #[test]
    fn every_shell_names_the_binary() {
        for &shell in Shell::value_variants() {
            assert!(script(shell).contains("agent-scripts"), "{shell}");
        }
    }

    #[test]
    fn man_page_names_the_binary_and_every_command_and_no_version() {
        let page = page();
        assert!(page.starts_with(".ie"), "{page}");
        assert!(page.contains(".TH agent-scripts 1"), "{page}");
        for name in ["RUN", "SHOW", "NEW", "VALIDATE", "LIST", "COMPLETIONS"] {
            assert!(page.contains(&format!(".SH \"COMMAND {name}\"")), "{name}");
        }
        assert!(!page.contains(agent_scripts::VERSION), "{page}");
        assert!(!page.contains("(1)"), "a page that does not exist: {page}");
    }

    #[test]
    fn committed_files_are_those_of_the_command_line() {
        let (generated, committed) = (generated(), committed());
        if generated == committed {
            return;
        }
        // A test writes nothing into the repository: the new files are left to be copied.
        let dir = tempfile::Builder::new()
            .prefix("agent-scripts-generated-")
            .tempdir()
            .unwrap()
            .keep();
        for (path, text) in &generated {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        panic!(
            "completions/ and man/ are not what the command line gives. Write them again, from the \
             root of the repository:\n\n  rm -rf completions man && cp -r '{}'/* .\n",
            dir.display()
        );
    }

    #[test]
    fn release_archives_take_every_generated_file() {
        let workflow = include_str!("../.github/workflows/release.yml");
        let extra: Vec<&str> = workflow
            .lines()
            .find_map(|line| line.trim().strip_prefix("extra-files:"))
            .unwrap()
            .split_whitespace()
            .collect();
        for path in generated().keys() {
            assert!(extra.contains(&path.as_str()), "{path} is not in {extra:?}");
        }
    }
}
