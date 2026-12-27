<p align="center">
  <img src="docs/assets/memora-logo.png" alt="Memora" width="96" height="96">
</p>

<h1 align="center">Memora</h1>

<p align="center"><b>Second brain for your AI.</b><br>Long-term memory for AI agents, on your own server.</p>

<p align="center">
  <a href="https://github.com/Codrihub/memora/releases/latest"><img src="https://img.shields.io/github/v/release/Codrihub/memora?sort=semver" alt="Latest release"></a>
  <a href="https://www.npmjs.com/package/@codrihub/memora"><img src="https://img.shields.io/npm/v/@codrihub/memora?logo=npm&label=npm" alt="npm: @codrihub/memora"></a>
  <a href="https://github.com/Codrihub/memora/actions/workflows/ci.yml"><img src="https://github.com/Codrihub/memora/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/Codrihub/memora" alt="License: AGPL-3.0"></a>
  <a href="https://github.com/Codrihub/memora/pkgs/container/memora"><img src="https://img.shields.io/badge/ghcr.io-codrihub%2Fmemora-blue?logo=docker" alt="Docker image"></a>
</p>

<p align="center">
  <a href="https://memora.codrihub.tech">Website</a> ·
  <a href="https://memora.codrihub.tech/docs">Documentation</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="https://www.npmjs.com/package/@codrihub/memora">npm</a> ·
  <a href="https://github.com/Codrihub/memora/releases">Releases</a>
</p>

<p align="center"><code>npm install -g @codrihub/memora</code></p>

Memora is a self-hosted memory vault for AI agents. Notes are plain markdown
files in a git-backed folder. Agents read and write them over the Model Context
Protocol (MCP); you browse, edit and govern them in a web UI. One Rust binary
serves the HTTP API, the MCP endpoint, the web UI and realtime updates on a
single port, with all server state in one embedded SQLite database.

## Screenshots

![Overview](docs/screenshots/overview.jpg)

| | |
|---|---|
| ![Approvals](docs/screenshots/approvals.jpg) **Approvals**: an agent asks, you see every line, you decide | ![Mnemo](docs/screenshots/mnemo.jpg) **Mnemo**: ask your notes, with every step and source on show |
| ![A schedule](docs/screenshots/schedule.jpg) **Schedules**: a job for Mnemo every day, week or month | ![Search](docs/screenshots/search.jpg) **Search**: typos, accents and other forms of a word are fine |
| ![Reader](docs/screenshots/reader.jpg) **Notes** that read like a page, with covers and highlights | ![Board](docs/screenshots/board.jpg) **Boards** in plain Markdown, the Obsidian Kanban format |
| ![Brain](docs/screenshots/brain.jpg) **Brain**: every folder is a region, every note a point | ![Node card](docs/screenshots/brain-node.jpg) **A note in the brain**: its text, links and backlinks |
| ![Graph](docs/screenshots/graph.jpg) **Graph**: how your notes hang together | ![Canvas](docs/screenshots/canvas.jpg) **Canvas**: one frame per folder |
| ![Activity](docs/screenshots/activity.jpg) **Activity**: when each AI worked and what it changed | ![Agents](docs/screenshots/agents.jpg) **Agents**: one key per app, with its own access |
| ![Webhooks](docs/screenshots/webhooks.jpg) **Webhooks**: your phone or another app hears about it | ![Backups](docs/screenshots/backups.jpg) **Backups** that run, clean up and restore from the browser |

The same app on a phone:

![Memora on a phone](docs/screenshots/phone.jpg)

Screenshots use a demo vault.

## Features

- **You decide what agents change.** Each agent can only read, ask first, or read and change.
  When it asks, the change waits on the Approvals page with every line it would touch, and an
  approval covers exactly what you saw.
- **Search that gets what you mean.** Names, titles, cards, lanes, headings, tags, text and the
  documentation in one box. Slips, missing accents and other forms of a word still find the note,
  and so does a question in plain words. Agents search with the same function. It is plain
  matching on your server: no model, no index to rebuild.
- **Jobs that run by themselves.** Give Mnemo a prompt and a time, and it does it every day, week
  or month. Each schedule has a log of its runs and a token limit.
- **Webhooks.** Tell your phone, a chat or a program of yours about any of 44 events, signed, at
  once or as a summary, with only what you allow a message to say.
- **Backups and restore.** On a schedule or right now, whole or in parts, encrypted with a password
  if you like, and restored from the browser or the console.
- **Markdown you own.** Every note is a `.md` file with optional frontmatter and
  `[[wikilinks]]` (the graph keeps same-named notes in different folders apart).
  Edit it with any tool; nothing is locked in a database.
- **Changes from outside, listed.** Notes and folders added, deleted, moved or
  renamed in the vault folder by hand or by another app (a sync tool, a script,
  git) show under **New changes from outside Memora** until you mark them as
  seen; Mnemo and agents see the same list (`list_outside`, `mark_seen`) and can
  file, tag and link what came in.
- **Git history.** Changes are committed, so any revision can be listed, diffed
  and restored (`get_history`, `diff`, `restore_memory`).
- **MCP for agents.** 89 tools for notes, folders, search, tags, graph traversal,
  history, locks, activity, pins, Kanban boards, changes made outside Memora and
  import/export, plus admin
  tools, over the streamable HTTP transport. With tools on demand (a switch per agent) it sees
  the ones it uses most and opens the rest when a job needs them, which saves thousands of tokens.
- **Kanban boards.** A note in the Obsidian Kanban format opens as a board,
  across the whole page like a kanban app (or compact, per device):
  drag cards and lanes with a mouse or a finger, edit a card in a form (linked
  notes, due date, tags, lane) that writes plain Obsidian Kanban text, while
  agents and Mnemo add and move cards over MCP. The Boards page lists them all, with their progress,
  sorted and filtered as you like; Overview shows what is due across every board, with optional
  due date reminders; a board works from the keyboard too;
  a note embeds as many boards as it likes (`![[Board]]`, live in place), Add
  board in the editor makes one and embeds it. In the Mnemo chat a board it names
  shows as a foldable preview with **Open board**. Changes show live,
  land in the note's history, and touch only the lines they change, so the
  board still opens the same in Obsidian.
- **Mnemo, a built-in notes agent.** Chat with your notes in the browser or the
  console using your own OpenAI, Anthropic or OpenAI-compatible API key. Mnemo
  finds, writes, tags, links, moves and tidies notes with Memora's own tools,
  shows every step, keeps versions when you edit a message or regenerate a
  reply, and has no web, shell or delete-for-good access. It can
  answer with a chart or diagram: a file card that opens a sandboxed preview
  beside the chat. It can hand tasks to sub-agents that work at the same time
  (or in the background) and manage them by id: message, stop, finish or remove
  them; keep its plan for the chat as a live checklist on the message box; use separate models
  to read and make images, read aloud and listen, and keeps short notes on how
  you like answers, which you can see and edit (or let it learn them from your
  notes). Choose which tools Mnemo and its sub-agents may use, and keep any note,
  folder or picture private from it.
- **Your language.** The interface comes in many languages, picked per device
  (Auto follows the browser, and the server can set a default for new devices), and
  Mnemo's suggestions come in that language too.
- **Images beside notes.** Paste or drop PNG, JPEG, WebP or GIF into a note; the
  file lives in the note's folder and moves, goes to the Trash and comes back
  with it. Folder galleries show which note and section uses each image.
- **Covers.** A drawn scene, any colour or your own picture on top of a note,
  kept as one `cover:` line in its frontmatter.
- **API keys or OAuth.** Give each agent its own key, or let MCP clients such as
  Claude or ChatGPT connect with OAuth after you approve them in the browser.
- **Per-agent control.** Scopes (`mcp`, `read`, `write`, `admin`), per-key tool
  lists, server-wide tool switches, and privacy rules that hide notes, folders
  or pictures from chosen agents, Mnemo included.
- **Web UI.** Overview, notes, boards, tags, and brain, graph and canvas views
  (a note or board opens in the brain with **Show in brain**, and a selected note
  stays selected across the three, in the address too);
  the vault editor (the Canvas editor edits a note the way it looks and saves
  plain Markdown, or switch to the Markdown text) with reading settings
  (sixteen page colours, nine fonts,
  size, spacing and width, for every note or one note), live agent activity,
  agents and keys, tools, access rules and settings. The same pages on every
  screen: a sidebar on desktops and tablets, a bottom bar with More on phones.
  Installable as a PWA.
- **Safe first run.** An unclaimed instance cannot be taken over by whoever
  finds the port: the operator console opens a short setup window and you
  finish in the browser.
- **Certificates of your own.** Model servers and webhooks at home may use a certificate you
  made: look at it once, trust it, and find all of them in Settings.
- **A console for everything.** `memora-cli` finds and writes notes, moves cards, approves
  changes, chats with Mnemo and manages agents, schedules, webhooks and backups in a terminal.
- **One port, one process.** HTTP API, MCP, UI and WebSocket share port 8400.
  The database has no network port.

## Quick start

Three steps, about two minutes.

**1. Install** (pick one, in this order of ease)

```bash
# npm (Linux x86_64 / arm64, Windows x64; Node.js 22 or newer): install, then keep it running
npm install -g @codrihub/memora && memora

# Docker (any OS with Docker)
docker run -d --name memora --restart unless-stopped -p 8400:8400 \
  -v memora-data:/data -v memora-state:/state ghcr.io/codrihub/memora:latest

# Native installer (Linux server with systemd, x86_64 or aarch64)
curl -fsSL https://raw.githubusercontent.com/Codrihub/memora/main/scripts/install.sh | sudo sh
```

On Windows, install Node.js 22 or newer and use npm (see [npm](#npm-linux-x86_64--arm64-windows-x64)).

**2. Get a one-time setup code**

```bash
memora-cli setup --minutes 15                         # npm, in a second terminal
docker exec -it memora memora-cli setup --minutes 15  # Docker
sudo memora-cli setup --minutes 15                    # native
```

**3. Open the link it prints** (`http://<your-server>:8400/login`), enter the code
and create your account. Memora then asks which folder to use as the vault and
shows how to connect your first agent.

That is all. The sections below cover every other option.

### npm (Linux x86_64 / arm64, Windows x64)

```bash
npm install -g @codrihub/memora
mkdir -p ~/memora && cd ~/memora
MEMORA_VAULT=./vault MEMORA_STATE=./state memora
# in a second terminal, same folder:
MEMORA_STATE=./state memora-cli setup --minutes 15
```

On Windows (PowerShell):

```powershell
npm install -g @codrihub/memora
mkdir ~\memora; cd ~\memora
$env:MEMORA_VAULT = '.\vault'; $env:MEMORA_STATE = '.\state'; memora
# in a second terminal, same folder:
$env:MEMORA_STATE = '.\state'; memora-cli setup --minutes 15
```

The package carries the prebuilt release binaries and the web UI (no install
script, nothing downloaded at install time) and needs Node.js 22 or newer. It is
handy for trying Memora or running it under your own user; for a server, the
native installer adds the systemd service. On macOS use Docker or build from
source. Update with `npm install -g @codrihub/memora@latest`.

### Docker (any OS)

One container, notes and state in named volumes (no clone, no folder
permissions):

```bash
docker run -d --name memora --restart unless-stopped -p 8400:8400 \
  -v memora-data:/data -v memora-state:/state ghcr.io/codrihub/memora:latest
docker exec -it memora memora-cli setup --minutes 15
```

With Docker Compose from the repository instead:

```bash
git clone https://github.com/Codrihub/memora.git && cd memora
cp .env.example .env                     # optional, every value has a default
mkdir -p data state && sudo chown -R 1000:1000 data state
docker compose up -d
docker compose exec -it gateway memora-cli setup --minutes 15
```

The image is `ghcr.io/codrihub/memora` (linux/amd64 and linux/arm64). See
[docker/README.md](docker/README.md) for volumes, upgrades and local builds.

### Native installer (Linux x86_64 / aarch64 with systemd)

One command:

```bash
curl -fsSL https://raw.githubusercontent.com/Codrihub/memora/main/scripts/install.sh | sudo sh
```

Or download it and read it first:

```bash
curl -fsSL https://raw.githubusercontent.com/Codrihub/memora/main/scripts/install.sh -o install.sh
less install.sh                          # read it first
sudo sh install.sh                       # add --behind-proxy for a local reverse proxy
sudo memora-cli                          # then type /web
```

The installer downloads the release for your CPU, verifies it against the
release `SHA256SUMS`, creates a `memora` system user, and installs a hardened
`memora.service` unit. Data lives in `/var/lib/memora`. Run
`sh install.sh --help` for every option, and see
[docs/INSTALL.md](docs/INSTALL.md) for details.

### From source

```bash
git clone https://github.com/Codrihub/memora.git && cd memora
cargo build --release
MEMORA_VAULT=./data MEMORA_STATE=./state ./target/release/memora
# in a second terminal:
./target/release/memora-cli              # then type /web
```

The server binds to `127.0.0.1:8400` by default. To install your build as a
service: `sudo ./scripts/install.sh --from-source`. The web UI is built from
`web/` (see [CONTRIBUTING.md](CONTRIBUTING.md)).

### First run

1. Run `memora-cli setup` (or type `/web` in the `memora-cli` console). It
   prints a one-time setup code and the link to open.
2. Open `http://<host>:8400/login`, enter the code and create the owner account.
3. Choose the vault folder (`/var/lib/memora/vault` natively, `/data` in Docker).
4. Add an agent: Agents, then New agent. Pick the app and paste the config it
   shows. One agent per app or device.

If a setup code expires unused, nothing breaks: run `memora-cli setup` again
for a new code.

## Configuration

Settings come from the environment (systemd unit, `.env` for Docker) and can be
overridden in the state database with `memora-cli` -> `/config`; a stored value
wins until you clear it. The most common ones:

| Name | Default | Meaning |
|---|---|---|
| `MEMORA_PORT` | `8400` | HTTP port for API, MCP, UI and WebSocket |
| `MEMORA_BIND` | `127.0.0.1` | Bind address (`0.0.0.0` in the container) |
| `MEMORA_STATE` | `state` | Directory holding `memora.db` |
| `MEMORA_VAULT` | empty | Suggested vault folder; the vault is confirmed in the browser |
| `MEMORA_BASE_URL` | empty | Public URL behind a reverse proxy |
| `MEMORA_DOMAIN` | empty (any) | Allowed hostnames; other hosts get 404 |
| `MEMORA_TRUSTED_PROXIES` | empty | Remote proxies whose forwarding headers are trusted |
| `MEMORA_ADMIN_PASSWORD[_FILE]`, `MEMORA_API_KEY[_FILE]` | unset | Provision an owner or an agent key at startup; only hashes are stored |
| `RUST_LOG` | `info` | Log filter |

The full list, precedence rules and the Docker Compose variables are in
[docs/CONFIGURATION.md](docs/CONFIGURATION.md). For TLS, reverse proxies and
hardening, see [docs/DEPLOYMENT.md](docs/DEPLOYMENT.md).

## Connecting agents over MCP

The MCP endpoint is `/mcp` on the same port. Authenticate with an API key in
`Authorization: Bearer <key>` (or `X-API-Key`), or let the client use OAuth.

Claude Code:

```bash
claude mcp add --transport http memora https://memora.example.com/mcp \
  --header "Authorization: Bearer memora_live_REPLACE_WITH_YOUR_KEY"
```

Clients with an `mcpServers` JSON config:

```json
{
  "mcpServers": {
    "memora": {
      "type": "http",
      "url": "http://localhost:8400/mcp",
      "headers": {
        "Authorization": "Bearer memora_live_REPLACE_WITH_YOUR_KEY"
      }
    }
  }
}
```

Clients that support MCP authorization can connect with only the URL; you
approve them in the browser and they appear as keys you can restrict or revoke.
The discovery card is at `/.well-known/mcp.json` and a readable tool catalog at
`/tools`. [docs/MCP.md](docs/MCP.md) covers OAuth, other clients, every tool and
the error codes; [docs/API.md](docs/API.md) lists the HTTP API.

## Operating

```bash
sudo systemctl status memora             # native service
sudo journalctl -u memora -f             # logs
sudo memora-cli                          # console: /status, /keys, /tools, /config, /backup ...
sudo memora-cli db backup                # consistent copy of memora.db, safe while running
sudo /usr/local/share/memora/install.sh --upgrade
docker compose pull && docker compose up -d   # Docker upgrade
```

Back up the vault folder and `memora.db` (with `memora-cli db backup`, never a
plain `cp` of the live file). See [docs/INSTALL.md](docs/INSTALL.md#backups).

### Start, stop and restart

```bash
memora-cli start          # or /start in the console
memora-cli stop           # or /shutdown
memora-cli restart        # or /restart
memora-cli uninstall      # or /uninstall
```

They work out how this install runs: a systemd service is driven with
`systemctl`, an npm or source install runs in the background (pid and
log in the state folder), and inside Docker the console prints the host
commands (`docker start / stop / restart memora`). Uninstall asks, with a
checklist, whether to also delete your settings and your vault; both are kept
unless you tick them. Details: [docs/INSTALL.md](docs/INSTALL.md#uninstall-with-memora-cli).

### Update, uninstall, troubleshooting

`memora-cli update` prints the right steps for your install (npm:
`npm install -g @codrihub/memora@latest`, then `memora-cli restart`). Check
your version with `memora --version`. Per install method, and for older
versions without `memora-cli uninstall` (before 1.3.2), see
[Update](docs/INSTALL.md#update),
[Uninstall by hand](docs/INSTALL.md#uninstall-by-hand-versions-before-132) and
[Troubleshooting](docs/INSTALL.md#troubleshooting).

The owner can also **shut the server down from the browser**: Settings, Shut
down. Every browser and agent is disconnected until it is started again on
the server. When a supervisor restarts it on its own (systemd `Restart=always`,
Docker `--restart unless-stopped`), the confirmation says so and shows the stop
command to use instead.

## Security notes

- The owner password is hashed with argon2id. API keys (`memora_live_...`) and
  session ids are stored only as SHA-256 hashes; a key is shown once.
- Session cookies are `HttpOnly` and `SameSite=Lax`, cookie writes are checked
  against the request origin, and pages use a nonce-based Content-Security-Policy.
- Login and setup are rate limited with per-IP cooldowns; many failures from
  many IPs only slow sign-ins down and never lock the owner out.
- Forwarding headers are trusted only from loopback and `MEMORA_TRUSTED_PROXIES`.
- Access rules can allow or block by IP, range, CIDR and domain; loopback always
  stays allowed so you cannot lock yourself out.
- Terminate TLS at a reverse proxy before exposing Memora to the internet.

Report vulnerabilities privately as described in [SECURITY.md](SECURITY.md).

## Documentation

| Document | Contents |
|---|---|
| [docs/INSTALL.md](docs/INSTALL.md) | Native installer, Docker, npm, updates, uninstall, troubleshooting, reverse proxy, backups |
| [docs/CONFIGURATION.md](docs/CONFIGURATION.md) | Every setting and where it lives |
| [docs/DEPLOYMENT.md](docs/DEPLOYMENT.md) | Production deployment and hardening |
| [docs/MCP.md](docs/MCP.md) | Connecting agents, OAuth, tool reference |
| [docs/KANBAN.md](docs/KANBAN.md) | Kanban boards: format, board view, MCP tools |
| [docs/API.md](docs/API.md) | HTTP API |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Crates, request flow, vault files |
| [docs/DATABASE.md](docs/DATABASE.md) | State database schema |

## Project layout

```
crates/core      vault: markdown, wikilinks, search, graph, git history
crates/state     SQLite state database (memora.db)
crates/gateway   password and key hashing, access checks, environment provisioning
crates/mcp       MCP server: tool catalog, permissions, privacy
crates/http      axum server: middleware, API, OAuth, UI assets (binary: memora)
crates/cli       operator console (binary: memora-cli)
web/             web UI (TypeScript), built into crates/http/assets
docker/          container entrypoint and release Dockerfile
docs/            user and operator documentation
scripts/         installer and maintenance scripts
```

## Versioning

Memora follows [Semantic Versioning](https://semver.org/). Each release is a
`vX.Y.Z` tag with a [GitHub Release](https://github.com/Codrihub/memora/releases)
(static Linux binaries for x86_64 and aarch64 plus `SHA256SUMS`), npm
packages for Linux and Windows, and a
multi-arch image `ghcr.io/codrihub/memora:X.Y.Z`. Changes are listed in
[CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) and the
[Code of Conduct](CODE_OF_CONDUCT.md) before opening a pull request.

Ideas and well-described bugs count as much as code. Memora is better thanks to:

- [@ast0ne1](https://github.com/ast0ne1): boards, the link graph for notes of the same
  name, changes from outside Memora, and OpenAI's newer models in Mnemo
- [@yowanda](https://github.com/yowanda): card dates, frontmatter and safer private files
- [@betmenxsec](https://github.com/betmenxsec): atomic saves, key presets and fuller backups
- [@gmisner](https://github.com/gmisner) and [@lamemustafa](https://github.com/lamemustafa):
  signing in from Codex

## License

Memora is free software under the [GNU Affero General Public License v3.0 or
later](LICENSE). You may use, modify and share it, including commercially. If
you distribute a modified version, or run one as a service for others, you must
publish its source under the same license and keep the attribution in
[NOTICE](NOTICE): "Based on Memora by Codrihub Tech". The name and logo are
covered by [TRADEMARK.md](TRADEMARK.md).

Versions 1.3.8 and earlier were released under the MIT License.
