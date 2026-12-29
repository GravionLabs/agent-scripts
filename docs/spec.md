# Specification of agent scripts

This is the normative specification of agent scripts: the file format, discovery, the command line, harness definitions, output targets and the run of events. It describes **`format` 1**. Why this repository owns it is [ADR 0001](adr/0001-agent-scripts-owns-its-specification.md).

A change of behavior updates this file in the same pull request. Where the code and this file differ, one of them has a bug.

An **agent script** is one saved call of an agent with a defined result: a prompt with a harness, a model, the tools the agent may use, inputs and an output target. It has no control flow. The **runner** (the library and the `agent-scripts` binary) validates a script and runs it headless through the CLI of the harness. A **host** is a program that runs scripts through the library.

## File format

A script is one UTF-8 Markdown file: YAML frontmatter between `---` lines, then the prompt as the body.

- The first line is `---` and the frontmatter ends at the next line that is `---`. Trailing white space on these lines and a byte order mark at the start of the file are ignored.
- The frontmatter is a YAML mapping with string keys.
- The body is the prompt, without the blank lines before it and the white space after it. It must not be empty.

```markdown
---
name: summarize-file
description: Summary of a file in five bullet points
harness: claude
model: sonnet
tools: [Read]
inputs:
  audience:
    description: Who reads the summary
    default: developers
output:
  target: show
timeout: 5m
---

Summarize {file} for {audience} in five bullet points.
```

### Frontmatter keys

| Key           | Value                                                                     | Default                     |
| ------------- | ------------------------------------------------------------------------- | --------------------------- |
| `format`      | the number `1`                                                            | `1`                         |
| `name`        | string `[a-z0-9][a-z0-9-]*`, at most 64 characters                        | the file name without `.md` |
| `description` | string                                                                    | none                        |
| `harness`     | non-empty string, a [harness](#harness-definitions) id                    | `claude`                    |
| `model`       | non-empty string, a model of the harness                                  | the harness's default       |
| `tools`       | array of non-empty strings, see [Tool limits](#tool-limits)               | `[]` (no tools)             |
| `inputs`      | mapping of input name to input                                            | `{}`                        |
| `output`      | mapping with `target` and `path`, see [Output targets](#output-targets)   | `{ target: show }`          |
| `timeout`     | string: a whole number without a leading `0`, then `s`, `m` or `h`; at most `2h` | `10m`                |
| `triggers`    | array; reserved, kept as written and not acted on                         | `[]`                        |

An input is a mapping (`{}` is a required input) with these keys:

| Key           | Value         | Default                                |
| ------------- | ------------- | -------------------------------------- |
| `description` | string        | none                                   |
| `default`     | string        | none                                   |
| `required`    | `true`, `false` | `true` without a `default`, else `false` |

An input name is `[a-z][a-z0-9_]*` and is not the name of a built-in variable (`file`, `selection`, `dir`).

[`schema/agent-script.schema.json`](../schema/agent-script.schema.json) is the JSON Schema (2020-12) of the frontmatter. The checks it cannot express are part of this specification all the same: the YAML itself, the body and its placeholders, the file name, the other files of the directory, the placeholders and the containment of `output.path` and the `2h` limit.

### Validation and tolerance

A script is valid or invalid as a whole. Nothing falls back to a default, because a dropped `tools` or `timeout` would change what the agent may do.

A script is **invalid** and never runs when

- the file cannot be read or is not UTF-8;
- the frontmatter is missing, not closed, not valid YAML (a key twice in one mapping is not) or not a mapping;
- `format` is not `1` (then nothing else is checked, because the other keys may mean something else);
- a key has a value that the tables above do not allow;
- `name` is absent and the file name without `.md` is not a valid name;
- the body is empty or has a placeholder that is neither built-in nor a declared input;
- `output.path` has a placeholder that is neither built-in nor a declared input, or ends with `/` or `\`;
- the target is `file` or `append` and `path` is missing or does not name a file inside `{dir}`;
- another file of the same directory claims the same name (every one of them is invalid, and the reason lists the files). A file whose name is unknown (broken frontmatter, an invalid `name`) claims its file name without `.md`, so what a name refers to never depends on the order of the files.

An invalid script reports every reason found, each with its key (`frontmatter`, `body`, `name` or `file` for a problem of no single key). Invalid scripts do not stop the other scripts of a directory.

An **unknown key**, at the top level, in an input or in `output`, is kept and gives a warning. It does not make the script invalid.

### Variables and escaping

| Placeholder   | Value                                                               |
| ------------- | ------------------------------------------------------------------- |
| `{file}`      | the file the run is started on, as given (`--file`)                 |
| `{selection}` | the selected text (`--selection`, `--selection-file`, `-` for stdin) |
| `{dir}`       | the working directory of the run, as an absolute path               |
| `{<input>}`   | a declared input (`--input`), else its `default`, else empty        |

- A placeholder is `{`, a text without braces, `}`. `{{` and `}}` are literal braces. A single brace without a partner is text. So `{}` and the braces of a JSON example are placeholders unless doubled.
- The expansion is one pass over the template: a value that contains `{x}` is not expanded again.
- A required input without a value refuses the run (after [asking](#asking-for-inputs) where somebody can answer), also when the body does not use it. A built-in variable is needed only where it is used; one without a value refuses the run.
- A value for an input the script does not declare is ignored.
- The expanded prompt is at most 256 KiB (262 144 bytes).
- `body` and `output.path` are expanded in the same way.

The prompt is passed to the harness on its standard input or as one argument, as its [definition](#harness-definitions) says, never through a shell, so quotes, `$()`, `;` and newlines in a value are text. Values are data inside the prompt and are not marked up: a script that reads text of others must expect prompt injection and keep its `tools` small.

### Format versions

`format` versions the files; the version of the crate (semantic versioning) versions the runner. The meaning of a key of a `format` never changes.

A **new `format` number** is needed for a breaking change: a key or a value changes its meaning or is removed, or a new key must not be ignored (an older runner keeps an unknown key with a warning and runs the script, so a key that limits what the agent may do cannot be added within a format). Other optional keys may be added to the current format.

A new format is introduced in one pull request that records the decision as an ADR, describes the format here, adds its schema and fixtures, and teaches the runner to read it. A runner keeps reading every `format` it knew before. A runner that does not know the `format` of a file reports it as invalid and runs nothing.

## Discovery

| Source  | Directory                                                                |
| ------- | ------------------------------------------------------------------------ |
| project | `.agents/scripts/*.md` in the project root                               |
| project | `.github/workflows/*.md` in the project root ([gh-aw](#github-agentic-workflows)) |
| user    | `scripts/*.md` in the user config directory                              |

- Each directory is read one level deep. A directory that does not exist is empty. An entry that is not a file is skipped. A symlink counts as what it points to; one that cannot be followed, such as one whose target does not exist, is not skipped: it is listed as invalid with the reason, and like any invalid project script it replaces the user script of the same name. In `.github/workflows` such a link counts as a gh-aw file.
- The **project root** is the nearest directory at or above the given directory that has `.git`, else the given directory itself.
- The **user config directory** is, per platform:

  | Platform       | Directory                                                                                        |
  | -------------- | ------------------------------------------------------------------------------------------------ |
  | Linux          | `$XDG_CONFIG_HOME/agent-scripts` when the variable is an absolute path, else `~/.config/agent-scripts` |
  | macOS          | as on Linux                                                                                      |
  | Windows        | `%APPDATA%\agent-scripts`                                                                        |

  `AGENT_SCRIPTS_CONFIG_DIR` (an absolute path; a relative one is ignored) replaces the whole directory on every platform.
- **The old macOS directory** `~/Library/Application Support/agent-scripts`, the one up to 0.3, is read by the next minor release only (the 0.4 releases; 0.5.0 drops it). It counts only when it holds `config.json` or `scripts`: it is also the default state directory of macOS, and the run locks in it are no configuration. While it counts and the directory above does not exist, it is the user config directory as a whole: its scripts, its `config.json`, and `new --user` writes there. When it counts and the directory above exists, only the new one is used. In both cases the command line writes one warning to standard error per call, which names both and says what to do (move or remove `config.json` and `scripts`, not the whole directory); standard output, also with `--json`, and the exit code are those without it. There is no warning when both are the same directory (a link), and with `AGENT_SCRIPTS_CONFIG_DIR` the old directory is not looked at. A library host gets the same from `dir::old_config_dir`, which prints nothing. No file is moved, copied or deleted.
- **Precedence:** a project script replaces the user script of the same name, also when the project script is invalid, so a run never falls back to another prompt.
- A name used both by a script of `.agents/scripts` and by a workflow of `.github/workflows` makes both listed entries invalid and refuses a run by that name. It does not make either file invalid: by its path, each one still validates and runs.
- The list is sorted by name.

A file is read by its place: any file directly in a `.github/workflows` directory, by its path as written and whatever its extension, is read as a gh-aw file (so `validate` and `run <path>` read `.github/workflows/x.txt` as one), every other file as an agent script. Discovery takes only the `*.md` files.

## Command line

```sh
agent-scripts validate <path>
agent-scripts list [<dir>]
agent-scripts run <path|name> [flags]
agent-scripts show <path|name> [flags]
agent-scripts new <name> [--user] [--harness <id>] [--force]
agent-scripts completions <bash|zsh|fish|powershell|elvish>
```

`--version` and `--help` exit 0, as does a call without a subcommand. An unknown flag or a malformed value is a usage error: exit code 2 and a message on standard error.

### `validate`

Checks one file, together with the other scripts of its directory. A valid script prints `<path>: valid` and exits 0. Else every reason goes to standard error and the exit code is 2, also for a file that cannot be read. Warnings go to standard error. It does not check that the harness exists or can be limited; [`show`](#show) does.

### `list`

Lists the project and user scripts for `<dir>` (default: the current directory), one line each: name, source (`project`, `user`, `project (gh-aw)`), harness, then `valid` or `invalid:` with the reasons. Warnings go to standard error. Control characters of a file are replaced by spaces. Exit code 0, or 2 when `<dir>` is no directory or a script directory cannot be read.

### `run`

A `<path|name>` of lowercase letters, digits and `-` only is the **name** of a project or user script (write `./name` for such a file), anything else a **path**. A name is looked up as `list` does, for the directory of the run. A name that both an agent script and a gh-aw workflow have is refused; each of the two still runs by its path. A name that several files of one directory claim is refused (see [Validation and tolerance](#validation-and-tolerance)).

| Flag                     | Value                                                                       |
| ------------------------ | --------------------------------------------------------------------------- |
| `--dir <d>`              | the working directory, `{dir}` (default: the current directory)             |
| `--input <k>=<v>`        | a declared input; may be repeated, the last value of a name counts          |
| `--file <f>`             | `{file}`, passed as written                                                 |
| `--selection <text>`     | `{selection}`; not together with `--selection-file`                         |
| `--selection-file <f>`   | `{selection}`, read from a file (UTF-8); `-` is [stdin](#selection-from-stdin) |
| `--no-input`             | never [ask](#asking-for-inputs) for a missing input                         |
| `--json`                 | print the result record instead of the text                                 |
| `--expect-sha256 <hash>` | refuse the script unless the SHA-256 of its content is this hex value       |
| `--no-events`            | write no [events](#events)                                                  |
| `--triggered`            | run with the limits of a [triggered run](#triggered-runs)                   |

The runner reads the script file once: the content whose hash is compared is the content that runs. The command line checks no trust; a host that starts the scripts of a repository passes the expected hash.

The harness runs in `{dir}` with no input but the prompt of a definition with [`printStdin`](#harness-definitions), with the login of the user; the runner has no API key. A second run of the same file is refused while one runs, in any directory and also through another hard link. The lock is an operating system lock on the identity of the file (device and inode; Windows: volume and file index) below `locks/` of the state directory, so it goes with the process. A script that is replaced by a new file during a run counts as another one. The state directory is `agent-scripts` in the state directory of the platform (else its local data directory); `AGENT_SCRIPTS_STATE_DIR` (an absolute path) replaces it.

At the `timeout`, and on cancel, the process tree of the harness ends: SIGTERM, then SIGKILL after 5 s; on Windows a job object. What the harness leaves running after it ended is ended the same way. Not found: on Linux a process that cleared its environment, left the session of the harness and lost its parent within half a second; on macOS a process that left the session and lost its parent within half a second. A runner killed with `kill -9` ends nothing on macOS and only the harness itself on Linux. SIGINT and SIGTERM cancel a run, as do SIGHUP and SIGQUIT unless they are ignored; on Windows Ctrl-C and Ctrl-Break.

Without `--json` standard output is the `text` of the record. To a terminal, control characters other than newline and tab are removed from the text and from the standard error of the harness. Standard error holds the warnings, the standard error of the harness and, unless the status is `ok`, a line `<status>: <reason>`.

#### Asking for inputs

`run` asks for missing inputs only when stdin and stderr are both terminals, and `--no-input`, `--selection-file -` and `--triggered` are not given. Else nothing changes: a missing required input refuses the run with exit code 2.

- **What is asked:** each required input without a `--input`, also one with a `default` (`required: true`), in the order the file declares them. An optional input is never asked for.
- **Question:** on standard error, `<name> (<description>) [<default>]: `, without the parts the input does not have; control characters of the file are replaced by spaces. The answer is one line of stdin, without its line break, taken as written.
- **Empty answer:** the input takes its `default`; without one the question is asked again.
- **End of input** (Ctrl-D; Windows: Ctrl-Z, Enter): the run is refused with exit code 2. A signal that cancels a run also ends a waiting question, with `cancelled`.

The script is read before the first question, so a script that cannot be read or is invalid asks nothing, and the content that was read is the one that runs. The other checks of a run, such as the harness, the directory and the run lock, follow the answers. `durationMs` and the events start after the last answer. A library host asks the same way with `run::run_prompting` and its own `prompt::Prompter`; `run::run` never asks.

#### Selection from stdin

`--selection-file -` reads `{selection}` from stdin up to its end (UTF-8; else a usage error), and no input is asked for. The [limit of the expanded prompt](#variables-and-escaping) applies. A file of the name `-` is `./-`.

### `show`

Says what `run` would do with the same arguments, and does nothing of it: it starts no process (not `git` either), writes no file and no [events](#events) and takes no lock. It takes every flag of `run`; `--no-events` and `--no-input` change nothing. It never [asks](#asking-for-inputs) for a missing input, also on a terminal. A library host calls `run::plan`.

It prints the harness argv as a JSON array (the program as the definition names it; the argv of the run), the working directory, the timeout in seconds, the output target (`file` and `append` with the file they would write) and the expanded prompt, as the harness gets it. The line before the prompt is `prompt (standard input):` when it goes to the standard input, else `prompt:`:

```text
argv: ["claude","--setting-sources","user","--strict-mcp-config","--tools","","-p"]
dir: /home/me/repo
timeout: 600 s
output: file /home/me/repo/hello.md
prompt (standard input):
Say hello.
```

With `--json` it prints one JSON object on one line, `{ argv, dir, timeout, output, prompt, printStdin }`: `argv` an array of strings, `timeout` a number of seconds, `output` `{ target, path? }`, `printStdin` true when the prompt goes to the standard input. To a terminal, control characters are removed as for `run`. The warnings of the script and the dropped tools of a `--triggered` run go to standard error. Exit code 0.

A `run --no-input` that would end before the harness starts ends `show` the same way: the same exit code, the same lines on standard error and, with `--json`, the same [result record](#result-record) in place of the plan. Not foreseen is what only the lock or the start of the process tell: a run of the script that is already running, a state directory that cannot be written and a program the system does not start (such as an argv that is too long for it for another reason than the prompt).

### `new`

Writes `<name>.md` from a template with comments to `.agents/scripts/` in the [project root](#discovery) of the current directory, with `--user` to the scripts of the user config directory, and prints the file. `--harness` (default `claude`) is the harness of the script; it must be built in or defined in `config.json`. The template gives the script no tools.

Nothing is written and the exit code is 2 when the name is not a valid [name](#frontmatter-keys), the harness is unknown, the file exists (without `--force`), or the new file would be invalid (another file of the directory has the name). For the project also when a gh-aw workflow has the name, or `.agents/scripts` leads out of the root through a symlink. The text is validated before it is written. `--force` replaces the file itself: a symlink at its place is replaced, not followed.

### `completions`

Prints the completion script of the shell to standard output and exits 0; another value is a usage error (exit code 2). It completes subcommands, flags and their fixed values, not script names.

The release archives hold these scripts (`agent-scripts.bash`, `_agent-scripts`, `agent-scripts.fish`, `_agent-scripts.ps1`, `agent-scripts.elv`) and the man page `agent-scripts.1`, which names no version, beside the binary. They are committed in `completions/` and `man/`, and a test fails when they differ from the command line.

### Result record

`--json` prints one JSON object on one line:

| Field          | Value                                                                                 |
| -------------- | ------------------------------------------------------------------------------------- |
| `status`       | `ok`, `error`, `failed`, `timeout`, `cancelled` or `refused`                          |
| `exitCode`     | the exit code of the harness; absent when it did not start or the runner or a signal ended it |
| `durationMs`   | the time of the run in milliseconds                                                   |
| `text`         | the answer: the standard output of the harness                                        |
| `changedFiles` | see below; may be absent                                                              |
| `outputError`  | why the output target failed; else absent                                             |
| `droppedTools` | the tool entries a triggered run did not give to the agent; absent when none          |

`changedFiles` are the paths, relative to the repository root, that git reports as modified or untracked at the end and whose content differs from the start. It reports and does not prove that the agent made the change: another process in the same tree shows there too. Changes inside submodules are not listed. The key is absent outside a git working tree, when the harness did not start, and when the run changed the git configuration (`git status` could start a program it names). The git calls of the runner fetch nothing.

### Exit codes

| Exit code | Status      | Meaning                                                                               |
| --------- | ----------- | ------------------------------------------------------------------------------------- |
| 0         | `ok`        | the harness succeeded and the output target was applied                               |
| 2         | `refused`   | usage error: a bad flag or unreadable `--selection-file` (no record), a missing required input, the end of input at a question, a gh-aw script that needs an issue or pull request |
| 3         | `failed`    | the harness could not be started (also: signals cannot be handled, no record)         |
| 4         | `error`     | the harness exited non-zero or was ended by a signal the runner did not send, the output target failed, a triggered run is blocked, or `claude` reports an error or no result in a triggered run |
| 5         | `timeout`   | the `timeout` of the script passed                                                    |
| 6         | `refused`   | every other refusal; the harness was not started                                      |
| 128 + n   | `cancelled` | signal n: 130 SIGINT, 143 SIGTERM, 129 SIGHUP, 131 SIGQUIT (Windows: 130)             |

A run is refused for: an unknown or invalid script, another SHA-256, an unknown harness or one that cannot be limited, a `config.json` that cannot be understood, a value that is [not allowed](#tool-limits), a missing variable or input, a prompt over the limit of 256 KiB or [too long for an argument](#the-prompt), an output target or path that is not available, a directory that is none, a run of the script already running, and the limits of a triggered run.

## Harness definitions

A harness definition says how an agent CLI is called in print mode: headless, the prompt on the standard input or as an argument, the answer on standard output. `claude` and `copilot` are built in.

| Field           | Arguments                                                                    | Built-in `claude`                                |
| --------------- | ---------------------------------------------------------------------------- | ------------------------------------------------ |
| `command`       | the program and its fixed arguments; required                                | `claude`                                         |
| `isolateArgs`   | keep the harness settings of the repository out; required                    | `--setting-sources user --strict-mcp-config`     |
| `modelArgs`     | added when the script sets a model; `{model}`                                | `--model {model}`                                |
| `maxTurnsArgs`  | added for a turn limit; `{turns}`; required for a script with one            | `--max-turns {turns}`                            |
| `toolsArgs`     | the tools that exist, `{tools}`: the comma-joined names; required            | `--tools {tools}`                                |
| `allowToolArgs` | repeated per tool entry, `{tool}`: the entry as written                      | `--allowedTools {tool}`                          |
| `printArgs`     | the headless call; with `{prompt}`, required, unless `printStdin` is true    | `-p`                                             |
| `printStdin`    | true or false (default): the prompt goes to the standard input               | true                                             |

- The argv is `command`, `isolateArgs`, `modelArgs`, `maxTurnsArgs`, `toolsArgs`, `allowToolArgs` and `printArgs`, in this order. A placeholder is replaced inside an element; nothing goes through a shell.
- With `printStdin` true, `printArgs` is passed as it is and the prompt goes to the standard input, unchanged, followed by the end of the input. Such a definition has no `{prompt}` in `printArgs`. A definition with both, or with neither, refuses the run. A library host that takes the argv of `Harness::argv` and starts it itself passes the prompt this way too.
- A definition without `modelArgs` ignores the `model` of a script.
- The first element of `command` is a program name, looked up in the absolute entries of `PATH`, or an absolute path. On Windows it must be an `.exe`; a `.cmd` or `.bat` file needs a shell.
- The built-in `copilot` calls `copilot` with `--model`, `--available-tools`, `--allow-tool` and `-p {prompt}`. It has no `isolateArgs`, because copilot reads `.github/copilot/settings.json` of the repository and has no flag to skip it, so **its scripts are refused**.

`config.json` in the user config directory replaces a definition by its id, as a whole; definitions a library host passes replace both:

```json
{
  "harnesses": {
    "claude": {
      "command": ["/opt/claude/claude"],
      "modelArgs": ["--model", "{model}"],
      "toolsArgs": ["--tools", "{tools}"],
      "allowToolArgs": ["--allowedTools", "{tool}"],
      "isolateArgs": ["--setting-sources", "user", "--strict-mcp-config"],
      "maxTurnsArgs": ["--max-turns", "{turns}"],
      "printArgs": ["-p"],
      "printStdin": true
    }
  }
}
```

Each field but `printStdin` is an array of strings; a missing one is empty, a missing `printStdin` is false, another key is ignored. A file that is not valid JSON of this shape refuses the run.

A library host may give a run its own `PATH` (`Request::path`): the program and `git` are looked up there, and both get it as their `PATH`.

### Isolation

The harness must not read allow rules, permission modes or hooks from the repository it runs in, because they are not part of the script and could widen a tool rule. `isolateArgs` carries this. The harness settings of the user still apply, as their login does.

### Tool limits

`tools` is the whole permission of a script: the listed tools are the only ones that exist for the agent, and they run without a prompt. Every other tool is denied, since print mode cannot ask. An entry is a tool name of the harness (`Read`) or a rule in its syntax (`Bash(git status)`); names are not translated between harnesses. `toolsArgs` gets the names (the part before `(`, each once), `allowToolArgs` the entries. An empty `tools` passes the form of "no tools" (`--tools ""`).

There is no key for the permission mode. A model, a tool entry or a tool name that is empty, starts with `-` or contains `bypassPermissions` refuses the run. A prompt that is an argument and starts with `-` or is `bypassPermissions` gets a line break before it; one that goes to the standard input is unchanged.

### The prompt

A prompt on the standard input has the limit of 256 KiB only. A harness that does not read its input, ends early or writes much output while it reads changes nothing of the result, and the `timeout` and a cancel apply while the prompt is written.

A prompt that is an argument also has the limit of the system. A longer one refuses the run (status `refused`, exit code 6) before the harness starts, with a message that names the size, the limit and `printStdin`:

- **Linux:** 131 071 bytes for the argument that holds the prompt.
- **Windows:** 32 766 UTF-16 units for the whole command line, quoted. The runner counts the quotes of every argument, so it may count a few units too many, never too few.
- **macOS:** no limit below the 256 KiB of the prompt.

## Output targets

`output.target` is `show` (the default), `file`, `append` or `replace`. `output.path`, when present, is a non-empty string for every target: `{ target: show, path: "" }` makes a script invalid. So do, for every target, a path that ends with `/` or `\` and a placeholder that is neither built-in nor a declared input.

The target applies only when the status is `ok`. `path` is relative to `{dir}` (or starts with `{dir}`), may use the placeholders, and is not used by `show` and `replace`.

| Target    | Effect                                                                                         |
| --------- | ---------------------------------------------------------------------------------------------- |
| `show`    | the text is printed (a host shows it)                                                          |
| `file`    | the text is written to a new file at `path`; an existing file is never overwritten             |
| `append`  | the text is appended to the file at `path`, which is created when missing                      |
| `replace` | the text replaces `{selection}` in `{file}`; only a host that offers it applies it, itself. The command line refuses such a script |

- `path` must name a file inside `{dir}`: not absolute, no `..` above it. This is checked on the text before the harness starts, and against symlinks when the file is written. A trailing separator that only the values of the placeholders bring (`out/{x}` with an empty `x`) is ignored and writes the file `out`.
- Missing parent directories are created.
- `append` follows a symlink that stays inside `{dir}`, and refuses a file with more than one hard link.
- When the harness succeeded and the target fails, the status is `error`, `outputError` says why and `text` stays set.

## Triggered runs

`run --triggered` (`Request::triggered`) is for a run that nobody started and nobody watches, such as a scheduled one. The runner enforces the limits below or refuses the run; it never falls back to the limits of a manual run. The runner itself starts nothing: cron, timers, CI and hosts do. Working examples for them are in [`unattended.md`](unattended.md).

- **Harness:** only a definition with a list of tools for triggered runs. The built-in `claude` has one; it needs `claude` 2.1.259 or later (an older one rejects the flags, so the run is an `error`). `copilot` has none, and `config.json` cannot set one. A library host can pass a definition with its own.
- **Tools:** the tools of the script that are on the list, for `claude` `Read`, `Grep`, `Glob`, `Edit` and `Write`; a trigger never adds one. A rule that cannot be proven to stay inside `{dir}` is dropped: a scope is a relative path or glob without `..` (`Edit(docs/**)`), or the same below `{dir}` written as an absolute path of a permission rule, with two leading slashes and `{dir}` with its symlinks resolved (`Edit(//home/me/repo/docs/**)`; on Windows `//c/…` for drive `C:`). A path with one leading slash is dropped. `{dir}` is not expanded in `tools`: in `Edit({dir}/docs/**)` it is taken as written, as part of a relative path. `Grep` and `Glob` take no scope. A scope limits writing; reading is open in all of `{dir}`. `Edit` rules cover `Write`, so the write scopes of both count for both. Dropped entries are in `droppedTools`, on standard error and in the events.
- **Directory:** `{dir}` is used with its symlinks resolved, and the file tools stay inside it. Refused: the home directory or one that contains it; a directory that contains or lies in the configuration of poimen, the runner or `claude` (of the runner both the [user config directory](#discovery) and, on macOS, the old one, whichever is in use); a path that cannot be written into a permission rule (`*`, `?`, `[`, `]`, `{`, `}`, a control character, a backslash on Unix, a Windows network path).
- **Never written**, by the agent or an output target: a path with a component `.git`, `.agents`, `.claude`, `.poimen`, `.vscode`, `.github`, `.husky`, `.envrc`, `.mcp.json`, `CLAUDE.md`, `CLAUDE.local.md` or `AGENTS.md`, at any depth and in any case. In a directory whose own path has such a component the writing tools are dropped.
- **No settings:** in place of `isolateArgs`, `claude` gets `--restricted --safe-mode --setting-sources "" --strict-mcp-config --mcp-config '{"mcpServers":{}}' --disable-slash-commands --permission-mode dontAsk --permission-prompts none --output-format json`, and the permission rules of the runner with `--settings` instead of `allowToolArgs`. No hooks, plugins, skills, memory files, allow rules or MCP servers of the user or the repository apply. Settings managed by an administrator do.
- **git:** `git status` for `changedFiles` starts no hook, file system monitor or filter.
- **A run cannot ask:** the runner appends an instruction to the prompt to end with a line starting with `NEEDS-DECISION:` when a decision is needed. When the last non-empty line of the answer is one (case and Markdown around it do not matter), when a tool call was denied, when the answer of the harness does not say whether one was, or when `claude` exits 0 but its JSON has no `result` or an `is_error` other than `false` (the harness reports an error), the run ends `error`, no output target is applied, and files already written inside `{dir}` stay. `text` is the answer, not the JSON of `claude`.

These limits keep an injected agent inside `{dir}`; they do not make what it writes safe. Review `changedFiles` before you build or run the changed files.

## Events

A run writes one run in the [agent-events](https://github.com/GravionLabs/agent-events) format, version 1, as its `jsonl-file` binding says, to `<dir>/<run>.jsonl`. The core schema is kept in [`schema/agent-events/`](../schema/agent-events/).

`<dir>` is one directory per user, created when it is missing:

| Platform        | `<dir>`                                                                                              |
| --------------- | ---------------------------------------------------------------------------------------------------- |
| Linux and macOS | `$XDG_STATE_HOME/agent-events/` when that is an absolute path, else `~/.local/state/agent-events/`   |
| Windows         | `%LOCALAPPDATA%\agent-events\`                                                                       |

`run.started` has `origin`. Each value is a string; one that does not exist, or is over 4096 bytes, is left out, never empty. A run outside a git working tree (also in a `.git` directory or a bare repository) is written too, with `host` only.

| Field             | Value                                                                                                  |
| ----------------- | ------------------------------------------------------------------------------------------------------ |
| `origin.repo`     | `owner/repo`: the path of the URL of the remote `origin` without the leading `/` and the `.git` suffix. Without such a remote, or when its URL names no host (a local path, `file:`), the absolute path of the repository: the directory that holds `<git-common-dir>` when that is named `.git`, else `<git-common-dir>`. The same for all worktrees |
| `origin.branch`   | the checked out branch; left out when `HEAD` is detached                                               |
| `origin.worktree` | the absolute path of the worktree                                                                      |
| `origin.host`     | the host name of the machine                                                                           |

A user name, password or token in the URL of the remote is never written; a URL whose path could hold one (it has an `@`) counts as one that names no host.

- The events are `run.started` (the script name as subject and title, the harness, the model, the process id, the `origin`), `task.started` and `task.finished` of one task `script`, and `run.finished`. They never hold the prompt or the answer. A harness or model id over 256 bytes is left out.
- While the harness runs, a `progress` of the task `script` (`done` 0, `total` 1: the runner cannot tell how far the agent is) is written whenever the last event is 5 minutes old, so a reader does not take a long run for an abandoned one; none is written after the harness ended. `AGENT_SCRIPTS_PROGRESS_MS` shortens the interval, in milliseconds, for tests; a value that is not a positive number, or a longer one, leaves it at 5 minutes.
- Nothing is written with `--no-events`, or for a run refused before the script is read (unknown or invalid script, another SHA-256). Other refusals are written.

| Status      | `outcome`   | `reason`    |
| ----------- | ----------- | ----------- |
| `ok`        | `succeeded` | `done`      |
| `error`     | `failed`    | `error`     |
| `failed`    | `failed`    | `failed`    |
| `timeout`   | `failed`    | `timeout`   |
| `refused`   | `failed`    | `refused`   |
| `cancelled` | `cancelled` | `cancelled` |

- A triggered run that needs a decision has the reason `needs-decision`, one with a denied tool call `tool-denied` and the tools in `text`. Dropped tools are in `agent-scripts.droppedTools` of `task.finished` and `run.finished`; a long list is cut.
- `AGENT_EVENTS_DIR` (an absolute path) replaces `<dir>`. `AGENT_EVENTS_RUN` sets the run id (`[A-Za-z0-9][A-Za-z0-9._-]{0,127}`); without it the id is a UUIDv7.
- A run file is only created anew. With an invalid id, an existing file, a relative `AGENT_EVENTS_DIR` or a failed write the run goes on, unchanged, with a warning on standard error.
- After its end a run deletes old run files of `<dir>`, by the retention of the binding (below).
- It writes, moves and deletes nothing in `<git-common-dir>/.agents/events/`, where runs were written up to 0.3.0.
- Without `git` on the `PATH` the run is written with `host` only as `origin`, with a warning on standard error.

### Retention

After `run.finished`, a run whose file it created deletes run files of `<dir>`:

- It counts the finished or abandoned runs of its own `origin.repo`, its own run among them, whoever wrote them. A run without `origin.repo` (outside a git repository, or without `git`) counts the runs that have an `origin` without `repo`.
- When there are more than 100, it deletes the oldest (modification time) until 100 are left. Age alone deletes nothing.
- A run is finished with a `run.finished`. Without one it is abandoned when its file has not changed for one hour, or when it ran on this host (`origin.host`) and no process has its `jsonl-file.pid`; on another host, or without a pid, the age alone decides.
- Never deleted: a running run, the runs of other repositories, runs without `origin` or without a readable `run.started`, and files whose name is not a run id with `.jsonl`.
- `<run>.commands/` is deleted with `<run>.jsonl`, before it: when it cannot be deleted, the run file stays.
- Nothing is deleted when `<dir>` is a directory `.agents/events`, the legacy directory of a repository, also when `AGENT_EVENTS_DIR` names it.
- What another writer has deleted in the meantime is no failure. Any other failure is a warning on standard error; the run and its exit code are as without it.

## GitHub Agentic Workflows

A gh-aw file (`.github/workflows/<name>.md`) is read as a script and then runs like any other. `list` shows the files of that directory whose frontmatter is a mapping with `on` (or is not valid YAML, so the error shows) and skips other Markdown. `format` does not apply to them.

| gh-aw                                  | Script                                                                                  |
| -------------------------------------- | --------------------------------------------------------------------------------------- |
| file name                              | `name`; it must be a valid name                                                         |
| `description`, else `name`             | `description`                                                                           |
| `on`                                   | required; kept, not acted on                                                            |
| `on.workflow_dispatch.inputs`          | inputs; optional unless `required: true`; a number or boolean `default` becomes a string; names are `[A-Za-z_][A-Za-z0-9_-]*` |
| `engine` or `engine.id`                | `harness`; `copilot` without `engine`                                                   |
| `engine.model`                         | `model`                                                                                 |
| `engine.max-turns`                     | a turn limit; a harness without `maxTurnsArgs` refuses the run                          |
| `timeout-minutes` (1 to 120)           | `timeout`; default `10m`                                                                |
| `tools`                                | `tools`, see below                                                                      |
| body                                   | the prompt; its braces are literal                                                      |

The output target is always `show`.

**Tools.** Every workflow gets the read tools. For another engine than `claude` and `copilot` there is no mapping, and any other tool makes the file invalid.

| gh-aw                                   | `claude`                 | `copilot`        |
| --------------------------------------- | ------------------------ | ---------------- |
| (always)                                | `Read`, `Glob`, `Grep`   | none needed      |
| `bash` command `c`                      | `Bash(c)`                | `shell(c)`       |
| `bash: true`, `*` or `:*`               | `Bash`                   | `shell`          |
| `edit`                                  | `Edit`, `Write`          | `write`          |
| `web-fetch`                             | `WebFetch`               | `web_fetch`      |
| `web-search`                            | `WebSearch`              | refused          |

An empty `bash:` means the commands `echo`, `ls`, `pwd`, `cat`, `head`, `tail`, `grep`, `wc`, `sort`, `uniq`, `date`. `github` becomes `bash` commands that only read, by its `toolsets` (default, also the toolset `default`: `context`, `repos`, `issues`, `pull_requests`, `users`); `read-only` and `mode` are ignored, any other key is refused.

| Toolset            | Commands (each with `:*`)                               |
| ------------------ | ------------------------------------------------------- |
| `context`, `users` | none                                                    |
| `repos`            | `gh repo view`, `gh release list`, `gh release view`    |
| `issues`           | `gh issue view`, `gh issue list`                        |
| `pull_requests`    | `gh pr view`, `gh pr list`, `gh pr diff`, `gh pr checks` |
| `actions`          | `gh run view`, `gh run list`, `gh workflow list`        |
| `labels`           | `gh label list`                                         |
| `search`           | `gh search`                                             |

**Refused**, naming the key: any other tool or toolset, `steps`, `post-steps`, `jobs`, `container`, `services`, `mcp-servers`, the `custom` engine, `engine.command`, `args`, `env`, `config` and `steps`, and `imports` and `skills` that are not pinned to a full commit SHA. A pinned one is kept with a warning; the runner does not fetch it.

**Warnings:** `network`, `permissions` and `runs-on` have no effect locally; every other unknown key has none either. `safe-outputs` is kept and not acted on.

**Expressions.** `${{ inputs.x }}` and `${{ github.event.inputs.x }}` are the declared input. `${{ github.event.issue.number }}`, `title`, `body`, `html_url` (and the same of `pull_request`), `${{ github.repository }}`, `repository_owner`, `actor`, `event_name` and `${{ needs.activation.outputs.text }}` (title and body) come from the issue or pull request a library host gives the run (`Request::event`); without it, or for a value of the other kind, the run is refused. The command line gives none. `${{ secrets.* }}`, `${{ env.* }}`, `${{ steps.* }}` and every other expression make the file invalid.
