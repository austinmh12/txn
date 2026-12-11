# txn-server plus the built web app, in one image. txn-admin is included too,
# so the admin can run it with `docker compose run` instead of from the host.
# Build context: the repository root (see docker-compose.yml and .dockerignore).

# ---- build ---------------------------------------------------------------
FROM rust:1-bookworm AS build

# trunk builds the web app; it downloads the wasm-bindgen CLI matching
# Cargo.lock by itself.
ARG TRUNK_VERSION=0.21.14
RUN rustup target add wasm32-unknown-unknown \
    && cargo install trunk --version "${TRUNK_VERSION}" --locked

WORKDIR /src
COPY . .

# Cache mounts keep the registry and target dir between builds; the
# results are copied out of the cached target dir in the same step.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p txn-server -p txn-admin \
    && mkdir -p /out \
    && cp target/release/txn-server target/release/txn-admin /out/

RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/src/target \
    cd crates/txn-web \
    && trunk build --release --dist /out/web

# ---- runtime -------------------------------------------------------------
FROM debian:bookworm-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && apt-get clean \
    && useradd --system --uid 10001 --no-create-home --shell /usr/sbin/nologin txn

COPY --from=build /out/txn-server /out/txn-admin /usr/local/bin/
COPY --from=build /out/web /srv/txn-web

ENV TXN_WEB_DIST=/srv/txn-web \
    TXN_SERVER_ADDR=0.0.0.0:3000 \
    RUST_LOG=info

USER txn
EXPOSE 3000
CMD ["txn-server"]
