# syntax=docker/dockerfile:1
# Team build of the vendored Phase engine (engine/phase): two images from one build.
#   --target server   phase-server, with card data generated from this checkout
#   --target web      the browser client on nginx, behind the team password
# Build context: engine/phase, plus this folder as the named context "deploy":
#   docker build -f deploy/phase/Dockerfile --build-context deploy=deploy/phase --target web engine/phase
# CI builds both (.github/workflows/phase-images.yml).
# The release WASM build is memory-hungry; give the builder about 12 GB.

FROM rust:1-bookworm AS build
ARG NODE_VERSION=24.22.1
ARG WASM_BINDGEN_VERSION=0.2.121
ARG JQ_VERSION=1.7.1
RUN curl -fsSL -o /usr/local/bin/jq "https://github.com/jqlang/jq/releases/download/jq-${JQ_VERSION}/jq-linux-amd64" && chmod +x /usr/local/bin/jq
RUN curl -fsSL "https://nodejs.org/dist/v${NODE_VERSION}/node-v${NODE_VERSION}-linux-x64.tar.xz" | tar -xJ -C /usr/local --strip-components=1 \
 && npm install -g pnpm@9.15.9
RUN curl -fsSL "https://github.com/rustwasm/wasm-bindgen/releases/download/${WASM_BINDGEN_VERSION}/wasm-bindgen-${WASM_BINDGEN_VERSION}-x86_64-unknown-linux-musl.tar.gz" \
  | tar -xz -C /usr/local/bin --strip-components=1 --wildcards '*/wasm-bindgen'
WORKDIR /src
# Toolchain first, so it's cached apart from source changes.
COPY rust-toolchain.toml ./
RUN rustup show active-toolchain || rustup toolchain install
COPY . .
# Card data matching this checkout's parser (downloads MTGJSON).
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=phase-target \
    ./scripts/gen-card-data.sh
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=phase-target \
    cargo build -p phase-server --profile server-release --bin phase-server --bin phase-decisions \
 && cp target/server-release/phase-server target/server-release/phase-decisions /usr/local/bin/
# Release WASM + vite. card-data.json in client/public gets bundled.
# Two jobs: the engine and draft WASM crates link with full LTO, and linking both
# at once peaked near 16 GB on a 4-core build.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=phase-target \
    --mount=type=cache,target=/root/.local/share/pnpm/store \
    CARGO_BUILD_JOBS=2 ./scripts/build-selfhost-web.sh

FROM debian:bookworm-slim AS server
LABEL org.opencontainers.image.source=https://github.com/virtu333/mtg-hillengine
COPY --from=build /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --from=build /usr/local/bin/phase-server /usr/local/bin/phase-server
# Turns decision logs into training rows with this image's engine and card data:
#   docker run --rm -v "$PWD:/w" --entrypoint phase-decisions <image> --cards /opt/phase/card-data.json /w/LOG.jsonl.gz
COPY --from=build /usr/local/bin/phase-decisions /usr/local/bin/phase-decisions
COPY --from=build /src/client/public/card-data.json /opt/phase/card-data.json
ARG PHASE_BUILD=local
ENV PORT=9374 PHASE_DATA_DIR=/data RUST_LOG=info PHASE_BUILD=$PHASE_BUILD
EXPOSE 9374
# The card data in the image always replaces the one on the volume, so the
# server's card pool matches its parser after every deploy.
# PHASE_ALLOWED_ORIGIN (the web client's https origin) limits which site may open game sockets.
CMD ["sh", "-c", "mkdir -p \"$PHASE_DATA_DIR\" && cp /opt/phase/card-data.json \"$PHASE_DATA_DIR/card-data.json\" && exec phase-server ${PHASE_ALLOWED_ORIGIN:+--allowed-origin \"$PHASE_ALLOWED_ORIGIN\"}"]

FROM nginxinc/nginx-unprivileged:1.27-alpine AS web
LABEL org.opencontainers.image.source=https://github.com/virtu333/mtg-hillengine
COPY --chmod=0644 client/deploy/phase-web/nginx.conf /etc/nginx/nginx.conf
# Basic auth with the team password (rendered at start by 30-team-auth.sh).
RUN sed -i 's#^    index index.html;#    index index.html;\n    include /tmp/phase-web/auth.conf;#' /etc/nginx/nginx.conf \
 && grep -q 'auth.conf' /etc/nginx/nginx.conf
COPY --chmod=0755 client/deploy/phase-web/40-phase-web-config.sh /docker-entrypoint.d/
COPY --chmod=0755 --from=deploy 30-team-auth.sh /docker-entrypoint.d/
# The team-deck feed 30-team-auth.sh serves when PHASE_WORKSPACE_URL is set.
ENV PHASE_TEAM_DECKS_URL=/feeds/team.json
COPY --from=build /src/client/dist/ /usr/share/nginx/html/
# Trimmed team client (client/src/config/teamMode.ts): Standard, Bo3, team decks.
ENV PHASE_TEAM_MODE=1
EXPOSE 8080
