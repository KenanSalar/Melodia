# shellcheck shell=bash
# Sourced by the regen scripts beside it for `ed25519_keygen`.

# A fresh key pair, public at $1 and secret at $2, with no password, so each sign takes -W too.
# Ed25519 is the only kind minisign-verify reads: minisign 2 makes an SLH-DSA key unless given -E,
# and 0.x makes Ed25519 and exits on -E as an unknown option.
ed25519_keygen() {
  local usage
  usage="$(minisign -h 2>&1 || true)"
  if [[ $usage == *$'\n-E '* ]]; then
    minisign -G -E -W -p "$1" -s "$2" >/dev/null
  else
    minisign -G -W -p "$1" -s "$2" >/dev/null
  fi
}
