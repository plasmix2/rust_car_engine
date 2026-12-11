#!/bin/sh
# Build dependencies for the Linux release, run inside the rust:1-bullseye container.
# Debian 11 is out of support: its security updates now live only on archive.debian.org (the image
# already has some installed, so the matching -dev packages must come from there), and the rest
# will follow. Use the regular mirror for the main repository and fall back to the archive.
set -eu
PKGS="libasound2-dev libudev-dev pkg-config"
SEC="deb http://archive.debian.org/debian-security bullseye-security main"
use() {
    rm -f /etc/apt/sources.list.d/*
    printf 'deb %s bullseye main\n%s\n' "$1" "$SEC" > /etc/apt/sources.list
    apt-get -o Acquire::Check-Valid-Until=false update && apt-get install -y --no-install-recommends $PKGS
}
use http://deb.debian.org/debian || use http://archive.debian.org/debian
# the image's Rust may be older than the crates need
rustup toolchain install stable --profile minimal
rustup default stable
