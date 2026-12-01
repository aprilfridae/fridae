# Fridae with no window, in a container (for Unraid, or any Docker host on the home network). Built by build.sh from
# the server build (build_linux.py --headless); never pushed to a registry.
#   docker run -d --init --name fridae --network host --hostname <its name> -e PUID=99 -e PGID=100 \
#     -v /mnt/user/appdata/fridae:/home/fridae fridae-headless
# /home/fridae holds everything that lasts: the AIs' sign-ins, Fridae's settings and data, Documents/Fridae Studios
# and the projects made there. PUID=0 is refused: the AIs run commands as that user. `--init` reaps what the AIs leave behind (Fridae is not a PID 1). Host networking, so the other computers find it (UDP 47529) and reach it (TCP 47530).
FROM debian:13-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates curl git openssl procps nodejs npm \
    && rm -rf /var/lib/apt/lists/*
COPY fridae-headless/ /opt/fridae/
COPY entrypoint.sh /usr/local/bin/fridae-entrypoint
RUN chmod 755 /usr/local/bin/fridae-entrypoint /opt/fridae/fridae-headless
ENV PUID=99 PGID=100 HOME=/home/fridae NPM_CONFIG_PREFIX=/home/fridae/.local PATH=/home/fridae/.local/bin:/opt/fridae:$PATH
VOLUME /home/fridae
STOPSIGNAL SIGTERM
ENTRYPOINT ["fridae-entrypoint"]
CMD ["fridae-headless"]
