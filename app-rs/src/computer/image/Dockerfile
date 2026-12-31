# A server Bot's own computer: a screen, a browser and two small apps. It holds no fridae, no CLI account and no host file.
# fridae builds it by itself the first time a Bot needs it (computer/machine.rs).
FROM debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    xvfb x11-utils openbox xdotool ffmpeg socat chromium ca-certificates dbus-daemon mousepad xterm procps \
    fonts-dejavu-core fonts-liberation fonts-noto-cjk fonts-noto-color-emoji \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --uid 10001 --user-group --create-home --home-dir /home/bot --shell /bin/bash bot \
    && chmod 700 /home/bot
# (made here: a COPY would give the folder the file's mode, and the browser could not look into it)
RUN mkdir -p -m 755 /etc/chromium/policies/managed
COPY --chmod=644 policy.json /etc/chromium/policies/managed/fridae.json
COPY --chmod=644 rc.xml /etc/xdg/openbox/rc.xml
COPY --chmod=755 start /usr/local/bin/computer
ENV DISPLAY=:91 HOME=/home/bot LANG=C.UTF-8 XDG_RUNTIME_DIR=/tmp/runtime
USER 10001:10001
WORKDIR /home/bot
ENTRYPOINT ["/usr/local/bin/computer"]
