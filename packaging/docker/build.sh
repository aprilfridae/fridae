#!/bin/sh
# Builds the image `fridae-headless` from the server build: run on the Linux computer that will run it (or any, then
# `docker save | docker load` it across). Never pushed to a registry.
#   python3 packaging/build_linux.py --headless && packaging/docker/build.sh
set -e
HERE="$(cd "$(dirname "$0")" && pwd)"; KIT="$(cd "$HERE/../.." && pwd)"
TAR="$(ls "${FRIDAE_BUILD_DIR:-$KIT/build-out}"/Fridae-linux-*-headless.tar.gz | head -1)"
CTX="$(mktemp -d)"; trap 'rm -rf "$CTX"' EXIT
cp "$HERE/Dockerfile" "$HERE/entrypoint.sh" "$CTX/"
tar -xzf "$TAR" -C "$CTX"
docker build -t fridae-headless "$CTX"
echo "Built the image fridae-headless (from $(basename "$TAR"))."
