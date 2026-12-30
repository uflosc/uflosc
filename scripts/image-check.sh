#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Starts an image for the first time and uses it. First the way someone running deploy/compose.yaml does: the designer is
# there, nobody gets in without a login, agents have an address of their own. Then without a login, as inside the
# container only: a cloud is made from a text and is still there after the container was made anew. A login with a running
# kernoid is what nix/test-login.nix tests.
#
#   scripts/image-check.sh [IMAGE]
#
# IMAGE is an image of this checkout (default uflosc:local, from `docker build -t uflosc:local .`). Needs Docker with
# Compose and curl; publishes on 127.0.0.1:$HTTP_PORT and the port after it (18180 unless set), and leaves nothing behind.
set -euo pipefail

image=${1:-uflosc:local}
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
port=${HTTP_PORT:-18180}
name=uflosc-image-check
export UFLOSC_IMAGE=$image

compose() { docker compose -p "$name" --project-directory "$work" -f "$work/compose.yaml" -f "$work/ports.yaml" "$@"; }
cleanup() {
    status=$?
    if [ "$status" != 0 ]; then
        compose logs --tail 50 >&2 || true
        docker logs --tail 50 "$name-alone" >&2 || true
    fi
    compose down -v --remove-orphans >/dev/null 2>&1 || true
    docker rm -f "$name-alone" >/dev/null 2>&1 || true
    docker volume rm "$name-alone" >/dev/null 2>&1 || true
    rm -rf "$work"
}
trap cleanup EXIT
step() { printf '== %s\n' "$*"; }
fail() { printf 'FAILED: %s\n' "$*" >&2; exit 1; }
status_of() { curl -s -o /dev/null -w '%{http_code}' "$@"; }
eventually() { # a command, tried for half a minute
    for _ in $(seq 1 30); do
        "$@" >/dev/null 2>&1 && return 0
        sleep 1
    done
    fail "still not: $*"
}

cp "$root/deploy/compose.yaml" "$root/deploy/uflosc.toml" "$work/"
echo "a secret for this check only" >"$work/client-secret"
chmod 755 "$work" && chmod 644 "$work/client-secret" "$work/uflosc.toml"
# Other ports than the compose file's own, so that the check does not collide with a server already running.
printf 'services:\n  uflosc:\n    ports: !override ["127.0.0.1:%s:18110", "127.0.0.1:%s:18111"]\n' \
    "$port" "$((port + 1))" >"$work/ports.yaml"

step "$image starts, with a login"
compose up -d
eventually curl -fsS "http://127.0.0.1:$port/"
curl -fsS "http://127.0.0.1:$port/" | grep -qi '<!doctype html' || fail "no designer"
answer=$(status_of "http://127.0.0.1:$port/api/v1/cloud")
[ "$answer" = 401 ] || fail "the cloud answers $answer to somebody who did not log in"
answer=$(status_of "http://127.0.0.1:$((port + 1))/")
[ "$answer" = 404 ] || fail "the agents' address answers $answer where the designer would be"

step "it ends by itself when asked to"
compose stop -t 20
code=$(docker inspect -f '{{.State.ExitCode}}' "$(compose ps -a -q uflosc)")
[ "$code" = 0 ] || fail "it ended with $code"

step "without a login: a cloud from a text, inside the container"
alone() {
    docker run -d --name "$name-alone" --read-only --cap-drop ALL -v "$name-alone:/data" "$image" serve --data /data >/dev/null
    eventually docker exec "$name-alone" uflosc describe
}
alone
printf 'uflosc = 1\n\n[network.inside]\ncidr = "10.10.0.0/24"\n' >"$work/cloud.toml"
# `preview` ends with 2 where something would change.
preview=$(docker exec -i "$name-alone" uflosc preview --json - <"$work/cloud.toml") || [ "$?" = 2 ] || fail "no preview"
code=$(sed -n 's/^  "code": "\([0-9a-f]*\)".*/\1/p' <<<"$preview")
docker exec -i "$name-alone" uflosc apply --preview "$code" - <"$work/cloud.toml"
docker rm -f "$name-alone" >/dev/null
alone
# To a file first: grep -q ends at the first match, and with pipefail what still writes to it would count as failed.
docker exec "$name-alone" uflosc licenses >"$work/licenses.txt"
grep -qx svelte "$work/licenses.txt" || fail "the licences of the web app are not in the program"
docker cp "$name-alone:/usr/share/doc/uflosc/." - | tar -t | grep -q web-app-licenses.txt || fail "the image does not have the licences"
docker exec "$name-alone" uflosc describe | grep -q '10.10.0.0/24' || fail "the network is gone"

echo "$image: OK"
