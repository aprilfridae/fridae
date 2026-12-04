# An Ubuntu 22.04 machine (glibc 2.35, the same as the GitHub build, so what is built here runs on Ubuntu 22.04 and
# later, Debian 12 and Fedora 36 and later) to build and test Fridae for Linux in, with nothing installed on the
# computer running it:
#   docker build -t fridae-build -f packaging/linux/build.Dockerfile packaging/linux
#   docker run --rm -u "$(id -u):$(id -g)" -v "$PWD:/src" -v fridae-cargo:/cargo -w /src fridae-build <command>
# The full app's window is checked on a virtual screen (xvfb-run).
FROM ubuntu:22.04
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
      build-essential pkg-config libssl-dev ca-certificates curl file git \
      libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev libjavascriptcoregtk-4.1-dev \
      python3 python3-venv python3-dev xvfb xauth zenity openssl procps \
      patchelf desktop-file-utils librsvg2-dev libfuse2 \
    && rm -rf /var/lib/apt/lists/*
# Rust: a fixed rustup version, downloaded as a file and checked against its published checksum before it runs
# (not piped from the web into a shell). The toolchain it installs is the current stable one.
ARG RUSTUP_VERSION=1.28.2
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/cargo PATH=/cargo/bin:/opt/rust/bin:$PATH
RUN set -eu; arch="$(uname -m)-unknown-linux-gnu"; \
    base="https://static.rust-lang.org/rustup/archive/${RUSTUP_VERSION}/${arch}"; \
    curl -fsSLo /tmp/rustup-init "$base/rustup-init"; \
    curl -fsSLo /tmp/rustup-init.sha256 "$base/rustup-init.sha256"; \
    echo "$(cut -d' ' -f1 /tmp/rustup-init.sha256)  /tmp/rustup-init" | sha256sum -c -; \
    chmod +x /tmp/rustup-init; \
    CARGO_HOME=/opt/rust /tmp/rustup-init -y --profile minimal --default-toolchain stable --no-modify-path; \
    rm -f /tmp/rustup-init /tmp/rustup-init.sha256; \
    chmod -R a+rX /opt/rustup /opt/rust; \
    mkdir -p /opt/rustup/tmp /opt/rustup/downloads; chmod 1777 /opt/rustup/tmp /opt/rustup/downloads
ENV PATH=/cargo/bin:/opt/rust/bin:$PATH CARGO_HOME=/cargo HOME=/tmp/home
RUN mkdir -p /tmp/home /cargo && chmod 1777 /tmp/home /cargo
