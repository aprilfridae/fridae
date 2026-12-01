# A Debian 13 machine to build and test Fridae for Linux in, with nothing installed on the computer running it:
#   docker build -t fridae-build -f packaging/linux/build.Dockerfile packaging/linux
#   docker run --rm -u "$(id -u):$(id -g)" -v "$PWD:/src" -v fridae-cargo:/cargo -w /src fridae-build <command>
# The full app's window is checked on a virtual screen (xvfb-run).
FROM debian:13
RUN apt-get update && apt-get install -y --no-install-recommends \
      build-essential pkg-config libssl-dev ca-certificates curl file git \
      libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev libjavascriptcoregtk-4.1-dev \
      python3 python3-venv python3-dev xvfb xauth zenity openssl procps \
    && rm -rf /var/lib/apt/lists/*
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/cargo PATH=/cargo/bin:/opt/rust/bin:$PATH
RUN curl -sSf https://sh.rustup.rs | CARGO_HOME=/opt/rust sh -s -- -y --profile minimal --default-toolchain stable --no-modify-path \
    && chmod -R a+rwX /opt/rustup /opt/rust
ENV PATH=/opt/rust/bin:$PATH CARGO_HOME=/cargo HOME=/tmp/home
RUN mkdir -p /tmp/home /cargo && chmod 1777 /tmp/home /cargo
