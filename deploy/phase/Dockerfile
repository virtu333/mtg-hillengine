# syntax=docker/dockerfile:1
# Team build of the vendored Phase engine (engine/phase): two images.
#   --target server   phase-server, with card data generated from this checkout
#   --target web      the browser client on nginx, behind the team password
# Build context: engine/phase, plus this folder as the named context "deploy":
#   docker build -f deploy/phase/Dockerfile --build-context deploy=deploy/phase --target web engine/phase
#
# The work is split into stages that depend only on what they read, so each can
# be cached on its own and built in parallel:
#   mtgjson     MTGJSON downloads, refreshed weekly (MTGJSON_WEEK)
#   carddata    card data from the oracle parser (Rust sources + mtgjson)
#   server-bin  the game server (Rust sources only)
#   decisions-bin  the decision-log exporter shipped with it (Rust sources only)
#   wasm        the release WASM (Rust sources only)
#   client      Vite bundle (client sources + card data + wasm)
# A client-only change reuses the four Rust stages. CI builds carddata,
# server-bin, decisions-bin and wasm as parallel jobs (.github/workflows/phase-images.yml).
# Locally, BuildKit also runs them in parallel; the release WASM link alone needs
# about 12 GB, so give the builder plenty of memory or build one target at a time.

# The web image already live. Its hashed assets are carried into the new image
# (see the "carried" stage), so a browser still running the previous build can
# fetch them after a deploy.
# CI passes ghcr.io/virtu333/phase-web:latest. The default, the empty stage
# "no-previous-web", keeps fresh, local and fork builds from pulling it.
ARG PREVIOUS_WEB_IMAGE=no-previous-web

FROM rust:1-bookworm AS toolchain
ARG NODE_VERSION=24.22.1
ARG WASM_BINDGEN_VERSION=0.2.121
ARG JQ_VERSION=1.7.1
RUN curl -fsSL -o /usr/local/bin/jq "https://github.com/jqlang/jq/releases/download/jq-${JQ_VERSION}/jq-linux-amd64" && chmod +x /usr/local/bin/jq
RUN curl -fsSL "https://nodejs.org/dist/v${NODE_VERSION}/node-v${NODE_VERSION}-linux-x64.tar.xz" | tar -xJ -C /usr/local --strip-components=1 \
 && npm install -g pnpm@9.15.9
RUN curl -fsSL "https://github.com/rustwasm/wasm-bindgen/releases/download/${WASM_BINDGEN_VERSION}/wasm-bindgen-${WASM_BINDGEN_VERSION}-x86_64-unknown-linux-musl.tar.gz" \
  | tar -xz -C /usr/local/bin --strip-components=1 --wildcards '*/wasm-bindgen'
WORKDIR /src
COPY rust-toolchain.toml ./
RUN rustup show active-toolchain || rustup toolchain install

# MTGJSON inputs. Pass MTGJSON_WEEK (e.g. 2026-W51) to refresh them weekly;
# without it they are fetched once and kept.
FROM toolchain AS mtgjson
ARG MTGJSON_WEEK=none
COPY scripts/lib/mtgjson-fetch.sh scripts/lib/
COPY scripts/fetch-token-sets.sh scripts/
COPY --chmod=0755 --from=deploy fetch-mtgjson.sh /usr/local/bin/
RUN echo "MTGJSON week: $MTGJSON_WEEK" && fetch-mtgjson.sh

# Everything the Rust builds read. Client sources stay out, so a client change
# doesn't rebuild Rust.
FROM toolchain AS rust-src
COPY Cargo.toml Cargo.lock ./
COPY .cargo .cargo
COPY crates crates
COPY data data
COPY protocol protocol
COPY fixtures fixtures

# Card data matching this checkout's parser. gen-card-data.sh also regenerates
# the token and subtype catalogs in crates/phase-ast/data from MTGJSON. All three
# Rust builds embed the committed catalogs (PHASE_KEEP_EMBEDDED_CATALOG), so they
# always match; the regenerated files are exported only so CI can say when the
# commit has fallen behind.
FROM rust-src AS carddata
COPY scripts/gen-card-data.sh scripts/fetch-token-sets.sh scripts/
COPY scripts/lib scripts/lib
COPY --from=mtgjson /src/data/mtgjson data/mtgjson
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=phase-target-tool \
    PHASE_KEEP_EMBEDDED_CATALOG=1 MTGJSON_SKIP_REFRESH=1 ./scripts/gen-card-data.sh

FROM scratch AS carddata-out
COPY --from=carddata /src/client/public/ /public/
COPY --from=carddata /src/crates/phase-ast/data/ /catalog/

FROM rust-src AS server-bin
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=phase-target-server \
    cargo build -p phase-server --profile server-release --bin phase-server \
 && cp target/server-release/phase-server /usr/local/bin/

# On its own because each binary runs link-time optimization over the whole
# engine (about 9 minutes on a CI runner); CI does the two side by side.
FROM rust-src AS decisions-bin
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=phase-target-server \
    cargo build -p phase-server --profile server-release --bin phase-decisions \
 && cp target/server-release/phase-decisions /usr/local/bin/

# Each Rust stage's result on its own. CI builds these on separate runners and
# hands the files to the image build as contexts of the same names
# (--build-context server-out=...), which then replace these stages.
FROM scratch AS server-out
COPY --from=server-bin /usr/local/bin/phase-server /
FROM scratch AS decisions-out
COPY --from=decisions-bin /usr/local/bin/phase-decisions /

# Release WASM. Two jobs: the engine and draft WASM crates link with full LTO,
# and linking both at once peaked near 16 GB on a 4-core build.
FROM rust-src AS wasm
COPY scripts/build-wasm.sh scripts/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=phase-target-wasm \
    CARGO_BUILD_JOBS=2 ./scripts/build-wasm.sh release

FROM scratch AS wasm-out
COPY --from=wasm /src/client/src/wasm/ /

# Vite bundle. card-data.json in client/public gets bundled.
FROM toolchain AS client
COPY . .
COPY --from=carddata-out /public/ client/public/
COPY --from=wasm-out / client/src/wasm/
# build-selfhost-web.sh builds the WASM first; it is already built in the wasm stage.
RUN --mount=type=cache,target=/root/.local/share/pnpm/store \
    printf '#!/bin/sh\necho "WASM: prebuilt in the wasm stage"\n' > scripts/build-wasm.sh \
 && ./scripts/build-selfhost-web.sh

FROM debian:bookworm-slim AS server
LABEL org.opencontainers.image.source=https://github.com/virtu333/mtg-hillengine
COPY --from=toolchain /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --chmod=0755 --from=server-out /phase-server /usr/local/bin/phase-server
# Turns decision logs into training rows with this image's engine and card data:
#   docker run --rm -v "$PWD:/w" --entrypoint phase-decisions <image> --cards /opt/phase/card-data.json /w/LOG.jsonl.gz
COPY --chmod=0755 --from=decisions-out /phase-decisions /usr/local/bin/phase-decisions
COPY --from=carddata-out /public/card-data.json /opt/phase/card-data.json
ARG PHASE_BUILD=local
ENV PORT=9374 PHASE_DATA_DIR=/data RUST_LOG=info PHASE_BUILD=$PHASE_BUILD
EXPOSE 9374
# The card data in the image always replaces the one on the volume, so the
# server's card pool matches its parser after every deploy.
# PHASE_ALLOWED_ORIGIN (the web client's https origin) limits which site may open game sockets.
CMD ["sh", "-c", "mkdir -p \"$PHASE_DATA_DIR\" && cp /opt/phase/card-data.json \"$PHASE_DATA_DIR/card-data.json\" && exec phase-server ${PHASE_ALLOWED_ORIGIN:+--allowed-origin \"$PHASE_ALLOWED_ORIGIN\"}"]

# A returning browser runs an earlier build from its service worker until the
# new one takes over, and that build asks for its own hashed files. Without them
# nginx answers 404 or index.html and the game fails to start ("WebAssembly
# compile: HTTP status code is not ok", "Failed to parse card database"). So the
# new image also serves the files of the two builds before it, taken from the
# live image (deploy/phase/carry-web-assets.sh).
FROM alpine:3.20 AS no-previous-web
RUN mkdir -p /usr/share/nginx/html
FROM ${PREVIOUS_WEB_IMAGE} AS previous-web
FROM alpine:3.20 AS carried
COPY --from=previous-web /usr/share/nginx/ /prev/
COPY --from=client /src/client/dist/ /dist/
COPY --chmod=0755 --from=deploy carry-web-assets.sh /usr/local/bin/
RUN cd /dist && { find assets -type f 2>/dev/null; find . -maxdepth 1 -type f -name 'card-data-*.json*' | sed 's#^\./##'; } | sort > /own.txt \
 && carry-web-assets.sh /prev /own.txt /out \
 && cp "$(ls /dist/card-data-*.json | head -n 1)" /out/html/card-data.json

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
COPY --from=carried /out/html/ /usr/share/nginx/html/
COPY --from=carried /out/builds/ /usr/share/nginx/builds/
COPY --from=client /src/client/dist/ /usr/share/nginx/html/
# Trimmed team client (client/src/config/teamMode.ts): team formats, Bo3, team decks.
ENV PHASE_TEAM_MODE=1
EXPOSE 8080
