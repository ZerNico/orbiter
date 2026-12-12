# syntax=docker/dockerfile:1
# Orbiter without a window: the server, with the web UI inside it. See compose.yaml.

FROM node:24-slim AS web
RUN npm install --global pnpm@10.33.2
WORKDIR /src
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml ./
COPY apps/web/package.json apps/web/
COPY apps/desktop/package.json apps/desktop/
RUN --mount=type=cache,target=/root/.local/share/pnpm/store \
    pnpm install --frozen-lockfile --filter @orbiter/web
COPY apps/web apps/web
# The map scales the zone editor shares with the server.
COPY crates/server/src/game/data/map_scales.json crates/server/src/game/data/
RUN pnpm -C apps/web build

FROM rust:1.95-slim-trixie AS server
WORKDIR /src
COPY rust-toolchain.toml ./
RUN rustup toolchain install
COPY Cargo.toml Cargo.lock ./
COPY .cargo .cargo
COPY crates crates
COPY apps/headless apps/headless
# A workspace member, so cargo reads its manifest; it isn't built here.
COPY apps/desktop/src-tauri apps/desktop/src-tauri
COPY --from=web /src/apps/web/dist apps/web/dist
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p orbiter-headless && cp target/release/orbiter-headless /orbiter

FROM debian:trixie-slim
# HTTPS to DarkOrbit checks certificates against the system's store.
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
RUN useradd --system --uid 10001 --home-dir /data orbiter && mkdir /data && chown orbiter /data
COPY --from=server /orbiter /usr/local/bin/orbiter
USER orbiter
ENV ORBITER_BIND=0.0.0.0:7419 ORBITER_DATA=/data
VOLUME /data
EXPOSE 7419
ENTRYPOINT ["orbiter"]
