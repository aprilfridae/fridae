#!/bin/sh
# Runs Fridae as PUID:PGID (Unraid's nobody:users, 99:100, unless set), owning /home/fridae. Pair from another Fridae
# (Settings > Other computers, Pair). For a code instead: `docker exec -u 99:100 fridae fridae-headless --pair`.
set -e
PUID="${PUID:-99}"; PGID="${PGID:-100}"
# the AIs run commands as this user, so it is never root (a root run would also give them the whole host's network and files)
case "$PUID" in
    ''|*[!0-9]*) echo "PUID must be a number (it is '$PUID')." >&2; exit 1 ;;
    0) echo "PUID=0 would run Fridae and the AIs it starts as root. Use another user id (Unraid: 99)." >&2; exit 1 ;;
esac
case "$PGID" in
    ''|*[!0-9]*) echo "PGID must be a number (it is '$PGID')." >&2; exit 1 ;;
esac
if [ "$(id -u)" = "0" ]; then
    getent group "$PGID" >/dev/null || groupadd -o -g "$PGID" fridae
    getent passwd "$PUID" >/dev/null || useradd -o -u "$PUID" -g "$PGID" -d /home/fridae -s /bin/sh fridae
    mkdir -p /home/fridae
    chown "$PUID:$PGID" /home/fridae
    exec setpriv --reuid="$PUID" --regid="$PGID" --clear-groups env HOME=/home/fridae "$@"
fi
exec "$@"
