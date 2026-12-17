# Updater manifest

`latest.json` in this directory is what shipped copies of MultiZone poll to
discover updates. It is **generated** — the release workflow writes it via
`scripts/write-updater-manifest.mjs` and commits it alongside the version
bump. Do not edit it by hand; the next release will overwrite it.

It lives in the repository, at a fixed path, because the
`releases/latest/download/...` URL is a browser redirect while
`raw.githubusercontent.com` serves a committed file directly. That path is baked
into `tauri.conf.json` as the updater endpoint, so it must stay stable across
releases.

The repository is public, so the app asks GitHub with no credentials. Only if
GitHub answers 404, 401 or 403 does it retry once with the read token built in
at release time (`UPDATER_READ_TOKEN`), and only for GitHub's own hosts. An
expired token therefore no longer stops updates.

The file is absent until the first release is published under this scheme. Until
then the in-app check reports that no manifest was found, which is expected.
