#!/usr/bin/env bash
# Puts the veraPDF corpus at the pinned commit into DIR (default
# ~/corpus/veraPDF-corpus) and prints DIR. A sparse, blob-less clone: only the
# folders the conformance and corpus-diff harnesses read are checked out
# (about 60 MB). A copy that is already there is reused, moved to the pinned
# commit if needed and reset, so local edits never leak into a run.
#
# Usage: tools/conformance/fetch-corpus.sh [DIR]
set -euo pipefail

# Keep in step with tests/curated/README.md.
COMMIT=bb75f4f0073d9350dfd058c0162a367e6fadf25e
URL=https://github.com/veraPDF/veraPDF-corpus
FOLDERS=("ISO 32000-1" "ISO 32000-2" "Isartor test files" "TWG test files" PDF_A-2b PDF_A-3b)
DIR=${1:-$HOME/corpus/veraPDF-corpus}

if [ ! -d "$DIR/.git" ]; then
  rm -rf "$DIR"
  mkdir -p "$(dirname "$DIR")"
  git clone --quiet -c core.autocrlf=false --filter=blob:none --no-checkout --sparse "$URL" "$DIR" >&2
fi

cd "$DIR"
git sparse-checkout set "${FOLDERS[@]}" >&2
if ! git cat-file -e "$COMMIT^{commit}" 2>/dev/null; then
  git fetch --quiet origin "$COMMIT" >&2
fi
git -c advice.detachedHead=false checkout --quiet --force "$COMMIT" >&2
git clean --quiet -ffdx >&2
test "$(git rev-parse HEAD)" = "$COMMIT"
pwd
