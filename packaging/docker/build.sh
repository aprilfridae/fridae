#!/bin/sh
# Builds the image `fridae-headless` from the server build: run on the Linux computer that will run it (or any, then
# `docker save | docker load` it across). Never pushed to a registry.
#   python3 packaging/build_linux.py --headless && packaging/docker/build.sh
set -e
HERE="$(cd "$(dirname "$0")" && pwd)"; KIT="$(cd "$HERE/../.." && pwd)"
# the build for this computer's own processor (x86_64 or aarch64), never whichever comes first alphabetically
DIR="${FRIDAE_BUILD_DIR:-$KIT/build-out}"
TAR="$DIR/Fridae-linux-$(uname -m)-headless.tar.gz"
[ -f "$TAR" ] || { echo "Not found: $TAR. Build it first: python3 packaging/build_linux.py --headless" >&2; exit 1; }
CTX="$(mktemp -d)"; trap 'rm -rf "$CTX"' EXIT
cp "$HERE/Dockerfile" "$HERE/entrypoint.sh" "$CTX/"
tar -xzf "$TAR" -C "$CTX"
docker build -t fridae-headless "$CTX"
echo "Built the image fridae-headless (from $(basename "$TAR"))."
