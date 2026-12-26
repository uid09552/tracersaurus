# Helm chart

Task T1.11 ([#27](https://github.com/uid09552/tracersaurus/issues/27)). Chart: `deploy/helm/tracersaurus/`.

## What it installs

| Part | Kind | Notes |
| --- | --- | --- |
| backend | Deployment, Service (8080) | `tracersaurus serve`; liveness `/healthz`, readiness `/readyz` (needs the database). |
| migration | Job, Helm hook `pre-install,pre-upgrade` | `tracersaurus migrate`; an advisory lock in the command serializes concurrent runs. A failed migration stops the upgrade. |
| frontend | Deployment, Service (8080) | The UI image, configured by environment variables only. |
| gateway | ConfigMap, Deployment, Service (80, 443) | APISIX standalone ([gateway.md](gateway.md)); a changed configuration rolls the pods. |
| budgets | PodDisruptionBudget (backend, frontend, gateway) | One pod stays up during a node drain; only for components with more than one replica (`podDisruptionBudget.enabled`). |
| network policies | NetworkPolicy | The backend and the UI accept traffic only from the gateway pods. |

Every container runs as non-root with a read-only root file system, no capabilities, `RuntimeDefault` seccomp and resource limits; no pod mounts a service account token. The chart never passes `--dev-mode`.

The worker Deployment (`worker.enabled`, default on) parses uploaded SBOMs and sends webhooks; its database login role must be a member of `tracersaurus_worker`.

**Webhooks** are off until `webhooks.allowedHosts` names hosts. Then `webhooks.signingKey.existingSecret` is required; the backend, the worker and the migration job get the settings ([operations.md](operations.md#webhooks), which also has the egress note):

```sh
kubectl create secret generic tracersaurus-webhooks --from-literal=WEBHOOK_SIGNING_KEY="$(openssl rand -base64 32)"
helm upgrade tracersaurus deploy/helm/tracersaurus --reuse-values \
  --set 'webhooks.allowedHosts={hooks.example.com}' \
  --set webhooks.signingKey.existingSecret=tracersaurus-webhooks
```

**Not included:** a Postgres (the database is an external service) and an Ingress (expose the gateway service, type `LoadBalancer` or your ingress).

## Install

After the install, `helm status` prints how to reach the gateway and how to create the first tenant (`templates/NOTES.txt`).

The chart holds no secrets. Create three Secrets first:

```sh
kubectl create secret generic tracersaurus-db --from-literal=DATABASE_URL='postgres://user:password@host:5432/tracersaurus'
kubectl create secret generic tracersaurus-oidc --from-literal=OIDC_CLIENT_SECRET='...'
# The key of the gateway's session cookie (ADR 0020); the same for every gateway replica.
kubectl create secret generic tracersaurus-oidc-session --from-literal=OIDC_SESSION_SECRET="$(openssl rand -hex 32)"
kubectl create secret tls tracersaurus-tls --cert=tls.crt --key=tls.key
```

```sh
helm install tracersaurus deploy/helm/tracersaurus \
  --set images.backend.repository=REGISTRY/tracersaurus-backend --set images.backend.tag=TAG \
  --set images.frontend.repository=REGISTRY/tracersaurus-ui --set images.frontend.tag=TAG \
  --set oidc.issuer=https://idp.example.org/realms/acme --set oidc.audience=tracersaurus \
  --set oidc.clientSecret.existingSecret=tracersaurus-oidc \
  --set oidc.sessionSecret.existingSecret=tracersaurus-oidc-session \
  --set database.existingSecret=tracersaurus-db \
  --set ui.origin=https://tracersaurus.example.org \
  --set tls.existingSecret=tracersaurus-tls --set tls.sni=tracersaurus.example.org
```

Required values are checked when rendering; a missing one fails with its name. The gateway runs the browser login as a confidential client ([ADR 0020](../decisions/0020-gateway-oidc-login.md)): `oidc.clientId` defaults to `oidc.audience` (Keycloak); for Auth0 set the Regular Web Application's client id and `oidc.scope="openid profile offline_access"`. The redirect addresses are `<ui.origin>/auth/callback` and `<ui.origin>/signed-out`; register them at the identity provider.

**Upgrading from a chart with `oidc.uiClientId`** (breaking): create the session Secret above and set `oidc.sessionSecret.existingSecret`; change the identity provider's client from a public single-page client to the confidential gateway client with the two redirect addresses ([Keycloak](oidc-keycloak.md), [Auth0](oidc-auth0.md)); remove `oidc.uiClientId`; then `helm upgrade`. Users sign in again once. The database must be reachable from the migration job and the backend; the identity provider from the backend and the gateway.

**Upgrading to rollbacks** (migration `2027-01-06-000000_stage_rollback`): all backend and worker pods must run the new version before the first rollback is recorded, because older code reads a `rolledBack` event as a plan. The migration fills a new table from the existing stage events; on a very large database this takes about as long as the upgrade that added the staging board's derived table ([ADR 0024](../decisions/0024-current-stage-status.md)). Once a rollback is recorded, the migration cannot be undone (its down migration fails rather than delete history).

## The gateway files

Helm reads only files inside the chart, so `deploy/helm/tracersaurus/files/apisix/` holds copies of `deploy/apisix/config.yaml` and `apisix.yaml`. After changing the gateway configuration, copy both files; `make helm-test` fails while they differ.

The gateway container's root file system is read-only. Its `conf/` directory starts as a copy of the image's plus the two files (an init container), and its logs and nginx temporary directories are empty directories.

## Checks

* `make helm-test` (`deploy/helm/test.sh`; needs `helm` or Docker, and curl): files in sync, `helm lint --strict`, rendering, the values schema (`values.schema.json` refuses zero replicas and an unknown service type), **no dev-mode flag in any template or value**, every required value refused when empty, only secret references for credentials, the security rules above counted over the rendered workloads, and `kubeconform --strict` against the Kubernetes 1.34 schemas.
* `make kind-test-helm` (`deploy/helm/kind-test.sh`; needs Docker, kind, kubectl, helm): builds the images, installs PostgreSQL and the chart in a kind cluster, checks that the migration ran, the pods are ready, the gateway answers (the Signed-out page and `config.json` 200 without a session, no token on `/mcp` 401; the cluster has no identity provider, so the browser login is covered by the gateway and Compose tests, an API key reaches the backend, `/healthz` and `/metrics` 404), the UI's security headers pass `deploy/check-ui-headers.sh` (CSP without external origins and with self-hosted fonts only, nosniff, referrer policy, HSTS, no framing; its self-test runs in `make verify`), another pod cannot reach the backend or the UI directly (a control shows the pod has network access), then upgrades (three backend pods) and rolls back. CI runs both in `.github/workflows/helm.yml`.

**The database** is outside the chart (managed service or your own). Restrict it on its side to the backend and the worker pods; the chart cannot write that policy for a server it does not own.

## Releasing the chart

A tag `vX.Y.Z` (or `vX.Y.Z-rc.1`, a pre-release) runs `.github/workflows/publish-images.yml`:

1. It builds, tests, scans and pushes the backend and UI images to `ghcr.io/<owner>/` with the tag `X.Y.Z` (and `latest` unless it is a pre-release).
2. The `chart` job reads the digest of each pushed image and runs `deploy/helm/pin-images.py`, which writes repository, tag and `sha256:` digest of both images into `values.yaml` (the gateway image already carries its digest). Then it checks that the chart renders exactly `repository:X.Y.Z@sha256:...`.
3. `helm package --version X.Y.Z --app-version X.Y.Z` makes `tracersaurus-X.Y.Z.tgz`. The package, the pinned `values.yaml` and `SHA256SUMS` are attached to a GitHub release with generated notes.
4. The chart is also pushed as an OCI artifact: `helm install tracersaurus oci://ghcr.io/<owner>/charts/tracersaurus --version X.Y.Z ...` (same values as above; the images need no `--set`).

The repository's `values.yaml` keeps empty tags, because a digest exists only after the images are built. The release does not sign the images and does not publish an SBOM of Tracersaurus itself (T9.5 asks for both; they are not done).

## Helm repository in `charts/` (Argo CD)

The folder `charts/` is a Helm repository: packaged charts plus `index.yaml`. The packaged chart
is pinned to a release (image tag and digest), so it installs exactly those images.

```sh
helm repo add tracersaurus https://raw.githubusercontent.com/uid09552/tracersaurus/main/charts
helm install tr tracersaurus/tracersaurus --version 0.5.0 -f my-values.yaml
```

Argo CD Application (Helm repository as the source):

```yaml
apiVersion: argoproj.io/v1alpha1
kind: Application
metadata: { name: tracersaurus, namespace: argocd }
spec:
  project: default
  source:
    repoURL: https://raw.githubusercontent.com/uid09552/tracersaurus/main/charts
    chart: tracersaurus
    targetRevision: 0.5.0
    helm:
      valueFiles: [] # or values: | ... (database.existingSecret, oidc, tls, ...)
  destination: { server: https://kubernetes.default.svc, namespace: tracersaurus }
  syncPolicy: { syncOptions: [CreateNamespace=true] }
```

Argo CD needs read access to the repository (a private repository needs credentials in Argo CD,
type `helm`). Add a new release with
`deploy/helm/build-repo.sh VERSION BACKEND_DIGEST FRONTEND_DIGEST` (digests are in the
`publish-images` run) and commit `charts/`; `index.yaml` lists all packages in the folder.
`REPO_URL` changes the address written into the index, for example for GitHub Pages.
