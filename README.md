# agent-scripts

Agent scripts: saved agent calls as Markdown with frontmatter, and the runner that executes them, as a command line tool and a Rust library.

An agent script is a prompt with a harness, a model, the tools the agent may use, inputs and an output target, kept as one Markdown file. The runner validates it and runs it headless through the harness CLI (`claude`, `copilot`), from a terminal, a script, cron or CI, or embedded in an application through the library.

This repository holds the library crate `agent-scripts` and the binary `agent-scripts`. It creates, validates, lists, shows and runs scripts (`new`, `validate`, `list`, `show`, `run`), and prints [shell completions](#shell-completions-and-man-page) (`completions`).

The sections below are an overview. The details are in the specification, [`docs/spec.md`](docs/spec.md). To run scripts from cron, a systemd timer or CI, see [`docs/unattended.md`](docs/unattended.md).

## Format

One Markdown file per script: YAML frontmatter between `---` lines, then the prompt as the body. This is `summarize-file.md`:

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

| Key           | Type                                                  | Default                     |
| ------------- | ----------------------------------------------------- | --------------------------- |
| `format`      | integer                                               | `1`                         |
| `name`        | `[a-z0-9][a-z0-9-]*`, at most 64 characters           | the file name without `.md` |
| `description` | string                                                | none                        |
| `harness`     | string, a harness id                                  | `claude`                    |
| `model`       | string, a model of the harness                        | the harness's default       |
| `tools`       | array of tool names or rules of the harness           | `[]` (no tools)             |
| `inputs`      | map of name to `{ description?, default?, required? }` | `{}`                       |
| `output`      | `target` (`show`, `file`, `append`, `replace`), `path` | `{ target: show }`         |
| `timeout`     | a number with `s`, `m` or `h`, at most `2h`           | `10m`                       |
| `triggers`    | array, reserved                                       | `[]`                        |

- The body may use `{file}`, `{selection}`, `{dir}` and the declared inputs; `{{` and `}}` are literal braces. An input name is `[a-z][a-z0-9_]*` and not a built-in variable; it is `required` unless it has a `default`. The expanded prompt is at most 256 KiB.
- `path` is required for `file` and `append` and stays inside `{dir}`. It takes the placeholders of the prompt and does not end with `/` or `\`.
- An unknown key gives a warning. An invalid value, missing or broken frontmatter, an empty body, an unknown `format`, an unknown placeholder or a `name` used twice in one directory makes the script invalid, and it never runs.

The JSON schema of the frontmatter is [`schema/agent-script.schema.json`](schema/agent-script.schema.json); the checks it cannot express (body, file name, directory, path, the `2h` limit) are the parser's.

### GitHub Agentic Workflows

A GitHub Agentic Workflow file (gh-aw, `.github/workflows/<name>.md`) is read as a script too, as GravionLabs/poimen ADR 0038 maps it (module `gh_aw`). Every `*.md` of a `.github/workflows` directory is read this way; `list` shows those with gh-aw frontmatter (a mapping with `on`) as `project (gh-aw)` and skips other Markdown.

- `engine` (or `engine.id`) is the harness, `copilot` without one; `engine.model` the model; `engine.max-turns` a turn limit (a harness without `maxTurnsArgs` refuses the run); `timeout-minutes` the timeout; `on.workflow_dispatch.inputs` the inputs (optional unless `required: true`, as on GitHub); the file name the name.
- `tools`: `bash` (a list of commands, empty for gh-aw's default commands, `true` or `*` for any), `edit`, `web-fetch`, `web-search` and the `toolsets` of `github` become the tools of the harness; `github` maps to `gh` commands that only read (`gh issue view`, `gh pr diff`, ...). A tool without an equivalent for the engine is refused.
- Refused, naming the key: `steps`, `post-steps`, `jobs`, `container`, `services`, `mcp-servers`, the `custom` engine and `engine.command`, `args`, `env`, `config`, `steps`, and `imports` and `skills` that are local or not pinned to a commit SHA. A pinned one is kept with a warning; the runner does not fetch it.
- `network`, `permissions` and `runs-on` give a warning that says why they have no effect locally; `on` and `safe-outputs` are kept as read and not acted on; any other key gives a warning.
- In the body `${{ inputs.x }}` is the input, and `${{ github.event.issue.number }}`, `title`, `body`, `html_url` (and the same of `pull_request`), `${{ github.repository }}`, `repository_owner`, `actor`, `event_name` and `${{ needs.activation.outputs.text }}` come from the issue or pull request the host gives the run (`Request::event`); without one the run is refused. `${{ secrets.* }}`, `${{ env.* }}`, `${{ steps.* }}` and any other expression make the file invalid.

## Use

```sh
agent-scripts new summarize-file                           # .agents/scripts/summarize-file.md from a template
agent-scripts validate .agents/scripts/summarize-file.md   # exit code 0, or 2 with the reasons
agent-scripts list [<dir>]                                 # name, source, harness, valid or the reason
```

`list` shows the project scripts (`.agents/scripts/*.md` and the gh-aw workflows of `.github/workflows/*.md` in the root of the repository that holds `<dir>`, default the current directory) and the user scripts (`scripts/*.md` in the [user config directory](#user-config-directory)). A project script replaces the user script of the same name.

`new <name> [--user] [--harness <id>] [--force]` writes a valid script with comments and no tools to `.agents/scripts/<name>.md` in the repository root, with `--user` to the user scripts, and prints the file. It exits 2 and writes nothing for an invalid name, an unknown harness, a name another script or workflow has, and, without `--force`, an existing file.

### User config directory

The user scripts (`scripts/`) and `config.json` are in one directory:

| Platform | Directory                                                                                  |
| -------- | ------------------------------------------------------------------------------------------ |
| Linux    | `$XDG_CONFIG_HOME/agent-scripts` (an absolute path), else `~/.config/agent-scripts`         |
| macOS    | `$XDG_CONFIG_HOME/agent-scripts` (an absolute path), else `~/.config/agent-scripts`         |
| Windows  | `%APPDATA%\agent-scripts`                                                                  |

`AGENT_SCRIPTS_CONFIG_DIR` (an absolute path) replaces it on every platform.

On macOS the directory up to 0.3, `~/Library/Application Support/agent-scripts`, is read by the next minor release only (the 0.4 releases). It counts only when it holds `config.json` or `scripts`: it is also the state directory of macOS, so the run locks in it are no configuration. It is then used as a whole while the directory above does not exist, also by `new --user`; when both exist, only the new one is used. Either way a warning on standard error says what to do, until you move `config.json` and `scripts` out of the old directory. Leave the rest of it, such as `locks`, where it is. agent-scripts moves and deletes nothing. See the [specification](docs/spec.md#discovery).

## Run

```sh
agent-scripts run summarize-file --file notes/a.md
agent-scripts run .agents/scripts/summarize-file.md --file notes/a.md --input audience=ops --json
```

`run <path|name>` takes a script file, or the name of a project or user script. An argument of lowercase letters, digits and `-` only is a name; write `./name` for such a file. The runner expands the prompt, starts the harness headless (print mode, no shell, the prompt on its standard input or as an argument, as the [definition](#harnesses) says) in the directory of the run and prints the answer.

| Flag                     | Value                                                                  |
| ------------------------ | ---------------------------------------------------------------------- |
| `--dir <d>`              | the working directory, `{dir}` (default: the current directory)       |
| `--input <k>=<v>`        | a declared input; may be repeated                                      |
| `--file <f>`             | `{file}`, passed as written                                            |
| `--selection <text>`     | `{selection}`                                                          |
| `--selection-file <f>`   | `{selection}`, read from a file; `-` reads stdin up to its end        |
| `--no-input`             | never ask for a missing input                                          |
| `--json`                 | print the result record instead of the text                            |
| `--expect-sha256 <hash>` | refuse the script unless the SHA-256 of its content is this hex value |
| `--no-events`            | write no agent-events run (see [Events](#events))                     |
| `--triggered`            | run with the limits of a run nobody watches (see [Triggered runs](#triggered-runs)) |

The record is `{ status, exitCode?, durationMs, text, changedFiles?, outputError?, droppedTools? }`. `changedFiles` (in a git working tree) are the paths, relative to the repository root, that are modified or untracked at the end and whose content differs from the start; another process in the same tree shows there too. Changes inside submodules are not listed, and the key is absent when the run changed the git configuration (`git status` could start a program it names); the runner's own git calls fetch nothing.

| Exit code | Status      | Meaning                                                                         |
| --------- | ----------- | ------------------------------------------------------------------------------- |
| 0         | `ok`        | the harness succeeded and the output target was applied                         |
| 2         | `refused`   | usage error: unknown flag, missing required input or Ctrl-D at its question (a bad flag prints no record) |
| 3         | `failed`    | the harness could not be started                                                |
| 4         | `error`     | the harness exited non-zero, or the output target failed (`outputError`)        |
| 5         | `timeout`   | the `timeout` of the script passed                                              |
| 6         | `refused`   | every other refusal: the harness was not started                                |
| 130, 143  | `cancelled` | SIGINT, SIGTERM (Windows: 130 for Ctrl-C and Ctrl-Break)                       |

SIGHUP and SIGQUIT cancel a run too (exit codes 129 and 131), unless they are ignored.

When stdin and stderr are terminals, `run` asks on stderr for each missing required input, in the order the script declares them, and shows its `description` and `default`. An empty answer takes the default, or asks again without one; Ctrl-D (Windows: Ctrl-Z, Enter) cancels with exit code 2. Without a terminal, with `--no-input`, `--triggered` or `--selection-file -`, nothing is asked and a missing required input is exit code 2.

```sh
git diff | agent-scripts run review --selection-file -
```

The expanded prompt, with such a selection, is still at most 256 KiB. A library host asks its own way with `run::run_prompting`.

- **Tools:** the `tools` of the script are the only ones the agent has. The harness gets their names (the part before `(`) as the tools that exist and each entry as written as a tool that runs without a prompt. A model or tool entry that starts with `-` or names `bypassPermissions` is refused; a prompt that is an argument and starts with `-` gets a line break before it.
- **Isolation:** the harness settings of the repository stay out (`claude`: `--setting-sources user --strict-mcp-config`); your own user settings apply. `copilot` reads `.github/copilot/settings.json` of the repository and has no flag to skip it, so its scripts are refused.
- **Timeout and cancel:** the process tree of the harness ends: SIGTERM, then SIGKILL after 5 s; on Windows a job object. What a harness leaves running after it ended is ended the same way. On Linux a process that cleared its environment, left the session of the harness and lost its parent within half a second is not found. On macOS a process that left the session of the harness and lost its parent within half a second is not found. A runner that is killed (`kill -9`) ends nothing on macOS; on Linux only the harness itself ends, not what it started (Windows ends everything). Such leftovers do not hold the lock of the script.
- **One run per script:** a second run of the same file is refused while one runs, also through another hard link to it. The file is the one on disk (device and inode; Windows: volume and file index), so a script that is replaced by a new file during a run, as some editors save, counts as another one.
- **Output:** `file` writes a new file and never overwrites; `append` appends. Both stay inside the directory of the run, also through symlinks, and write only after an `ok` run. `append` refuses a target with more than one hard link, wherever the other names are: the run ends `error` and nothing is written. `replace` is left to a host application; the command line refuses it.
- **Limits of the system:** a prompt on the standard input (the built-in `claude`) may have the full 256 KiB. A prompt that is an argument is refused before the start (exit code 6) when it is too long for it: more than 131 071 bytes for the argument on Linux, more than 32 766 UTF-16 units for the whole quoted command line on Windows. The message names `printStdin`. On Windows the harness must be an `.exe`; a `.cmd` file needs a shell.

### Show

```sh
agent-scripts show summarize-file --file notes/a.md          # what run would do
agent-scripts show summarize-file --file notes/a.md --json   # { argv, dir, timeout, output, prompt, printStdin }
```

`show` takes the arguments of `run` and prints the harness argv, the working directory, the timeout (seconds), the output target and the expanded prompt, and says whether the prompt goes to the standard input. It starts no process, writes no file and no events and takes no lock. It never asks for a missing input, also on a terminal, and `--no-input` changes nothing. Where `run --no-input` would end before the harness starts, `show` ends with the same exit code and reason; what only the lock or the start of the process tell (a run already running) it does not see. Details: [`docs/spec.md`](docs/spec.md#show).

### Triggered runs

`run --triggered` (a library host sets `Request::triggered`) is for a run that nobody started and nobody watches, such as a scheduled one ([ADR 0020](https://github.com/GravionLabs/poimen/blob/release/next/docs/adr/0020-triggered-runs-of-agent-scripts.md) of poimen). The runner enforces these limits, or refuses the run; it never falls back to the limits of a manual run. Without the flag a run is as described above.

- **Harness:** only a definition with a list of tools for triggered runs can run: the built-in `claude`, at version 2.1.259 or later (an older one rejects the flags, so the run is an `error`). `copilot` is refused until its tool names are verified. A definition in `config.json` has no such list, so a script of a replaced `claude` is refused.
- **Tools:** the agent gets the tools of the script that are on the list, for `claude` `Read`, `Grep`, `Glob`, `Edit` and `Write`. A trigger never adds one. Shell, subagents, MCP and network tools are dropped, and so is every rule the runner cannot prove to stay inside `{dir}`: a scope must be a relative path or glob without `..` (`Edit(docs/**)`), or the same below `{dir}`; `Grep` and `Glob` take no scope. A scope limits writing; reading is open in all of `{dir}`. `Edit` rules cover `Write`, so the write scopes of a script count for both. The dropped entries are in `droppedTools` of the record, on standard error and in the events.
- **Directory:** `{dir}` is used with its symlinks resolved, and the file tools stay inside it. A run is refused when the directory is the home directory or contains it, when it contains or lies in the configuration of poimen, the runner (on macOS also the [old directory](#user-config-directory)) or `claude`, or when its path cannot be written into a permission rule (`*`, `?`, `[`, `]`, `{`, `}`, a backslash on Unix, a Windows network path).
- **Never written:** at any depth and in any case, a path with a component `.git`, `.agents`, `.claude`, `.poimen`, `.vscode`, `.github`, `.husky`, `.envrc`, `.mcp.json`, `CLAUDE.md`, `CLAUDE.local.md` or `AGENTS.md`. This holds for the agent and for the `path` of the output targets `file` and `append`. In a directory whose own path has such a component the writing tools are dropped.
- **No settings:** `claude` gets `--restricted --safe-mode --setting-sources "" --strict-mcp-config` with an empty MCP config, `--permission-mode dontAsk --permission-prompts none` and the permission rules of the runner: no hooks, plugins, skills, memory files (also no `CLAUDE.md`), allow rules, additional directories or MCP servers of the user or the repository. Your login is used. Settings managed by an administrator still apply.
- **git:** for `changedFiles`, `git status` starts no hook, file system monitor or filter of any git configuration.
- **A run cannot ask:** the runner adds an instruction to the prompt to end with a line that starts with `NEEDS-DECISION:` when a decision is needed. Such a last line, a tool call that `claude` reports as denied, or an answer that does not say whether one was denied ends the run as `error` (exit code 4), and the output target is not applied. Files already written inside `{dir}` stay. `text` is the answer, not the JSON of `claude`.

The limits keep an injected agent inside `{dir}`; they do not make what it writes safe. Review `changedFiles` before you build or run the changed files.

| Outcome of a triggered run                                       | Status      | Exit code | Reason on standard error        |
| ---------------------------------------------------------------- | ----------- | --------- | ------------------------------- |
| the run succeeded and the output target was applied              | `ok`        | 0         | none                            |
| missing required input                                           | `refused`   | 2         | the input                       |
| `claude` could not be started                                    | `failed`    | 3         | why                             |
| the answer asks for a decision                                   | `error`     | 4         | `needs-decision`                |
| a tool call was denied                                           | `error`     | 4         | `denied tool: <names>`          |
| `claude` failed or gave no result, or the output target failed   | `error`     | 4         | why                             |
| the `timeout` of the script passed                               | `timeout`   | 5         | the timeout                     |
| a harness, directory or output path that a triggered run refuses | `refused`   | 6         | why                             |
| SIGINT, SIGTERM                                                  | `cancelled` | 130, 143  | none                            |

The command line checks no trust: it runs the file you name. A host that starts the scripts of a repository passes `--expect-sha256`.

### Events

A run writes one run in the [agent-events](https://github.com/GravionLabs/agent-events) format to `<dir>/<run>.jsonl`, which displays such as the Runs view of poimen read. `<dir>` is one directory per user, created when it is missing: `$XDG_STATE_HOME/agent-events/` when that is an absolute path, else `~/.local/state/agent-events/` (Linux and macOS), or `%LOCALAPPDATA%\agent-events\` (Windows). The run holds `run.started` (the script name as the title, the harness, the model, the process id, the `origin`), one task for the script, a `progress` of it every 5 minutes while the harness runs (so a long run is not taken for an abandoned one; `AGENT_SCRIPTS_PROGRESS_MS` shortens the interval for tests), `task.finished` and `run.finished`; never the prompt or the answer. With `--no-events` nothing is written.

`origin` says where the run comes from: `repo` (`owner/repo` of the remote `origin`, else the absolute path of the repository; the same for all its worktrees), `branch`, `worktree` (its absolute path) and `host` (the host name). A value that does not exist is left out: a run outside a git working tree has no `repo`, `branch` and `worktree`, and one with a detached `HEAD` no `branch`. A user name, password or token in the URL of the remote is never written. The run files of all repositories are in one directory and hold the host name and absolute paths.

After its end a run deletes old run files: of its repository (`origin.repo`) at most 100 finished or abandoned runs stay, the oldest (modification time) go first, each with its `<run>.commands/`. This counts the runs of every writer of that directory, not only those of agent-scripts. A run outside a repository does the same with the runs that have an `origin` without `repo`. A running run, the runs of other repositories and runs without `origin` are never deleted. A run without `run.finished` is abandoned when its process (`jsonl-file.pid`) is gone on this host, or its file has not changed for one hour. A failed delete is a warning on standard error and never fails the run. See the [specification](docs/spec.md#events).

Up to 0.3.0 the run files were in `<git-common-dir>/.agents/events/`. Nothing is written to, moved from or deleted in that directory any more.

| Status      | `outcome`   | `reason`    |
| ----------- | ----------- | ----------- |
| `ok`        | `succeeded` | `done`      |
| `error`     | `failed`    | `error`     |
| `failed`    | `failed`    | `failed`    |
| `timeout`   | `failed`    | `timeout`   |
| `refused`   | `failed`    | `refused`   |
| `cancelled` | `cancelled` | `cancelled` |

A run that is refused before the script is read (an unknown or invalid script, another SHA-256) has no events.

A [triggered run](#triggered-runs) that needs a decision ends with the reason `needs-decision`, one with a denied tool call with `tool-denied` and the tools in `text`. The tool entries it dropped are in `agent-scripts.droppedTools` of `task.finished` and `run.finished` (a very long list is cut).

The environment variable `AGENT_EVENTS_DIR` (an absolute path) replaces that directory.

The environment variable `AGENT_EVENTS_RUN` sets the run id (`[A-Za-z0-9][A-Za-z0-9._-]{0,127}`); without it the run id is a UUIDv7. A run file is only ever created anew: with an id that is not valid or has a file already, a relative `AGENT_EVENTS_DIR`, and after a failed write, the run goes on and a warning goes to stderr.

### Harnesses

`claude` and `copilot` are built in. `config.json` in the [user config directory](#user-config-directory) replaces a definition by its id, as a whole:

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

With `printStdin` true (default false) `printArgs` is passed as it is and the prompt goes to the standard input, followed by the end of the input; without it `printArgs` needs `{prompt}`. A definition without `toolsArgs` or `isolateArgs`, with both `printStdin` and `{prompt}`, or with neither runs no script. A definition of the file has no list of tools for [triggered runs](#triggered-runs). `command` starts with a program name of the `PATH` or an absolute path. A library host whose own `PATH` is short, such as a GUI app, sets `Request::path` (a list as the operating system writes it): the program name and `git` are then looked up there, and both processes get it as their `PATH`. Without it the `PATH` of the calling process is used. The environment variables `AGENT_SCRIPTS_CONFIG_DIR` and `AGENT_SCRIPTS_STATE_DIR` (absolute paths) replace the config directory and the directory of the run locks.

## Install

Download the archive for your platform from the [releases](https://github.com/GravionLabs/agent-scripts/releases) (`agent-scripts-<version>-<target>.tar.gz`, `.zip` on Windows), check it against `SHA256SUMS` and put `agent-scripts` on your `PATH`:

```sh
sha256sum --check --ignore-missing SHA256SUMS
```

Or build it from source with the toolchain of `rust-toolchain.toml`:

```sh
cargo build --release
./target/release/agent-scripts --version
```

### Shell completions and man page

The release archives hold, beside the binary, a completion script per shell and the man page `agent-scripts.1`; `agent-scripts completions <bash|zsh|fish|powershell|elvish>` prints the same scripts. Run these in the unpacked archive.

Bash (needs the `bash-completion` package):

```sh
mkdir -p ~/.local/share/bash-completion/completions
cp agent-scripts.bash ~/.local/share/bash-completion/completions/agent-scripts
```

Zsh, into a directory of your own on the `fpath`:

```sh
mkdir -p ~/.zfunc
cp _agent-scripts ~/.zfunc/
```

and in `~/.zshrc` (keep a `compinit` call you already have, after the `fpath` line):

```sh
fpath=(~/.zfunc $fpath)
autoload -Uz compinit && compinit
```

Fish:

```sh
mkdir -p ~/.config/fish/completions
cp agent-scripts.fish ~/.config/fish/completions/
```

PowerShell, loaded by your profile:

```powershell
New-Item -ItemType Directory -Force (Split-Path $PROFILE)
Copy-Item _agent-scripts.ps1 (Split-Path $PROFILE)
Add-Content $PROFILE '. "$PSScriptRoot/_agent-scripts.ps1"'
```

The man page, on Linux and macOS:

```sh
mkdir -p ~/.local/share/man/man1
cp agent-scripts.1 ~/.local/share/man/man1/
```

## Development

See [AGENTS.md](AGENTS.md) for the rules and the verify commands.

CI tests a pull request on Linux. macOS and Windows run too when it changes code that starts a process or differs per system, `Cargo.toml`, the lockfile, the toolchain or `ci.yml`; a change of documents runs no Rust job. After the merge and for a release all three run. The label `ci:all-systems` runs all three once, for the present head of a pull request; to repeat it after a push, remove it and set it again.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this project, as defined in the Apache-2.0 license, is dual licensed as above, without any additional terms or conditions.
