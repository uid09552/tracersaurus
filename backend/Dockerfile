# Tracersaurus backend image (T1.16). Build context: backend/.
#   docker build --build-context api=api -t tracersaurus backend
# One binary, `tracersaurus`; its subcommands (`serve`, and later `migrate` and
# `worker`) are chosen by the container's arguments. Base images are pinned by
# digest; update the tag and the digest together.

# Matches backend/rust-toolchain.toml. Same Debian release as the runtime stage,
# so the binary never needs a newer glibc than the image has.
FROM rust:1.94.1-slim-trixie@sha256:cf09adf8c3ebaba10779e5c23ff7fe4df4cccdab8a91f199b0c142c53fef3e1a AS build
WORKDIR /src
COPY . .
# The contract, embedded for /swagger. It lies beside backend/, so it comes from
# a second build context: --build-context api=api.
COPY --from=api openapi.yaml /api/openapi.yaml
# Cache mounts keep the registry and compiled dependencies between builds
# without putting them in a layer.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked --package tracersaurus \
    && cp target/release/tracersaurus /tracersaurus

# Distroless: glibc and libgcc only, no shell, no package manager.
FROM gcr.io/distroless/cc-debian13:nonroot@sha256:147226966a55b5d45e282d5c504872f2b0abcc2ef2a3a7eba44f8e175f872bdd
COPY --from=build /tracersaurus /usr/local/bin/tracersaurus
# The service binds to loopback by default; inside a container it must listen on
# all interfaces. Exposure is controlled by the network policy and the gateway.
ENV TRACERSAURUS_BIND=0.0.0.0:8080
EXPOSE 8080
# nonroot (65532), numeric so Kubernetes can check runAsNonRoot.
USER 65532:65532
ENTRYPOINT ["/usr/local/bin/tracersaurus"]
CMD ["--help"]
