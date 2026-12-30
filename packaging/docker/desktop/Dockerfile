# This separate image contains no Fridae installation, CLI accounts or host files.
FROM debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    xvfb x11-utils openbox xdotool scrot mousepad xterm fonts-dejavu-core dbus-daemon \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --uid 10001 --user-group --no-create-home bot
COPY --chmod=755 start /usr/local/bin/desktop
ENV DISPLAY=:91 HOME=/home/bot LANG=C.UTF-8 XDG_RUNTIME_DIR=/tmp/runtime
USER 10001:10001
ENTRYPOINT ["/usr/local/bin/desktop"]
