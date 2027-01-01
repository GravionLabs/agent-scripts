# Changelog

All notable changes to agent-scripts are documented here.
Versioning follows [Semantic Versioning](https://semver.org/).

---

## [0.4.1] — 2026-12-31

### Documentation
- Update CHANGELOG.md for v0.4.1 [skip ci]


## [0.4.0] — 2026-12-29

### Bug Fixes
- **run**: Release the run lock when the run ends (#68)
- **format**: Unknown placeholder or trailing separator in output.path makes the script invalid (#74)
- **run**: Refuse a duplicate script name in any file order (#75)
- **dir**: List a dangling script link as invalid (#76)


### Documentation
- **spec**: Specification and ADR of agent scripts in this repository (#71)
- Run agent scripts from cron, systemd timers and CI (#78)
- Audit AGENTS.md and keep it small in CI (#86)
- Update CHANGELOG.md for v0.4.0 [skip ci]


### Features
- **cli**: New and show subcommands (#72)
- **run**: Ask for missing inputs on a terminal, selection from stdin (#73)
- **events**: Write progress events during long runs (#77)
- **format**: One user config directory per platform (#83)
- ⚠️ **Breaking**: **run**: Pass the prompt on stdin (new Harness.print_stdin, Harness::argv without the claude prompt) (#85)
- **cli**: Shell completions and man page (#92)
- ⚠️ **Breaking**: **events**: Write runs to the directory of the user instead of .agents/events, with their origin (#93)
- **events**: Keep at most 100 run files (#94)


### Refactoring
- **test**: One integration test binary per crate (#68)


## [0.3.0] — 2026-12-20

### Bug Fixes
- License agent-scripts under MIT OR Apache-2.0 (#56)


### Documentation
- Update CHANGELOG.md for v0.3.0 [skip ci]


### Features
- **runner**: Request carries a PATH for the program lookup (#58) (#59)


## [0.2.0] — 2026-12-14

### Documentation
- Update CHANGELOG.md for v0.2.0 [skip ci]


### Features
- Read GitHub Agentic Workflow files as agent scripts (#48) (#49)


### Security
- Renovate opens one grouped pull request on release/next (#43) (#44)


## [0.1.1] — 2026-11-30

### Documentation
- Update CHANGELOG.md for v0.1.1 [skip ci]


## [0.1.0] — 2026-11-26

### Bug Fixes
- **release**: Tag the commit that was built, not the tip of main (#23) (#31)
- **output**: Refuse an append target that is a hard link (#22) (#30)


### Documentation
- Describe agent-scripts without naming the host applications (#8)
- Update CHANGELOG.md for v0.1.0 [skip ci]


### Features
- **format**: Parse, validate and list agent scripts (#3) (#6)
- **run**: Run an agent script with the harness in print mode (#1) (#7)
- **events**: Write an agent-events run per script run (#4) (#9)



