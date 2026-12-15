# Self-hosted CI runner

The Linux CI jobs (`test` for MSRV and stable, and `deny`) run on a
self-hosted runner with the label `strictpdf`: a Linux container under Podman
on the maintainer's machine. Self-hosted jobs cost no GitHub Actions minutes. The Windows
job still needs a GitHub-hosted runner, so it runs only weekly (Monday 04:00
UTC) and when started by hand (Actions > CI > Run workflow).

The `Conformance` workflow runs nightly at 02:00 UTC on the same runner, and
on demand (Actions > Conformance > Run workflow). It runs `tools/conformance`
on all 998 veraPDF PDF_A-2b/3b test files and `tools/corpus-diff` on the 310
baseline files, and fails when a verdict differs from
`tools/conformance/expected.txt` or a rule outcome changes without an entry
in `tools/corpus-diff/explained.txt`. The job summary lists the deviating
files. GitHub emails the repository owner when a scheduled run fails.

The veraPDF corpus is pinned to commit `bb75f4f`
(`tools/conformance/fetch-corpus.sh`) and kept in the container at
`/home/runner/corpus/veraPDF-corpus`, about 60 MB. Only the first run, and
the first after the container is replaced, downloads it. The `CI` workflow
reuses that checkout: its first step, `tools/fetch-test-corpus.sh`, copies
the 33 curated files from it into `tests/corpus`, which the default
`cargo test` run reads. The weekly Windows job downloads the corpus afresh.

If the runner is offline, the Linux jobs wait in the queue (up to 24 hours)
and start as soon as it is back.

## First setup

1. Give the Podman machine enough room for Rust builds (once):

   ```sh
   podman machine stop
   podman machine set --cpus 4 --memory 8192
   podman machine start
   ```

   Then let the VM restart containers with `--restart=always` when it boots
   (the service is off by default):

   ```sh
   podman machine ssh -- systemctl --user enable podman-restart.service
   ```

   For a rootful machine use `sudo systemctl enable podman-restart.service`
   instead.

2. Build the image from the repository root:

   ```sh
   podman build -t strictpdf-runner tools/ci-runner
   ```

3. Get a registration token. Either on GitHub: repository Settings >
   Actions > Runners > New self-hosted runner, and copy the value after
   `--token` in the Configure step; or with the GitHub CLI:

   ```sh
   gh api -X POST repos/Juergen74/StrictPDF/actions/runners/registration-token --jq .token
   ```

   The token is valid for one hour and only for registering.

4. Start the runner:

   ```sh
   podman run -d --name strictpdf-runner --restart=always \
     -e RUNNER_TOKEN=<token> -e RUNNER_NAME=imac-podman \
     strictpdf-runner
   podman logs -f strictpdf-runner   # wait for "Listening for Jobs"
   ```

   The runner now shows as Idle under Settings > Actions > Runners.

## Day to day

- The container keeps its registration, Cargo cache and build directories,
  so later runs are incremental. After a Mac reboot, run
  `podman machine start`; the restart service then brings the container
  back. If it does not, run `podman start strictpdf-runner`.
- Stop it: `podman stop strictpdf-runner`. Jobs then wait in the queue.

## Updating the image

When the MSRV in `Cargo.toml` or the Containerfile changes, rebuild and
register a fresh container (a new container needs a new token):

```sh
podman rm -f strictpdf-runner
podman build --pull -t strictpdf-runner tools/ci-runner
podman run -d --name strictpdf-runner --restart=always \
  -e RUNNER_TOKEN=<new token> -e RUNNER_NAME=imac-podman strictpdf-runner
```

The runner program updates itself between jobs, so `--pull` is only needed
for new base packages. Remove stale entries under Settings > Actions >
Runners if a container was deleted without `--replace` taking over its name.

## Security

A self-hosted runner executes whatever the workflow files say, for every
pushed branch and pull request. That is fine for this private repository,
where only its collaborators can push. Do not attach this runner to a public
repository. The job runs inside the Podman VM and cannot see files on the Mac.
