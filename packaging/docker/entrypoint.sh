#!/bin/sh
# Runs Fridae as PUID:PGID (Unraid's nobody:users, 99:100, unless set), owning /home/fridae. Pair from another Fridae
# (Settings > Other computers, Pair). For a code instead: `docker exec -u 99:100 fridae fridae-headless --pair`.
set -e
PUID="${PUID:-99}"; PGID="${PGID:-100}"
# the AIs run commands as this user, so it is never root (a root run would also give them the whole host's network and files)
case "$PUID" in
    ''|*[!0-9]*) echo "PUID must be a number (it is '$PUID')." >&2; exit 1 ;;
esac
case "$PGID" in
    ''|*[!0-9]*) echo "PGID must be a number (it is '$PGID')." >&2; exit 1 ;;
esac
# 0, 00, 000 ... are all root, so compare as numbers; expr reads 007 as 7 (the shell's own arithmetic would read it as octal)
# (expr exits 1 when its answer is 0, which set -e would turn into a silent stop, hence the || true)
PUID="$(expr "$PUID" + 0 || true)"; PGID="$(expr "$PGID" + 0 || true)"
if [ -z "$PUID" ] || [ -z "$PGID" ]; then
    echo "PUID and PGID must be plain numbers (they are '$PUID' and '$PGID')." >&2; exit 1
fi
if [ "$PUID" -eq 0 ]; then
    echo "PUID=0 would run Fridae and the AIs it starts as root. Use another user id (Unraid: 99)." >&2; exit 1
fi
if [ "$(id -u)" = "0" ]; then
    getent group "$PGID" >/dev/null || groupadd -o -g "$PGID" fridae
    getent passwd "$PUID" >/dev/null || useradd -o -u "$PUID" -g "$PGID" -d /home/fridae -s /bin/sh fridae
    mkdir -p /home/fridae
    chown "$PUID:$PGID" /home/fridae
    exec setpriv --reuid="$PUID" --regid="$PGID" --clear-groups env HOME=/home/fridae "$@"
fi
exec "$@"
