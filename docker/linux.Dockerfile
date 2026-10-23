# Linux build/test image for Display Rig.
# Usage:
#   docker build -t display-rig-linux -f docker/linux.Dockerfile docker/
#   docker run --rm -v "$PWD:/work" -w /work display-rig-linux cargo test --all
FROM rust:1-bookworm

RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential \
    pkg-config \
    libxkbcommon-dev \
    libxkbcommon-x11-dev \
    libfontconfig1-dev \
    libfreetype6-dev \
    libgl1-mesa-dev \
    libwayland-dev \
    x11-xserver-utils \
    xinput \
 && rm -rf /var/lib/apt/lists/*
