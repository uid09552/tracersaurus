# Design: signed images and Helm chart (#285)

Status: **awaiting approval.** Changes CI permissions; no API, database or behavior of the running system.

## Decision (tool chosen by the user: GitHub attestations)

In `publish-images.yml`, for every push to `main` and every `vX.Y.Z` tag:

1. After the push, read the digest of each image. Create a CycloneDX SBOM of it with the Trivy that the scan already uses (no new tool).
2. Attest build provenance and the SBOM for the digest with `actions/attest-build-provenance` and `actions/attest-sbom`, pinned by commit, pushed to the registry.
3. For a tag, attest the packaged chart file and the pushed OCI chart the same way, and add the SBOMs to the GitHub release (the workflow already creates it).
4. Verify what was published and fail if it does not verify:
   `gh attestation verify oci://ghcr.io/<owner>/<image>@<digest> --repo <owner>/tracersaurus --signer-workflow <owner>/tracersaurus/.github/workflows/publish-images.yml --source-ref refs/heads/main` (for a release `refs/tags/vX.Y.Z`)
   The same step checks that the command fails with another `--repo`. `--source-ref` matters: without it a branch that edits the workflow could attest an image that passes.
5. `docs/guides/helm.md` shows the command and the expected identity.

Permissions: `id-token: write` and `attestations: write` on the two publish jobs only. Pull requests never publish.

An unsigned image has no attestation, so the command fails for it.

## Limits

* The workflow can only be proven by running it: the image part after the merge to `main`, the chart part at the next tag. Before that, only a lint and a test of the script parts are possible.
* It signs what GitHub built. It does not protect against a change merged into `main`.
* No admission policy is shipped; an operator who wants one configures it.

## Proposed ADR 0029

"Published images and charts carry keyless GitHub attestations (provenance and SBOM). Chosen over cosign: no key, one tool, verification with `gh`. Cost: verifying needs the `gh` CLI or a Sigstore verifier."
