#!/usr/bin/env bash
# Fills tests/corpus (git-ignored) with the curated 33-file test set that the
# default `cargo test` run reads:
#   - 31 files from the veraPDF corpus at the pinned commit, taken from the
#     checkout that tools/conformance/fetch-corpus.sh keeps in DIR (default
#     ~/corpus/veraPDF-corpus, so an existing checkout is reused);
#   - the 2 files in tests/curated/linearize, which are kept in the
#     repository because one of them is a local derivative.
# Every file is checked against tests/curated/SHA256SUMS. tests/corpus is
# rebuilt from scratch on each run.
#
# Usage: tools/fetch-test-corpus.sh [DIR]
set -euo pipefail

REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
SUMS=$REPO/tests/curated/SHA256SUMS
DEST=$REPO/tests/corpus
SRC=$("$REPO/tools/conformance/fetch-corpus.sh" "$@")

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

rm -rf "$DEST"
mkdir -p "$DEST"
count=0
while IFS= read -r line || [ -n "$line" ]; do
  line=${line%$'\r'}
  [ -n "$line" ] || continue
  want=${line%%  *}
  rel=${line#*  }
  case $rel in
    linearize/*) from=$REPO/tests/curated/$rel ;;
    *) from=$SRC/$rel ;;
  esac
  mkdir -p "$DEST/$(dirname "$rel")"
  cp "$from" "$DEST/$rel"
  got=$(sha256 "$DEST/$rel")
  if [ "$got" != "$want" ]; then
    echo "checksum mismatch: $rel" >&2
    exit 1
  fi
  count=$((count + 1))
done <"$SUMS"
echo "tests/corpus: $count files" >&2
