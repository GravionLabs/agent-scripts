#!/usr/bin/env bash
# Tests ci-changes.sh: bash .github/scripts/ci-changes.test.sh. Run by ci.yml.
set -euo pipefail

script="$(cd "$(dirname "$0")" && pwd)/ci-changes.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0
linux='["ubuntu-24.04"]'
all='["ubuntu-24.04","macos-latest","windows-latest"]'

cd "$work"
git init -q -b base
git config user.name test
git config user.email test@example.com
commit() { git add -A && git commit -qm change; }

mkdir -p src
cat > src/lib.rs <<'RUST'
fn shared() {
    let a = 1;
    let b = 2;
    let c = 3;
    let d = 4;
    let e = 5;
}

/// Differs per system.
#[cfg(windows)]
fn on_windows() {
    let a = 1;
    let b = 2;
    let c = 3;
    let d = 4;
    let e = 5;
}

impl Thing {
    #[cfg(any(
        target_os = "macos",
        target_os = "linux"
    ))]
    fn elsewhere(&self) {
        let f = 6;
    }

    fn method(&self) {
        let name = if cfg!(unix) { "a" } else { "b" };
        let x = 1;
        let y = 2;
        let z = 3;
        let g = 7;
    }

    fn start(&self) {
        Command::new("git");
        let p = 9;
    }
}

fn last() {
    let h = 8;
}
RUST
commit

# The output for a pull request that runs `$1` on the files; the base moves on beside it.
of() {
  git checkout -qB topic base
  eval "$1"
  commit
  git checkout -qB merged base
  echo "$RANDOM" > Cargo.lock
  commit
  git merge -q --no-ff -m merge topic
  bash "$script"
}
# $1: a name; $2: the expected first line, `systems`; $3: the change.
expect() {
  local got
  got="$(EVENT=pull_request ACTION=synchronize of "$3" | head -n 1)"
  [ "$got" = "systems=$2" ] || { echo "FAIL: $1: $got instead of systems=$2" >&2; failures=$((failures + 1)); }
}
new() { echo "mkdir -p '$(dirname "$1")' && echo x > '$1'"; }
replace() { echo "sed -i.bak 's/$1/$2/' src/lib.rs && rm src/lib.rs.bak"; }

for file in README.md docs/spec.md docs/adr/0003-x.md .github/rulesets/main.json .github/workflows/release.yml; do expect "$file" '[]' "$(new "$file")"; done
for file in src/new.rs fixtures/valid/x.md schema/x.json AGENTS.md docs/agents-md-refs/x.md; do expect "$file" "$linux" "$(new "$file")"; done
for file in Cargo.toml rust-toolchain.toml .github/workflows/ci.yml src/process.rs tests/helpers/fake_harness.rs; do expect "$file" "$all" "$(new "$file")"; done
expect "a document and code" "$linux" "$(new docs/x.md) && $(new src/new.rs)"

expect "shared code" "$linux" "sed -i.bak '4s/3/30/' src/lib.rs && rm src/lib.rs.bak"
expect "the end of a function for Windows" "$all" "sed -i.bak '16s/5/50/' src/lib.rs && rm src/lib.rs.bak"
expect "a condition of several lines" "$all" "$(replace 'let f = 6' 'let f = 60')"
expect "a condition inside the function" "$all" "$(replace 'let g = 7' 'let g = 70')"
expect "the function after them" "$linux" "$(replace 'let h = 8' 'let h = 80')"
expect "a condition added before the next function" "$all" "sed -i.bak '8s/.*/#[cfg(unix)]/' src/lib.rs && rm src/lib.rs.bak"
expect "a new condition" "$all" "$(replace 'let h = 8;' 'cfg!(windows);')"
expect "a condition that is no system" "$linux" "$(replace 'let h = 8;' 'cfg!(debug_assertions);')"
expect "a function that starts a process" "$all" "$(replace 'let p = 9' 'let p = 90')"

# The release pull request: its commit was tested by the push.
HEAD_REF=release/next expect "the release pull request" "$linux" "$(new Cargo.toml)"
HEAD_REF=partition/release-3-1 expect "the release pull request of partition" "$linux" "$(new Cargo.toml)"

# $1: a name; EVENT and ACTION come from the caller. HEAD changed only a document.
everything() {
  [ "$(bash "$script" | head -n 1)" = "systems=$all" ] || { echo "FAIL: $1 does not run everything" >&2; failures=$((failures + 1)); }
}
of "$(new docs/x.md)" > /dev/null
EVENT=push everything "a push"
EVENT=workflow_dispatch everything "a run by hand"
EVENT=pull_request ACTION=labeled everything "the label"

# The workflows: `ci` needs every job, and the event of a label stays out of ci.yml.
workflows="$(cd "$(dirname "$script")/../workflows" && pwd)"
if grep -q labeled "$workflows/ci.yml"; then echo "FAIL: ci.yml has the event of a label" >&2; failures=$((failures + 1)); fi
grep -qF "if: github.event.label.name == 'ci:all-systems'" "$workflows/all-systems-label.yml" ||
  { echo "FAIL: another label starts a job" >&2; failures=$((failures + 1)); }
grep -qE '^    needs: \[changes, rust\]$' "$workflows/ci.yml" || { echo "FAIL: ci does not need every job" >&2; failures=$((failures + 1)); }

[ "$failures" -eq 0 ] || exit 1
echo "ci-changes.sh: ok"
