#!/bin/sh
# Runs Fridae as PUID:PGID (Unraid's nobody:users, 99:100, unless set), owning /home/fridae. Pair from another Fridae
# (Settings > Other computers, Pair). For a code instead: `docker exec -u 99:100 fridae fridae-headless --pair`.
set -e
PUID="${PUID:-99}"; PGID="${PGID:-100}"
if [ "$(id -u)" = "0" ]; then
    getent group "$PGID" >/dev/null || groupadd -o -g "$PGID" fridae
    getent passwd "$PUID" >/dev/null || useradd -o -u "$PUID" -g "$PGID" -d /home/fridae -s /bin/sh fridae
    mkdir -p /home/fridae
    chown "$PUID:$PGID" /home/fridae
    exec setpriv --reuid="$PUID" --regid="$PGID" --clear-groups env HOME=/home/fridae "$@"
fi
exec "$@"
