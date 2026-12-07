# syntax=docker/dockerfile:1.7
#
# SKWAD team server (`skwad-server`) as a Linux container.
#
# Built and smoke-tested once on Docker Desktop (7 Dec 2026), not yet on a real
# Linux host or with real footage. See README.md for what was and was not tested.
#
# The server's source is NOT in this repository's branch. It lives on the
# `version-1.1` branch. The build therefore takes it as a named build context
# called `source`: a checkout of version-1.1 (docker-compose.yml passes it from
# SKWAD_SOURCE). Run directly:
#
#   docker build -f server/Dockerfile server \
#     --build-context source=<path to a version-1.1 checkout> -t skwad-server:local
#
# CPU only. The CUDA provider is an opt-in cargo feature and needs the NVIDIA
# toolkit; it is deliberately not part of this first image.

# Debian 13 (trixie), not 12: the prebuilt LibRaw static library that the `rawlib`
# crate ships was built against glibc 2.38 or newer. On bookworm (glibc 2.36)
# the link fails with undefined `__isoc23_*` symbols. Found by the first build.
ARG RUST_IMAGE=rust:1-trixie
ARG RUNTIME_IMAGE=debian:trixie-slim

# ---------------------------------------------------------------- build
FROM ${RUST_IMAGE} AS build

# openssl + pkg-config: ort downloads its ONNX Runtime build over native TLS.
RUN apt-get update \
 && apt-get install -y --no-install-recommends build-essential pkg-config libssl-dev ca-certificates \
 && rm -rf /var/lib/apt/lists/*

WORKDIR /src

# Only what the workspace needs to resolve and build `skwad-server`. The named
# context is a whole checkout, so node_modules, target and the frontend are
# left behind. apps/desktop/src-tauri must be present because it is a workspace
# member, even though it is not built.
COPY --from=source /Cargo.toml /Cargo.lock ./
COPY --from=source /crates ./crates
COPY --from=source /services ./services
COPY --from=source /apps/desktop/src-tauri ./apps/desktop/src-tauri

RUN test -f crates/server/Cargo.toml \
 || (echo "The 'source' build context is not a version-1.1 checkout: crates/server is missing." >&2; exit 1)

# How many compiler processes run at once. A release build of the workspace
# is heavy, so the default leaves most of a workstation free. Raise it on a
# dedicated build machine: --build-arg CARGO_BUILD_JOBS=16
ARG CARGO_BUILD_JOBS=4
ENV CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS}

RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p skwad-server \
 && mkdir -p /out \
 && cp target/release/skwad-server /out/ \
 && (cp target/release/*.so* /out/ 2>/dev/null || true)

# ---------------------------------------------------------------- runtime
FROM ${RUNTIME_IMAGE}

# ffmpeg: video proxies and frame sampling. curl: the health check.
RUN apt-get update \
 && apt-get install -y --no-install-recommends ffmpeg libssl3t64 libstdc++6 ca-certificates curl \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home-dir /library --shell /usr/sbin/nologin skwad \
 && mkdir -p /library /cache /output \
 && chown skwad:skwad /library /cache /output

COPY --from=build /out/ /usr/local/bin/
RUN if ls /usr/local/bin/*.so* >/dev/null 2>&1; then mv /usr/local/bin/*.so* /usr/local/lib/ && ldconfig; fi

COPY healthcheck.sh /usr/local/bin/skwad-healthcheck
RUN chmod 0755 /usr/local/bin/skwad-healthcheck

# Where things live inside the container. The listening address, the database
# address, the NAS roots and any TLS paths are supplied at run time (see
# docker-compose.yml); no port is baked into the image.
ENV SKWAD_SERVER_LIBRARY=/library \
    SKWAD_SERVER_CACHE=/cache

USER skwad
WORKDIR /library
VOLUME ["/library", "/cache"]

ENTRYPOINT ["skwad-server"]
CMD ["run"]
