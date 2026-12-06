# Orbiter

A DarkOrbit bot with a web UI, for many accounts at once. It runs as a desktop app or in Docker on a server.

- Modules: NPC Killer, Collect, Kill & Collect, Palladium, the Galaxy Gates, Hades, Quarantine, Eternal
  Blacklight, Cubikon, Zen, Black Light and the other events, Follow, PvP, Quest, Base Builder and more
- Behaviours that run beside them: safety and repair, auto loadout and range, abilities, pet, upgrades, ore
  selling, the auction, logging out and others
- Schedules and rotations per account, proxies per account, a captcha solver
- A live map, stats, death replays and a log for each account

## Install

### Desktop

Download the installer for your system from [Releases](https://github.com/ZerNico/orbiter/releases): a `.dmg` for
macOS (Apple Silicon), `-setup.exe` for Windows, an `.AppImage` or `.deb` for Linux. The server runs inside the app;
there's no login, and accounts live in the OS's app-data folder.

The builds aren't signed yet. On macOS, after moving it to Applications:

```sh
xattr -dr com.apple.quarantine /Applications/Orbiter.app
```

On Windows, SmartScreen asks first: More info, then Run anyway.

When a login meets a captcha, the app opens a window to solve it in.

### Docker

The image is `ghcr.io/zernico/orbiter` (amd64 and arm64). While the repository is private, log in to the registry
once with a [token](https://github.com/settings/tokens) that has `read:packages`:

```sh
docker login ghcr.io -u <github user>
```

Then, in a folder with this repository's [`compose.yaml`](compose.yaml):

```sh
echo 'ORBITER_PASSWORD=choose-a-good-one' > .env
docker compose up -d
```

Open `http://<host>:7419` and log in with that password. Accounts live in the `orbiter-data` volume.

- **Update**: `docker compose pull && docker compose up -d`. `latest` is the newest release; pin a version with
  `ORBITER_VERSION=v0.2.0` in `.env`.
- **TLS**: put it behind your reverse proxy. nginx needs `proxy_set_header Host $host` and WebSocket upgrades passed
  through. The session cookie is `Secure` when the proxy says the request came over https (`X-Forwarded-Proto`).
- **Captchas**: Docker has no window to solve them in. Set up YesCaptcha under Accounts → Captcha solver…, or log in
  with a session id.
- **From source**: `docker compose up -d --build` builds the image from this checkout instead.

### Configuration

The headless server (Docker, or the `orbiter-headless` binary) reads these:

| Variable           | Default          | What                                                                        |
| ------------------ | ---------------- | --------------------------------------------------------------------------- |
| `ORBITER_BIND`     | `127.0.0.1:7419` | The server's address (`0.0.0.0:7419` in Docker)                             |
| `ORBITER_DATA`     | `./data`         | Accounts and the session key (`/data` in Docker)                            |
| `ORBITER_PASSWORD` | none             | Operator password; required when reachable from the network                 |
| `ORBITER_AUTH`     | unset            | `none`: no login at all, for behind a reverse proxy that does it (Authelia) |

A session lasts 30 days, across restarts. Without a password (bound to loopback), the server logs a one-time
`login code` to paste into the UI instead. With `ORBITER_AUTH=none` the proxy's login is the only one, so don't publish
the port: reach Orbiter only through the proxy.

The game's item and gate icons come from DarkOrbit's CDN on first use and are kept in `icons/` in the data
directory.

## Develop

Needs Rust (rustup installs the pinned toolchain), Node 24 and pnpm. The desktop app also needs Tauri's
[prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS. [AGENTS.md](AGENTS.md) has the rules a
change follows.

```sh
pnpm install
pnpm dev            # server on 127.0.0.1:7419 + the UI with hot reload (Vite prints its URL)
pnpm dev:desktop    # the desktop app, its UI from Vite with hot reload
pnpm check          # format, lint, types and tests; run before committing
pnpm fmt            # format everything
pnpm build          # the web UI, then the `orbiter-headless` binary with the UI inside it
pnpm build:desktop  # the desktop installer for this OS, in target/release/bundle/
pnpm proto:update   # read the protocol from the current game client and pin it (docs/protocol.md)
```

With `pnpm dev`, the UI asks to log in: paste the `login code` from the server's log. A code works once; restart
the server for a new one. The desktop app logs its window in by itself.

The API's TypeScript types (`apps/web/src/generated/`) come from `crates/server/src/api/` and are rewritten by
`cargo test` (part of `pnpm check`). Commit them with the Rust change.

| Path                     | What                                                                                               |
| ------------------------ | -------------------------------------------------------------------------------------------------- |
| `crates/server`          | `orbiter-server`: the HTTP and WebSocket server (library)                                          |
| `crates/protocol`        | `orbiter-protocol`: the game protocol, generated from a spec                                       |
| `crates/protocol-tool`   | `orbiter-protocol-tool`: reads that spec from the game client                                      |
| `apps/headless`          | `orbiter-headless`: runs the server without a window                                               |
| `apps/desktop/src-tauri` | `orbiter-desktop`: the Tauri app, with the server inside it                                        |
| `apps/web`               | The React UI, for both                                                                             |
| `docs/`                  | [The protocol](docs/protocol.md), [recordings](docs/recordings.md), [OpenOrbit](docs/openorbit.md) |

Each way of running has its own port and data, so they can run at the same time:

| Run                       | Server                   | UI                     | Data                                   |
| ------------------------- | ------------------------ | ---------------------- | -------------------------------------- |
| `pnpm dev`                | `127.0.0.1:7419`         | Vite, the port it says | `./data`                               |
| `pnpm dev:desktop`        | `127.0.0.1:7417`         | Vite on `5175`         | the OS app-data folder, `…desktop-dev` |
| the installed desktop app | `127.0.0.1`, a free port | from the server        | the OS app-data folder                 |
| Docker                    | `0.0.0.0:7419`           | from the server        | the `orbiter-data` volume              |

The server serves the built UI (`apps/web/dist`) itself: release builds carry it inside the binary, debug builds
read it from disk. Two more variables are for development: `ORBITER_URL`, where Vite's `/api` proxy points, and
`ORBITER_TEST_SERVER`, a local test server's game address (`127.0.0.1:8081`), whose website
(`ORBITER_TEST_WEBSITE`, by default the same address) takes the website's calls (see [docs/openorbit.md](docs/openorbit.md)).

### Releasing

```sh
pnpm release 0.2.0   # on a clean, up-to-date main: sets Cargo.toml's version, commits and tags v0.2.0
git push origin main v0.2.0
```

The tag starts `release.yaml`. It builds the desktop installers on their own runners (macOS arm64 dmg, Windows x64
setup, Linux x64 AppImage and deb) and the Docker image for amd64 and arm64, pushed as `ghcr.io/zernico/orbiter:v0.2.0`.
Then it creates a draft GitHub release with the installers and the commits since the previous tag. Check the draft
and publish it by hand; publishing moves the image's `latest` tag to it. A tag that doesn't match Cargo.toml's
version fails the build. Running the Build workflow by hand is a dry run: the installers as the run's artifacts
(kept 7 days) and the image built but not pushed.

CI (`ci.yaml`) runs `pnpm check` on every push to main and every pull request.
