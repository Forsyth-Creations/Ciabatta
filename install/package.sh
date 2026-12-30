#!/usr/bin/env bash
# Pack a macOS or Linux release archive: the binary, its installer and the
# Python wheel, flat. CI runs this; the wheel must already be in python-dist/.
#
#   install/package.sh <binary> <archive.tar.gz>
set -euo pipefail

binary=$1 archive=$2
root=$(cd "$(dirname "$0")/.." && pwd)

staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT
cp "$binary" "$staging/ciabatta"
cp "$root/install/install.sh" "$root"/python-dist/*.whl "$staging/"
(cd "$staging" && tar czf archive.tar.gz ciabatta install.sh *.whl)
mv "$staging/archive.tar.gz" "$archive"
