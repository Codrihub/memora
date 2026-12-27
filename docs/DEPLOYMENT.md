# Deployment

This guide covers health checks, running Memora behind a reverse proxy, in a
container, and under systemd, first-run and recovery, backups, and upgrades.
For the installer and the Compose quick start, see [INSTALL.md](INSTALL.md);
for every setting, see [CONFIGURATION.md](CONFIGURATION.md).

## Health check

`GET /healthz` is public, never rate limited, and reachable even while the
instance is LOCKED. An outside caller gets only:

```json
{ "ok": true, "server": "memora" }
```

A caller on the same machine (loopback) or a signed-in browser gets more
detail:

```json
{
  "ok": true,
  "server": "memora",
  "version": "1.0.0",
  "vault_configured": true,
  "vault": "/var/lib/memora/vault",
  "armed": false,
  "locked": false,
  "base_url": "https://memora.example.com",
  "base_url_configured": true
}
```

Use it for container health checks and load balancer probes. Run locally, it
also tells you whether a setup window is open or the instance is locked.

## Reverse proxy

The `memora` binary binds `127.0.0.1` by default, which is the intended setup
behind a proxy on the same host (`install.sh --behind-proxy` does the same).
Bind `0.0.0.0` only when clients connect directly.

On the proxy:

- Forward `Host`, and append the client IP to `X-Forwarded-For`.
  Memora reads the right-most `X-Forwarded-For` entry that is not itself a
  trusted proxy; only when there is none does it fall back to
  `CF-Connecting-IP`, then `X-Real-IP`. Forwarding headers count only when the
  connection comes from a trusted proxy. Loopback is always trusted; list any
  other proxy address in `MEMORA_TRUSTED_PROXIES`. A loopback address in a
  header is ignored, so no outside caller can pass as local.
- Forward `X-Forwarded-Proto: https`. From a trusted proxy, it makes Memora mark
  the session cookie `Secure` and send HSTS.
- Upgrade WebSockets on `/ws` and allow long-lived connections there.

Set `MEMORA_BASE_URL` to the public URL (OAuth clients and connection snippets
use it) and, optionally, `MEMORA_DOMAIN` to refuse requests for other
hostnames.

### nginx

```nginx
server {
    listen 443 ssl;
    server_name memora.example.com;

    location / {
        proxy_pass http://127.0.0.1:8400;
        proxy_set_header Host $host;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
    }

    location /ws {
        proxy_pass http://127.0.0.1:8400;
        proxy_http_version 1.1;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection "upgrade";
        proxy_set_header Host $host;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_read_timeout 3600s;
    }
}
```

### Caddy

```
memora.example.com {
    reverse_proxy 127.0.0.1:8400
}
```

Caddy handles WebSocket upgrades and the `X-Forwarded-*` headers itself.

## Certificates of your own

A certificate that you made yourself, or that a private authority signed, is unknown to everybody at first. There are two
directions, and **Settings → Certificates** has both.

**Memora connects to your server**: a model server, or the place a webhook goes to. Memora refuses it until you trust its
certificate. Enter the address and Memora gets the certificate from the server, or choose a file. Compare the fingerprint
with the one on your server, say for which servers it counts, and type that you trust it.

- When the server shows its authority along, that is what you trust, and it stays when the server gets a new certificate.
  Else it is the server's own certificate, trusted exactly as it is, as with a self-signed one; trust the next one again.
- To keep it when the server renews, choose the file of your authority (`ca.crt`) instead.
- Without a browser: `MEMORA_CA_FILE=/path/to/ca.crt` in the environment is trusted for everything Memora connects to, and
  is read again whenever it changes. The console has `/certificates`.
- Certificates are always checked. None of this switches that off, and nothing else is trusted for it.

**Agents connect to Memora**, at a proxy with a certificate of your own. Then the computer of each agent has to trust it,
or the agent cannot connect. The page looks at `MEMORA_BASE_URL` the way an agent does, offers the certificate as a file and
says how to install it:

| System | Command |
|---|---|
| Debian, Ubuntu | `sudo cp memora.crt /usr/local/share/ca-certificates/ && sudo update-ca-certificates` |
| macOS | `sudo security add-trusted-cert -d -r trustRoot -k /Library/Keychains/System.keychain memora.crt` |
| Windows, as administrator | `certutil -addstore -f Root memora.crt` |
| Agents built on Node.js that still refuse | `NODE_EXTRA_CA_CERTS=/path/to/memora.crt` in their environment |

Apps that connect from the internet, such as chat apps in the cloud, accept public certificates only.

## Running in a container

The repository ships a `Dockerfile` and a `docker-compose.yml`;
[docker/README.md](../docker/README.md) is the short practical guide. The
essentials:

```sh
mkdir -p data state && sudo chown -R 1000:1000 data state
docker compose up -d
curl -s http://127.0.0.1:8400/healthz
docker compose exec -it gateway memora-cli      # then /guide, or /web
```

The container runs as uid:gid 1000:1000 by default. Set `MEMORA_UID` and
`MEMORA_GID` in `.env` to match the owner of the host vault and state
directories. If the container cannot write to them, the entrypoint stops and
prints the container uid and the directory owner. A root-owned bind mount is
the most common startup failure.

Inside the container, the vault is `/data` and the state directory is
`/state`, bind-mounted from `MEMORA_DATA_DIR` and `MEMORA_STATE_DIR` (default
`./data` and `./state`). Port `8400` is the only port: the HTTP API, MCP, the
UI, and the WebSocket share it. `MEMORA_HTTP_PORT` sets the host side of the
mapping.

Behind a proxy on the host, publish on loopback only
(`MEMORA_HTTP_PORT=127.0.0.1:8400`). The container then sees the proxy as the
Docker network's gateway address, so add that address to
`MEMORA_TRUSTED_PROXIES`.

The entrypoint also accepts `setup`, `reset-password`, `status`, `unlock`,
`list`, and `cli <args>` as the container command, for one-off runs such as
`docker compose run --rm gateway cli db check`.

### Restricted container runtimes

Some hosts run containers inside another sandbox that does not grant full
kernel privileges. The container runtime can then fail before Memora starts,
with errors such as:

```
apparmor_parser: Access denied. You need policy admin privileges.
```

or:

```
runc create failed: unable to start container process: error during container init:
open sysctl net.ipv4.ip_unprivileged_port_start file: reopen fd 8: permission denied
```

These come from the runtime loading an AppArmor profile and writing network
sysctls, not from anything Memora needs. If you control the runtime, run the
container with AppArmor unconfined (when the outer sandbox already confines
it) and without the optional network sysctls, or use a wrapper runtime that
removes those fields from the OCI spec. Do not use `--privileged`: it is not
required and does not fix either cause.

## systemd

`install.sh` writes a hardened unit to `/etc/systemd/system/memora.service`;
its full contents are in [INSTALL.md](INSTALL.md#the-systemd-unit). Put local
changes in a drop-in (`sudo systemctl edit memora`), because the installer
rewrites the unit on every run.

For a manual install, a minimal unit looks like this:

```ini
[Unit]
Description=Memora memory vault
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=memora
Group=memora
WorkingDirectory=/var/lib/memora
Environment=HOME=/var/lib/memora
Environment=MEMORA_STATE=/var/lib/memora/state
Environment=MEMORA_VAULT=/var/lib/memora/vault
Environment=MEMORA_ASSETS=/usr/local/share/memora/assets
Environment=MEMORA_BIND=127.0.0.1
Environment=MEMORA_PORT=8400
Environment=RUST_LOG=info
ExecStart=/usr/local/bin/memora
Restart=on-failure
RestartSec=3
TimeoutStopSec=15
NoNewPrivileges=yes
PrivateTmp=yes
ProtectSystem=strict
ProtectHome=yes
ReadWritePaths=/var/lib/memora

[Install]
WantedBy=multi-user.target
```

Memora needs write access to the vault and the state directory, and `git` on
the `PATH` for vault history. Then:

```sh
sudo systemctl daemon-reload
sudo systemctl enable --now memora
sudo memora-cli setup
```

Run as root, `memora-cli` finds the running server's state directory and does
its database work as the owner of that directory.

## First-run and recovery

The CLI opens a short window and the browser completes it:

```sh
memora-cli setup                 # first-run window, prints a one-time code
memora-cli reset-password        # password reset window, prints a one-time code
memora-cli setup --minutes 10    # longer window (1-60 minutes, default 5)
memora-cli status                # state dir, vault, owner, window, and lock
memora-cli disarm                # close an open window without locking
memora-cli unlock                # lift the lock; the owner account stays as it is
memora-cli list                  # the owner and the API keys
memora-cli clear-cooldowns       # clear login cooldowns in the running server
```

In the console (`memora-cli` with no arguments), `/web` does the same as
`setup` or `reset-password`, and `/guide` walks through the first run.

Then open `/login`, enter the code, and fill in the form before the window
closes. A wrong code counts against that IP's budget of 3 (then it waits 5
minutes); the code stays valid and single-use until the window ends. Only 50
wrong codes in one window, from any IPs, close it early; open a new one then. If a window expires
unfinished, the instance locks: API and MCP return `423` and pages go to the lock screen until
`setup`, `reset-password`, or `unlock` runs. This keeps an unclaimed instance
from being taken over by whoever reaches the port first.

### Failed sign-ins

Memora limits guessing without letting anyone lock you out:

- Per IP: 5 failed sign-ins (or 3 wrong setup codes) within 15 minutes put
  that IP on a cooldown of 5, then 10, then 15 minutes (`429`). A successful
  sign-in from the IP clears it.
- Across all IPs: 20 failures within 15 minutes switch on slow mode for 15
  minutes after the latest failure. Every sign-in then waits about a second,
  and one failure is enough to put an IP on its cooldown. There is no
  account-wide lockout: a correct password from an IP without recent failures
  still signs in, and that ends slow mode.
- `memora-cli clear-cooldowns` clears every cooldown in the running server.

Behind a proxy, these limits only work per client when Memora sees the real
client IP (see [Reverse proxy](#reverse-proxy)).

## Backups

Back up both the state directory and the vault.

State: one SQLite database, `memora.db`, holding the owner, API keys,
sessions, settings, access and privacy rules, OAuth grants, and the activity
log, plus `key-seal.bin`. It is small but critical: losing it means losing the
account and every API key. Back it up online with the CLI; never `cp` a live
database, because recent commits sit in `memora.db-wal`:

```sh
sudo memora-cli db backup --to /var/backups/memora-state-$(date +%F).db
sudo memora-cli db check            # exit status 1 on any problem
```

Without `--to`, backups go to `state/backups/` and the newest 10 are kept
(`--keep N`). Mnemo's database is saved beside each backup as
`<backup>.mnemo.sqlite3`. `key-seal.bin` is left out unless you add
`--with-key-seal`: it never changes, so keep one copy of it somewhere apart
from the backups (a password manager, say), and a copied backup folder alone
cannot unseal stored API keys. A daily systemd timer or cron job running
`memora-cli db backup` is enough; encrypt copies that leave the host. See
[DATABASE.md](DATABASE.md#operations) for details.

Or let Memora do all of it: **Settings → Backups → Automatic backups** writes one zip with what you
pick (settings and agents, Mnemo, the vault's files, its git history as a bundle) to a folder you
choose, on a schedule, keeps them by number, by days or for good, and reads each one back before it
counts. `RESTORE.txt` inside says how to bring it back. The folder must exist and be writable for Memora's user: in Docker
mount it, under systemd [open it for the service](#a-backup-folder-under-systemd). Memora marks the folder with a small `.memora-backups` file and
writes nothing when that is missing, so an unplugged drive does not fill the disk below its mount
point. With a password the zip is encrypted (AES-256, note names included) and holds `key-seal.bin`
too, so a restore needs nothing else. Without one it is open to whoever reads the folder, and the key
seal is left out.

Vault: the markdown notes and their git history. Copy the directory, or use
git:

```sh
git -C /var/lib/memora/vault bundle create /var/backups/memora-vault-$(date +%F).bundle --all
```

`.events.jsonl` is the event log. (`.fts.db`, the search index of older
versions, is no longer used and is removed automatically.)

With Docker Compose, both live in the host directories, so an archive taken
with the container stopped covers everything:

```sh
docker compose stop gateway
tar -czf memora-$(date +%F).tar.gz data state
docker compose start gateway
```

### A backup folder under systemd

The service may only write inside its data folder (`ProtectSystem=strict`), whatever the rights of
other folders say. Give it the backup folder in a drop-in, which stays when Memora is updated:

```sh
sudo mkdir -p /mnt/backup/memora
sudo chown memora: /mnt/backup/memora     # the user the service runs as
sudo systemctl edit memora
#   [Service]
#   ReadWritePaths=/mnt/backup/memora
sudo systemctl restart memora
```

If the drive is not always connected, write `ReadWritePaths=-/mnt/backup/memora`: with the `-` the
service also starts without the folder. A folder below `/home` needs `ProtectHome=read-only` (or `no`) in the drop-in too.

### Restore

**Settings → Backups → Restore a backup** puts a zip back while the server runs: pick the backup (from
the list, a file on your device or a path on the server), the parts, what happens to the notes that are
there, and whether to keep the account you sign in with. The server prepares everything first, then
restarts in place. On a new server, create an account and choose the notes folder first. `/restore` in
the console does the same, and `memora-cli db restore FILE.zip` does it with the server stopped. An
upload goes in small pieces, so the size limit of a reverse proxy only has to allow 9 MB.

For a copy of the database alone, stop the service, restore the database with `memora-cli db restore FILE` (it
verifies the file, keeps the files it replaces in `state/backups/`, and also
puts back Mnemo's database and the key seal when their files sit beside the
backup), put back `key-seal.bin` if it was not beside it, and the vault, then
start the service again.

If you restore only the vault and start with an empty state directory, Memora
has no account and expects a new first-run setup; the notes are intact.

## Upgrades

Native: `sudo /usr/local/share/memora/install.sh --upgrade` or
`sudo memora-cli update` (see [INSTALL.md](INSTALL.md#upgrading)).

Docker: pull the new image and recreate the container:

```sh
docker compose pull && docker compose up -d
```

The server migrates `memora.db` on start. Take a `memora-cli db backup` first:
a database migrated by a newer release cannot be opened by an older one.
