# Keycloak for the local stack (T1.20). Built from the GitHub release with a
# pinned checksum, so no registry outside Docker Hub is needed. For local work
# only: it runs `start-dev`.
FROM eclipse-temurin:21-jre-noble@sha256:d8c4be3c3bfbb003cf84ce7ad32dd73533cee8f21bd8a0a1f9a38eaddcdfd443
ARG KC_VERSION=26.4.0
ARG KC_SHA256=9fe5f9213ecf83f24b53b27409f3e0f20e10edce36aaa0828778a57c80f07a87
RUN curl -fsSL -o /tmp/keycloak.tar.gz "https://github.com/keycloak/keycloak/releases/download/${KC_VERSION}/keycloak-${KC_VERSION}.tar.gz" \
    && echo "${KC_SHA256}  /tmp/keycloak.tar.gz" | sha256sum -c - \
    && mkdir -p /opt/keycloak \
    && tar -xzf /tmp/keycloak.tar.gz --strip-components=1 -C /opt/keycloak \
    && rm /tmp/keycloak.tar.gz \
    && groupadd --gid 10001 keycloak && useradd --uid 10001 --gid 10001 --no-create-home keycloak \
    && mkdir -p /opt/keycloak/data/import && chown -R 10001:10001 /opt/keycloak
USER 10001:10001
EXPOSE 8180
ENTRYPOINT ["/opt/keycloak/bin/kc.sh"]
CMD ["start-dev", "--import-realm"]
