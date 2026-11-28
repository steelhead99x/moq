#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 2 || -e "$2" ]]; then
  printf 'Usage: %s input.wav new-output.wav\n' "$0" >&2
  exit 2
fi

input=$(realpath "$1")
output=$(realpath -m "$2")
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
port=${HIKD_DEMO_PORT:-44473}
[[ "$port" =~ ^[0-9]{4,5}$ ]] && (( port >= 1024 && port <= 65535 )) || exit 2
umask 077
mkdir -p "$root/.tmp"
state=$(mktemp -d "$root/.tmp/hikd-voice.XXXXXX")
relay_pid=
cleanup() {
  if [[ -n "$relay_pid" ]]; then
    kill "$relay_pid" 2>/dev/null || true
    wait "$relay_pid" 2>/dev/null || true
  fi
  rm -r -- "$state"
}
trap cleanup EXIT

openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 1 \
  -subj '/CN=hikd voice demo CA' -keyout "$state/root-key.pem" -out "$state/root.pem" >/dev/null 2>&1
openssl req -new -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes \
  -subj '/CN=localhost' -keyout "$state/leaf-key.pem" -out "$state/leaf.csr" >/dev/null 2>&1
printf 'basicConstraints=critical,CA:FALSE\nsubjectAltName=IP:127.0.0.1\nextendedKeyUsage=serverAuth\n' >"$state/leaf.ext"
openssl x509 -req -days 1 -in "$state/leaf.csr" -CA "$state/root.pem" \
  -CAkey "$state/root-key.pem" -CAcreateserial -out "$state/leaf.pem" -extfile "$state/leaf.ext" >/dev/null 2>&1

cat >"$state/relay.toml" <<CONFIG
[listen]
bind = "127.0.0.1:$port"
version = ["moq-lite-07-wip"]
tls.cert = ["$state/leaf.pem"]
tls.key = ["$state/leaf-key.pem"]

[auth]
public = ""
CONFIG

cd "$root"
cargo build --locked -p moq-relay -p moq-e2ee --bin moq-relay --example hikd_voice
target=$(cargo metadata --locked --no-deps --format-version 1 | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')
"$target/debug/moq-relay" "$state/relay.toml" >"$state/relay.log" 2>&1 &
relay_pid=$!
if ! "$target/debug/examples/hikd_voice" "https://127.0.0.1:$port" "$state/root.pem" "$input" "$output"; then
  cat "$state/relay.log" >&2
  exit 1
fi
cmp -- "$input" "$output"
