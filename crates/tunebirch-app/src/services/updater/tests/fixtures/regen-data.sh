#!/usr/bin/env bash
# Regenerate the `test-data.*`, `test-data-nohash.minisig` + `test-pubkey.b64` fixtures used by
# the base `minisign_tests`: one key signing `test-data.bin` prehashed, and `test-data-nohash.bin`
# in the legacy format `verify_stream` refuses.
#
# Same EPHEMERAL contract as `regen-versioned.sh`: keypair generated fresh, no password, secret
# discarded at the end. Not signed by the production minisign key.
#
# Run from the repo root:
#   bash crates/tunebirch-app/src/services/updater/tests/fixtures/regen-data.sh

set -euo pipefail

FIX="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=SCRIPTDIR/minisign-keygen.sh
source "$FIX/minisign-keygen.sh"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
cd "$TMP"

ed25519_keygen data.pub data.key

printf 'hello tunebirch updater test\n' > test-data.bin
cp "$FIX/test-data-nohash.bin" test-data-nohash.bin

minisign -SHW -s data.key -m test-data.bin >/dev/null
minisign -SlW -s data.key -m test-data-nohash.bin >/dev/null

cp test-data.bin "$FIX/test-data.bin"
cp test-data.bin.minisig "$FIX/test-data.minisig"
cp test-data-nohash.bin.minisig "$FIX/test-data-nohash.minisig"
cp data.pub "$FIX/test-pubkey.b64"

echo "regenerated: test-data.bin, test-data.minisig, test-data-nohash.minisig, test-pubkey.b64"
