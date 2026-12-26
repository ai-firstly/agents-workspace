FROM node:24-bookworm-slim AS base
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates curl git gh openssh-client tini procps ripgrep python3 build-essential \
    libgtk-3-0 libnss3 libasound2 libgbm1 libxss1 libxtst6 libx11-xcb1 \
    && rm -rf /var/lib/apt/lists/*
RUN groupadd bridge && useradd -M -d /data/home -s /bin/bash -G bridge orca \
    && useradd -M -d /data/control -G bridge gateway

FROM base AS tools
RUN npm install -g @openai/codex@0.180.0 @anthropic-ai/claude-code@2.1.358 && npm cache clean --force

FROM base AS official
ARG TARGETARCH
WORKDIR /release
RUN set -eu; case "${TARGETARCH:-$(dpkg --print-architecture)}" in \
    amd64) asset=orca-linux.AppImage; hash=2ad03fb0137920cd1c182d7a37035809e7b8b12c13ff42b5d672f2f39d3f9563 ;; \
    arm64) asset=orca-linux-arm64.AppImage; hash=2d091dd62d80e38e10a442d1fec17e151ad17a12a02c89ce884efea6466e3149 ;; \
    *) exit 1 ;; esac; \
    curl --proto '=https' --retry 4 --retry-all-errors -fsSL "https://github.com/stablyai/orca/releases/download/v1.4.323/$asset" -o package; \
    echo "$hash  package" | sha256sum -c - && chmod +x package && ./package --appimage-extract >/dev/null; \
    test -s squashfs-root/resources/app.asar.unpacked/out/renderer/web-index.html

FROM base AS official_t3
ARG TARGETARCH
WORKDIR /release-t3
RUN set -eu; case "${TARGETARCH:-$(dpkg --print-architecture)}" in \
    amd64) asset=t3-0.1.18-linux-x64.tar.gz; hash=f0e117ca1fd9319a6161db432f99db7f51ef26d59e1efdb5dd3001eab97f75b2 ;; \
    arm64) asset=t3-0.1.18-linux-arm64.tar.gz; hash=2ca70437fa3e5ab01db0c9f97a8d4a8e9cd5f774815522816536f1ba6ed09bb5 ;; \
    *) exit 1 ;; esac; \
    curl --proto '=https' --retry 4 --retry-all-errors -fsSL "https://github.com/pingdotgg/t3code/releases/download/v0.1.18/$asset" -o package.tar.gz; \
    echo "$hash  package.tar.gz" | sha256sum -c - && mkdir -p /opt/t3 && tar -xzf package.tar.gz --strip-components=1 -C /opt/t3; \
    test -x /opt/t3/t3 && test -s /opt/t3/client/index.html

FROM rust:1.100-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
RUN mkdir src && echo 'fn main(){}' >src/main.rs && cargo build --locked -j 4 && rm -rf src
COPY src src
COPY resources resources
RUN touch src/main.rs && cargo build --locked -j 4 && strip target/debug/agents-workspace

FROM tools
COPY --from=official /release/squashfs-root /opt/orca
COPY --from=official_t3 /opt/t3 /opt/t3
COPY --from=build /src/target/debug/agents-workspace /usr/local/bin/agents-workspace
COPY docker/ /opt/host/
RUN chmod 755 /opt/host/start \
    && ln -s /opt/orca/resources/bin/orca-ide /usr/local/bin/orca-ide \
    && ln -s /opt/t3/t3 /usr/local/bin/t3
WORKDIR /opt/host
ENTRYPOINT ["/usr/bin/tini","-g","--","/bin/bash","/opt/host/start"]
