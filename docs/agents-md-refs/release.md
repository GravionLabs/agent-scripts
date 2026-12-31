# Releasing

- Half-done release: the version commit and the tag are pushed in one push, so both are there or neither. With neither, start the release by hand. With the tag, do not rely on a re-run or a new start: they end green and write nothing. Finish by hand what is missing: the GitHub Release (publish it when it is a draft), the SBOM, the archives and `SHA256SUMS` from the workflow artifact, and the shipped issues and milestones.
