#!/usr/bin/env bash
# Registers the runner on first start, then runs it. The registration is kept
# in the container's own filesystem, so `podman start` reuses it; only a new
# container (for example after rebuilding the image) needs a new token.
set -euo pipefail
cd /home/runner

if [ ! -f .runner ]; then
  : "${RUNNER_TOKEN:?set RUNNER_TOKEN to a registration token (see docs/CI_RUNNER.md)}"
  ./config.sh --unattended --replace \
    --url "${RUNNER_URL:-https://github.com/Juergen74/StrictPDF}" \
    --token "$RUNNER_TOKEN" \
    --name "${RUNNER_NAME:-$(hostname)}" \
    --labels strictpdf \
    --work _work
fi

exec ./run.sh
