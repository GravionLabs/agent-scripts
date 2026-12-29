# ADR 0001: agent-scripts owns its specification

- Status: Proposed
- Date: 2026-12-24
- Issues: #13, Feature #11, Epic #10

## Context

The format of agent scripts, the command line, the exit codes and the harness definitions were decided in [ADR 0019](https://github.com/GravionLabs/poimen/blob/release/next/docs/adr/0019-agent-scripts-format-and-runner.md) of GravionLabs/poimen. Poimen has since superseded it with its [ADR 0040](https://github.com/GravionLabs/poimen/blob/release/next/docs/adr/0040-scripted-runs-agent-scripts-triggered-runs-and-gh-aw.md), which gathers it with the decisions on triggered runs and gh-aw.

This repository holds the runner, the schema and the fixtures, but the owner of the format is another product. The binary runs from a terminal, cron or CI without any application. A reader has to go to the repository of one host to learn what the tool does, and a change of behavior here is documented there or not at all.

## Decision

The owner chose option B on 2026-11-26 (Epic #10): agent-scripts is a command line tool of its own. A person writes and runs scripts with it alone. Applications embed the library and pin a tag; they are users of the tool, not its owners.

[`docs/spec.md`](../spec.md) is the normative specification. A change of behavior updates it in the same pull request. Decisions about the format and the runner are ADRs of this repository.

This repository takes over from poimen ADR 0019, and from the parts of poimen ADR 0040 that restate it:

- the file format, its schema, validation and tolerance rules, variables and the versioning by `format`;
- the runner and its command line, the result record and the exit codes;
- the harness definitions, the harness call, isolation and tool limits;
- the output targets;
- discovery of project and user scripts and their precedence;
- the agent-events run of a script run.

It also specifies what the runner does for triggered runs (poimen ADR 0020) and for gh-aw files (poimen ADR 0038).

Poimen keeps what a host decides: how it starts a run and shows it, the trust in project scripts, schedules, triggers and consent, the safe outputs of a workflow, bots, and the sessions of scripted runs. Other applications decide the same for themselves.

## Consequences

- One repository answers how a script behaves, and a change and its documentation are reviewed together.
- The poimen ADRs stay as history. Until poimen points them here (a follow-up in that repository), the same rules are written in two places, and `docs/spec.md` counts for the format and the runner.
- A host pins a tag and follows the specification of that tag. A change it needs is proposed here.
- The specification is maintained by hand. A test keeps the schema and the parser in step; nothing checks the rest against the code.

## Alternatives

- **Keep the specification in poimen.** No work now, but the standalone tool stays undocumented on its own and every change of behavior needs a second pull request in another repository.
- **A copy here and the original in poimen.** Two texts that both claim to decide drift apart.
- **The README as the specification.** It is the entry for users; the full rules would bury its usage sections.
