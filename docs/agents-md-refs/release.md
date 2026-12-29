# Releasing

- The release pull request `release: next` into `main` is made and kept current by `.github/workflows/release-branch.yml`, which also closes the issues merged into the branch. A person merges it.
- The merge into `main` releases: every push to `main`, also a fix that goes there directly. A commit message with the CI skip marker starts no run. The header of `.github/workflows/release.yml` says what the run does.
- A start by hand (Actions, Release, Run workflow) releases `main` too, for example when no run is left to do it. With `dry-run` it only builds, on any branch.
- A run whose version is tagged already ends green and writes nothing. When `main` moved during a run of a push, its release job writes nothing and ends green; the run of the newer commit releases both.
- Half-done release: the version commit and the tag are pushed in one push, so both are there or neither. With neither, start the release by hand. With the tag, do not rely on a re-run or a new start: they end green and write nothing. Finish by hand what is missing: the GitHub Release (publish it when it is a draft), the SBOM, the archives and `SHA256SUMS` from the workflow artifact, and the shipped issues and milestones.
