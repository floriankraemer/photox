# syntax=docker/dockerfile:1

ARG RUST_VERSION=1.100.0

# base: official pinned Rust toolchain plus common build tools.
FROM rust:${RUST_VERSION}-slim-bookworm AS base

ENV DEBIAN_FRONTEND=noninteractive

RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates curl build-essential pkg-config git \
    && rm -rf /var/lib/apt/lists/*

RUN rustup component add clippy rustfmt

WORKDIR /workspace

# linux-builder: toolchain plus the libraries egui/winit/rfd need, for fmt/clippy/tests.
FROM base AS linux-builder

RUN apt-get update && apt-get install -y --no-install-recommends \
        libxkbcommon-dev libxkbcommon-x11-0 \
        libwayland-dev libwayland-client0 \
        libx11-dev libxcursor-dev libxi-dev libxrandr-dev libxcb1-dev \
        libgtk-3-dev libgl1 libgl1-mesa-dri libegl1 xvfb xauth \
    && rm -rf /var/lib/apt/lists/*

# World-writable on purpose: containers run as the host checkout owner's uid (see Makefile), unknown at build time,
# and the named registry volume inherits these permissions. Local build image only, never deployed.
RUN mkdir -p /usr/local/cargo/registry && chmod 0777 /usr/local/cargo/registry # NOSONAR

ENV CARGO_TARGET_DIR=/workspace/target

# deb-builder: linux-builder plus cargo-deb, for the .deb package.
FROM linux-builder AS deb-builder

RUN cargo install --locked cargo-deb

# windows-builder: mingw-w64 cross toolchain for the windows-gnu target.
FROM base AS windows-builder

RUN apt-get update && apt-get install -y --no-install-recommends \
        mingw-w64 \
    && rm -rf /var/lib/apt/lists/* \
    && rustup target add x86_64-pc-windows-gnu

ENV CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc

COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,id=photox-target-windows,target=/workspace/target \
    cargo build --release --locked --target x86_64-pc-windows-gnu -p px-gui \
    && mkdir -p /out && cp target/x86_64-pc-windows-gnu/release/photox.exe /out/

FROM scratch AS windows-artifact
COPY --from=windows-builder /out/ /windows/

# msi-builder: wixl turns packaging/windows/photox.wxs plus the exe into an MSI.
FROM debian:bookworm-slim AS msi-builder

RUN apt-get update && apt-get install -y --no-install-recommends msitools wixl \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /workspace
USER nobody
