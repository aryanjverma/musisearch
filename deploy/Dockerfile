# syntax=docker/dockerfile:1
#
# musisearch API server image (linux/amd64 and linux/arm64).
#
# Build from the repo root:
#   docker build -f deploy/Dockerfile -t musisearch .
#
# Run with the corpus and snapshot mounted at /data:
#   docker run -d --name musisearch -p 127.0.0.1:8080:8080 \
#     -v /srv/musisearch/data:/data \
#     -e MUSISEARCH_ALLOWED_ORIGINS=https://musisearch.vercel.app \
#     -e MUSISEARCH_TRUST_PROXY=1 \
#     musisearch
#
# Build a snapshot with the bundled CLI (same image, same engine version):
#   docker run --rm -v /srv/musisearch/data:/data musisearch \
#     musisearch --corpus /data/corpus build-index --out /data/index.msidx

ARG RUST_VERSION=1
ARG DEBIAN_SUITE=bookworm

FROM rust:${RUST_VERSION}-${DEBIAN_SUITE} AS builder
WORKDIR /src/engine
COPY engine/ ./
# Cache mounts keep the cargo registry and target dir between builds.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/engine/target \
    cargo build --release --locked --bins \
 && mkdir -p /out \
 && cp target/release/musisearch-server target/release/musisearch /out/

FROM debian:${DEBIAN_SUITE}-slim AS runtime
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates tini \
 && rm -rf /var/lib/apt/lists/* \
 && groupadd --system --gid 10001 musisearch \
 && useradd --system --uid 10001 --gid musisearch --home-dir /nonexistent --shell /usr/sbin/nologin musisearch \
 && mkdir -p /data && chown musisearch:musisearch /data
COPY --from=builder /out/musisearch-server /out/musisearch /usr/local/bin/

# All configuration is via env; override with -e or an --env-file.
ENV MUSISEARCH_HOST=0.0.0.0 \
    MUSISEARCH_PORT=8080 \
    MUSISEARCH_CORPUS=/data/corpus \
    MUSISEARCH_INDEX_FILE=/data/index.msidx \
    MUSISEARCH_RATE_LIMIT=60 \
    RUST_LOG=info

USER musisearch
VOLUME ["/data"]
EXPOSE 8080
# tini forwards SIGTERM to the server so `docker stop` shuts it down gracefully.
ENTRYPOINT ["/usr/bin/tini", "--"]
CMD ["musisearch-server"]
