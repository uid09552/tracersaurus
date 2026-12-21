# Tracersaurus UI image (T1.17). Build context: frontend/.
#   docker build --build-context api=api -t tracersaurus-ui frontend
# One image for every environment: the API base path comes from an environment
# variable at container start (docker/entrypoint.sh); the gateway runs the login
# (ADR 0020). Base images are pinned by digest; update the tag and the digest together.

FROM node:26.15.1-trixie-slim@sha256:a74d637856659a6f5bb7e8e815a0c9c0be1901711ae0d0279c1e8a53e8d0c27e AS build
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
