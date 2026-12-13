# Tracersaurus UI image (T1.17). Build context: frontend/.
#   docker build --build-context api=api -t tracersaurus-ui frontend
# One image for every environment: OIDC and API settings come from environment
# variables at container start (docker/entrypoint.sh). Base images are pinned by
# digest; update the tag and the digest together.

FROM node:24.15.0-trixie-slim@sha256:291be77873bc04731968cacf82f0fcef17cee8cf200c6b6951e2bcab41560eb7 AS build
ENV NG_CLI_ANALYTICS=false
WORKDIR /src
COPY package.json package-lock.json ./
RUN --mount=type=cache,target=/root/.npm npm ci --no-audit --no-fund
COPY . .
# The API client is generated from the contract at build time (task T1.10).
# The contract comes in as a named build context: --build-context api=api
COPY --from=api openapi.yaml /api/openapi.yaml
RUN npm run build -- --configuration production

# Unprivileged nginx (user 101, port 8080), mainline: the 1.30 stable image still
# ships nginx 1.30.6 with open CVEs. The full nginx.conf is replaced, so the base
# image's conf.d and entrypoint scripts are not used.
FROM nginxinc/nginx-unprivileged:1.31.7-alpine-slim@sha256:a8cb0f33d51fa107c96fd2bd3a71aaf564ec131e9d2bdf8700944f0ed8b170d7
# The base is rebuilt less often than Alpine publishes fixes; take them at build
# time (the image scan in CI fails on HIGH or CRITICAL findings).
USER root
RUN apk upgrade --no-cache
COPY docker/nginx.conf /etc/nginx/nginx.conf
COPY docker/security-headers.conf /etc/nginx/security-headers.conf
COPY --chmod=0555 docker/entrypoint.sh /usr/local/bin/tracersaurus-ui
# Owned by root and read-only for nginx.
COPY --from=build /src/dist/frontend/browser /usr/share/nginx/html
EXPOSE 8080
USER 101:101
ENTRYPOINT ["/usr/local/bin/tracersaurus-ui"]
