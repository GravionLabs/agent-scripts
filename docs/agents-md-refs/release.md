# Releasing

- The release pull request `release: next` into `main` is made and kept current by `.github/workflows/release-branch.yml`, which also closes the issues merged into the branch. A person merges it.
- A release is dispatched on `main`: Actions, Release, Run workflow. The header of `.github/workflows/release.yml` says what it does.
- The release job refuses a re-run after its version commit was pushed, because `main` has moved. Finish such a half-done release by hand: the tag on the version commit, the GitHub Release, the SBOM, the archives and `SHA256SUMS` from the workflow artifact, and the shipped issues and milestones.
- A merge in the moment between the check that `main` has not moved and the checkout of gh-release is not caught.
