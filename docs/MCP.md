# MCP

Memora exposes the vault to agents through the Model Context Protocol. The
server speaks JSON-RPC 2.0 over the Streamable HTTP transport at `/mcp`, on the
same port as the HTTP API and the web UI. There is one MCP endpoint and one tool
catalog.

| | |
|---|---|
| Endpoint | `POST /mcp` |
| Protocol versions | `2025-06-18` (preferred), `2025-03-26`, `2024-11-05` |
| Auth | API key in `Authorization: Bearer <key>` or `X-API-Key: <key>`, or an OAuth 2.1 access token |
| Discovery card | `GET /.well-known/mcp.json` (public) |
| Readable catalog | `GET /tools` (HTML page, public) |
| Catalog size | 95 tools, plus 5 admin tools for keys with the `admin` scope |

`initialize` answers with the protocol version the client asks for when it is
one of the three above, and with `2025-06-18` otherwise.

## Transport

- Requests are JSON-RPC 2.0 objects sent with `POST /mcp`. Batches (JSON
  arrays) are not supported.
- Responses are plain JSON (`application/json`), with one exception below.
- `initialize` returns an `Mcp-Session-Id` header (`<catalog epoch>.<random>`).
  The epoch is a hash of the server version and the tools the caller may use, so
  it changes when the server is upgraded, a tool is switched on or off, or the
  key's scopes or tool grant change. No session id is ever refused: unknown or
  old ids work, and malformed ones count as no session.
- When a request carries a session id whose catalog has changed since that
  session last heard, and its `Accept` header allows `text/event-stream`, the
  answer is an SSE stream with two events: the notification
  `notifications/tools/list_changed`, then the normal response. Each change is
  sent once per session (remembered in memory; a restart forgets, and the
  epoch in the id takes over). JSON-only clients always get plain JSON.
- `GET /mcp` returns `405 Method Not Allowed` (there is no standalone server
  stream). `DELETE /mcp` with a session id returns `204 No Content`; without
  one it returns `405`.
- A notification (a `notifications/*` method without an `id`) gets
  `202 Accepted` and no body.
- `/mcp` needs a configured vault. Until one is chosen it returns
  `409 {"error":"vault not configured","needs_vault":true}`.
- A browser session (cookie) may also call `/mcp`. It then needs a same-origin
  request, like the rest of the JSON API.

The server speaks Streamable HTTP only. A client that can only launch local stdio
servers can use a bridge such as `mcp-remote` (see below).

## Connecting an agent

### With an API key

Create a key in the web UI (**Agents**, then **New agent**), with `memora-cli` (`/keys`), or with
`POST /api/keys`. The raw key (`memora_live_...`) is shown once. By default a key gets
the scopes `mcp`, `read` and `write` and may call every tool. See
[Tool switches and per-key permissions](contracts/tools-permissions.md) to
narrow it.

A key created with a preset starts with a smaller tool list, so the agent does not carry
the whole tool catalog in its context: `reader` (read-only tools), `notes` (editing
notes and boards), `kanban` (the cards and lanes of existing boards) or `full`
(everything, the default). Send
`{"name": "My agent", "preset": "notes"}` to `POST /api/keys`, or pick the same tool
list by hand in the UI; `GET /api/keys/presets` lists them. In the UI they sit
under the levels, both for a new agent and on its Access tab, and they combine: picking Reader and Boards gives the union of their tools and scopes, and
all three together is every tool.

Use `http://localhost:8400/mcp` for a local install, or your public URL such as
`https://memora.example.com/mcp` behind a reverse proxy. When the server sets
`MEMORA_DOMAIN` or `MEMORA_BASE_URL`, requests for any other host get `404`, so
use that domain.

Claude Code:

```bash
claude mcp add --transport http memora https://memora.example.com/mcp \
  --header "Authorization: Bearer memora_live_REPLACE_WITH_YOUR_KEY"
```

Cursor, Windsurf and other clients with an `mcpServers` JSON config (VS Code
uses the key `servers` in `.vscode/mcp.json`):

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

Codex (`~/.codex/config.toml`), with the key in the `MEMORA_API_KEY`
environment variable:

```toml
[mcp_servers.memora]
url = "https://memora.example.com/mcp"
bearer_token_env_var = "MEMORA_API_KEY"
```

Clients that only run local stdio servers, such as the Claude Desktop config
file, can bridge with `mcp-remote` (needs Node.js):

```json
{
  "mcpServers": {
    "memora": {
      "command": "npx",
      "args": [
        "-y", "mcp-remote", "https://memora.example.com/mcp",
        "--header", "Authorization: Bearer memora_live_REPLACE_WITH_YOUR_KEY"
      ]
    }
  }
}
```

Some clients send the key as `X-API-Key: <key>` instead. Both headers are
accepted.

More apps have ready-made steps in **New agent**. Where their config differs
from the `mcpServers` JSON above:

| App | Where | Mind |
|---|---|---|
| Cline | `cline_mcp_settings.json` | `"type": "streamableHttp"`; without it Cline uses the older SSE transport |
| Kilo Code | `~/.config/kilo/kilo.jsonc` | under `mcp`, with `"type": "remote"` and `"oauth": false` |
| opencode | `~/.config/opencode/opencode.json` | under `mcp.servers`, with `"type": "remote"` and `"oauth": false` |
| Amp | `~/.config/amp/settings.json` | under `amp.mcpServers` |
| Goose | `~/.config/goose/config.yaml` | YAML under `extensions`: `type: streamable_http`, the address as `uri` |
| Kiro | `~/.kiro/settings/mcp.json` | plain `url` and `headers` |
| Antigravity | `~/.gemini/config/mcp_config.json` | the address as `serverUrl` |
| Junie | `~/.junie/mcp/mcp.json` | plain `url` and `headers` |
| Qwen Code | `qwen mcp add --scope user --transport http memora URL --header "Authorization: Bearer KEY"` | `httpUrl` in `~/.qwen/settings.json` |
| Kimi Code CLI | `kimi mcp add --transport http memora URL --header "Authorization: Bearer KEY"` | |
| Trae, LM Studio | one-click link, or their `mcp.json` in the app | plain `url` and `headers` |
| Cherry Studio | one-click link, or Settings → MCP | `"type": "streamableHttp"`, the address as `baseUrl` |
| Hermes Agent | `~/.hermes/config.yaml` | YAML under `mcp_servers`, with `url` and `headers` |
| OpenClaw | `openclaw mcp set memora '<json>'` | `"transport": "streamable-http"`; without it OpenClaw uses SSE |
| OpenHands | Customize → MCP Servers | type SHTTP, authentication Bearer token |
| n8n | MCP Client Tool node | server transport HTTP Streamable, authentication Bearer Auth |
| Le Chat | Connectors → Custom MCP Connector | signs in with OAuth; needs a public https address |

### With OAuth

Clients that support MCP authorization (for example Claude, ChatGPT and Le Chat custom
connectors, or Claude Code without a `--header`) can connect with only the URL:

```bash
claude mcp add --transport http memora https://memora.example.com/mcp
```

The flow:

1. The client calls `/mcp` without credentials and gets `401` with
   `WWW-Authenticate: Bearer resource_metadata="https://memora.example.com/.well-known/oauth-protected-resource"`.
2. It reads the protected resource metadata (RFC 9728) and the authorization
   server metadata at `/.well-known/oauth-authorization-server` (RFC 8414; also
   served at `/.well-known/openid-configuration` and under a `/mcp` suffix).
3. It registers itself with dynamic client registration at
   `POST /oauth/register` (RFC 7591), or uses an HTTPS client metadata document
   URL as its `client_id`. The owner can also register clients in the web UI.
   Redirect URIs must be HTTPS, or plain HTTP on `localhost`, `127.0.0.1` or
   `[::1]`.
4. It opens `/oauth/authorize` (authorization code with PKCE `S256` only). The
   browser lands on the Memora sign-in page, and the signed-in owner approves or
   denies the connection on a consent card. Codes are valid for 10 minutes.
5. It exchanges the code at `POST /oauth/token` and receives an access token and
   a refresh token. The only OAuth scope is `mcp`.

The access token is a regular Memora API key named after the client. It starts
with the default scopes (`mcp`, `read`, `write`) and every tool, and it shows up
on the Agents page like any other agent, so you can restrict, disable or delete it
there. The access token has no expiry. A `refresh_token` grant replaces it with
a fresh one (the old token stops working at once) and rotates the refresh token.
Disabling or deleting the key ends the connection.

Set `MEMORA_BASE_URL` (for example `https://memora.example.com`) when the server
runs behind a proxy, so the issuer and endpoint URLs in the metadata are the
public ones. Without it the server derives them from the request headers.

### Test from a shell

```bash
curl -s -X POST http://localhost:8400/mcp \
  -H "Authorization: Bearer memora_live_REPLACE_WITH_YOUR_KEY" \
  -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/list"}'
```

## Discovery card

`GET /.well-known/mcp.json` needs no auth and returns:

| Field | Value |
|---|---|
| `name` | `memora` |
| `version` | The server version |
| `description` | One-line description of the server |
| `mcp` | `{endpoint: "/mcp", transports: ["streamable-http"], protocolVersion: "2025-06-18"}` |
| `auth` | `{type: "api-key", headers: ["Authorization: Bearer <key>", "X-API-Key: <key>"], oauth: "/.well-known/oauth-authorization-server"}` |
| `capabilities` | `{tools: true, resources: true, prompts: false}` |
| `tools` | Every catalog tool as `{name, category, description, enabled}`. `enabled` is `false` for tools switched off on this server. Admin tools are not listed. |
| `resources` | `[{uri, name}]` for the three resources below |

The card is the same for every caller. To see what a given key may call, use
`tools/list` with that key.

## Methods

| Method | Purpose |
|---|---|
| `initialize` | Handshake. Returns `protocolVersion`, `serverInfo` (`{name, version}`), `capabilities` (`tools` with `listChanged: true`, `resources` with `listChanged: false`) and `instructions`, a short orientation for the agent (search before writing; `sources` on every note it writes, and whether the owner requires them; highlights; `list_outside` and `mark_seen` for changes made outside Memora). |
| `notifications/initialized` | Client notification. Without an `id` it gets `202 Accepted`. |
| `tools/list` | The tools the caller may use, each with `name`, `description` (what it does and when to use it), `inputSchema`, and `_meta.category`. |
| `tools/call` | Runs one tool. Params are `{name, arguments}`. |
| `resources/list` | Lists the three resources below. |
| `resources/read` | Reads one resource. Params are `{uri}`. |

There are no prompts and no pagination cursors. The only notification the server
sends is `notifications/tools/list_changed` (see Transport).

### Resources

| URI | Content |
|---|---|
| `memory://catalog` | Every catalog tool with `name`, `category`, `description`, `when`, and `inputSchema` (JSON) |
| `memory://schema` | Data shapes for a note, a folder, the graph, and activity (JSON) |
| `memory://guide` | A short guide for agents using the vault (Markdown) |

`resources/read` returns `{contents: [{uri, mimeType, text}]}`.

## Results and errors

A successful tool call returns the tool's JSON result as text:

```json
{
  "jsonrpc": "2.0",
  "id": 2,
  "result": {
    "content": [{ "type": "text", "text": "{...}" }],
    "isError": false
  }
}
```

A tool that fails (bad arguments, note not found, unknown tool name) returns the
same envelope with `isError: true` and the error message as the text. The HTTP
status stays `200`.

JSON-RPC errors:

| Code | When |
|---|---|
| `-32700` | The body is not valid JSON (HTTP `400`). |
| `-32600` | The body is not a JSON-RPC request object (HTTP `400`). |
| `-32601` | Unknown method: `unsupported method: <method>`. |
| `-32602` | `resources/read` with an unknown URI: `unknown resource: <uri>`. |
| `-32003` | The tool exists but the caller may not use it. Messages: `tool not allowed for this API key: <name>`, `API key lacks the 'write' scope for tool: <name>`. A tool switched off for the whole server does not exist for callers: the call answers `unknown tool: <name>`. |

HTTP errors before JSON-RPC runs:

| Status | When |
|---|---|
| `401` | No key, or a key that is unknown, disabled, deleted or replaced by a roll (`invalid API key`). Carries a `WWW-Authenticate` header that points OAuth clients at the protected resource metadata. |
| `403` | The key lacks the `mcp` scope (`{"error":"API key lacks the 'mcp' scope","required_scope":"mcp"}`), or a browser request failed the same-origin check. |
| `405` | Any method other than `POST`. |
| `409` | No vault is configured yet. |
| `429` | Rate limit or cooldown after failed attempts. |

## What each key sees

`tools/list` is filtered per caller:

- A tool switched off on the server is hidden for everyone.
- A key whose tool list is not `"*"` only sees the tools in its list.
- A key without the `write` scope only sees read-only tools, unless it
  [asks first](#agents-that-ask-first).
- Admin tools are added for keys with the `admin` scope (and for browser
  sessions).

`tools/call` on a tool that `tools/list` would hide returns `-32003`. Details
are in [Tool switches and per-key permissions](contracts/tools-permissions.md).

### Tools on demand

The descriptions of every tool take about 15,000 tokens of each request in an app that loads
them all. Switch on **Open tools when needed** on an agent's page (Settings tab), or send
`{agents: {"<key id>": true}}` to `POST /api/keys/tool-list`, and `tools/list` gives that agent
eight core tools and two more:

| Tool | Arguments | What it does |
|---|---|---|
| `find_tools` | `what` (string, required) | The full definition of tools by name (separated by commas), of a whole group, or the best matches for a few words. Its description lists every group with its tools and the arguments each takes. |
| `use_tool` | `name` (string, required), `arguments` (object, or the same as JSON text) | Runs a tool. |

The core tools are `search_memory`, `read_memory`, `list_memory`, `list_folders`,
`create_memory`, `save_memory`, `patch_memory` and `move_memory`. A key with sixteen tools or
fewer always sees them all.

A tool run through `use_tool` is that tool: the same scopes, tool list, switches, privacy rules
and argument checks apply, a refusal names it, and Activity shows it under its own name. An app
that asks you before each tool sees only `use_tool`, though, so it cannot tell a tool that reads
from one that writes; limit the key with scopes or a tool list if that matters. Leave it off for
apps that load tool definitions on demand by themselves.

### Agents that ask first

An agent can ask before it changes anything. Pick **Asks first** in the Access tab
of its page, or send `{id, ask_first: true}` to `POST /api/keys/update`. The key then holds `mcp` and
`read` only, so every other way to write stays closed to it, and its writing tools answer with a
request that waits:

```json
{"waiting": true, "id": 12, "paths": ["Work/Plan.md"], "note": "Nothing has changed yet: ..."}
```

- **What it can ask for:** `create_memory`, `save_memory`, `patch_memory`, `move_memory`,
  `rename_memory`, `soft_delete`, `delete_memory` (to the Trash only), `add_tags`, `remove_tags`,
  `set_tags`, `create_folder`, `batch_create`, and the board tools for cards and lanes. Other tools
  that write are neither listed nor run. These tools also take `why`, a few words for the owner.
- **Checked at once.** The call is tried on a copy of the notes it touches, so one that cannot work
  (the note is missing, the text to replace is not there) is refused right away.
- **`list_approvals`** shows the agent its own approvals: waiting, approved, or rejected with the
  owner's reason. **`withdraw_approval`** (`id`) takes one back. Only these agents have the two tools.
- **The owner decides** under **Needs you** on the Overview or on the Agents page, and sees every
  line that would change. An approval covers the text that was on screen: when a note changed since,
  nothing is written and the new difference is shown first.
- **Notes that change while an approval waits.** A small edit (`patch_memory`, tags, cards) runs on the
  text the note has when it is approved. A whole new text (`save_memory`) or list (`set_tags`) is merged
  line by line with what changed since. When both changed the same place, or a changed note would go to the Trash, the owner is
  asked whether the newer version may go. An approval follows its note when that is moved or renamed.
- **History** keeps the last 300 decisions: who asked for what, when it was approved or rejected, the reason,
  and whether it replaced a newer version.
- An approved change is made in the agent's name and within what it may see: a note hidden from the
  agent in the meantime is not changed. As with any rename, links to a renamed note keep working in every
  note that has one.
- **Nothing unseen comes along.** An approval that would make Mnemo act (a new `@mnemo:` line) or copy pictures
  from another folder is refused, and a new note needs its `content`.

One agent can have 100 approvals waiting, 5 MB of text in all. A decided approval keeps which note it was about, not its
text.

### Privacy rules

The owner can hide notes and folders from specific agents (web UI,
`/api/privacy`, or the `privacy_*` admin tools). For an API key covered by a
rule, every tool works as if the hidden paths did not exist: they are left out
of listings, search, the graph, tags, events, logs, locks and folder metadata; a
hidden path named in an argument is answered as not found, for reads and writes
alike; and folder operations that would carry hidden items along are refused.
If the rules cannot be read, the key sees nothing (fail closed). Browser
sessions are never filtered.

## Tools

R = read-only (needs only the `mcp` scope). W = changes the vault or server
state (also needs the `write` scope). Unless marked required, arguments are
optional. Paths are vault-relative, for example `Projects/Plan.md`. A path
copied in the web app (Copy path in a note or folder menu) works as is as the
`path` argument of `read_memory` and the other tools.

Notes and folders in tool answers carry `url`, the web address that opens them
in the browser: `/node/<path>` for a note (the vault-relative path, `.md`
included) and `/nodes/<Folder>/<Sub>` for a folder (`/nodes` for the top
level), every segment URI-encoded. The address is absolute when the server knows
its public URL (`MEMORA_BASE_URL`, else the scheme and host the MCP request
came in on; Mnemo and local use need `MEMORA_BASE_URL`), and the path alone
otherwise. Answers about deleted or trashed notes, `get_graph` and the logs
carry no `url`; a `url` a tool already returns (an image's) is kept.

### Notes (`note`)

| Tool | | Arguments | Purpose |
|---|---|---|---|
| `list_memory` | R | `sort` (`updated`, `created`, `title`, `name` (the file name), `folder` or `size`), `order` (`asc` or `desc`; default newest or biggest first, names A to Z), `folder` (string; `Root` = the top level alone), `deep` (boolean, default true: sub folders too), `created_by`, `updated_by` (strings: only the notes an agent made, or changed last), `from` (integer, default 1), `limit` (integer, default 50, at most 500) | Notes in the order asked for, a part at a time: `{folder, deep, sort, order, total, from, to, notes: [{path, name, updated, created?, bytes?}], next?}`. `total` counts all of them and `next` is the `from` of the next part. With a `folder` and no `sort`, the order kept for that folder is used (see `set_folder_meta`), otherwise `updated` (`created` with `created_by`). Who made or changed a note comes from the vault history, without one from the activity log; an agent's name is taken as people write it (`scout 2` for `Scout2`), and an unknown one is answered with the names there are. When a note was made comes from `created` or `date` in its frontmatter, else its first version in the vault history, else the file. Without any argument: every note grouped by its folder, the full parent path (`Projects/Atlas`; `Root` for the top level): `{folder: [{path, name, folder, mtime}]}`, which is long in a big vault. |
| `read_memory` | R | `path` (string, required) | Markdown body, frontmatter, tags and backlinks of one note. A `\` in a path is read as `/`; replies echo the normalized path. |
| `create_memory` | W | `title` (string, required), `folder` (string relative to the vault, default `Memory` when omitted or empty; `Root` for the top level), `content` (string; default is a stub with `created` frontmatter and a heading), `sources` (array of strings, see below) | Creates `<folder>/<title>.md` and returns `{ok, path}`. A trailing `.md` in the title is dropped; `/` and `\` in a title, an absolute folder and a folder that is a note are refused. Spaces are kept; `: * ? " < > | # ^ [ ]` and a leading dot are removed and names are cut at 80 characters; the reply then adds `renamed_from` and a `note`. A note whose name differs only in case from an existing one is refused. |
| `save_memory` | W | `path` (string, required), `content` (string, required) | Replaces the whole note. |
| `patch_memory` | W | `path` (string, required), `ops` (array, required), `sources` (array of strings) | Partial edits. Each op is an object: `{op:"append", text}`, `{op:"prepend", text}`, `{op:"replace", find, with}`, `{op:"highlight", find, color?, note?}`, `{op:"set_field", field, value}`, `{op:"add_tag", tag}`, `{op:"remove_tag", tag}`. |
| `delete_memory` | W | `path` (string, required), `permanent` (boolean, default false) | Moves a note to the Trash (`.Trash`), remembering where it came from and who deleted it: `{ok, path, trashed, to}`. `list_trash` shows it and `restore_trash` brings it back. `permanent: true` deletes it for good instead (`{ok, path, permanent}`) and is refused for keys without the `admin` scope. With version history on, every earlier version is erased from the history as well (every name the note had, its trash record and the commit messages naming it; other notes keep their versions but their revision ids change), so no one, agents included, can read it again. |
| `move_memory` | W | `path` (string, required), `folder` (string, required; relative to the vault, `Root` for the top level) | Moves a note into another folder. Wikilinks are rewritten where needed so each still names the note it named before (same-named notes included). |
| `rename_memory` | W | `path` (string, required), `new_name` (string, required) | Renames a note in its folder. |
| `upload_image` | W | `path` (string, required: the note the image belongs to), `name` (string, required, e.g. `diagram.png`), `data` (string, required: base64 or a `data:image/...;base64,` URL), `alt` (string), `append` (boolean, default false) | Stores a PNG, JPEG, WebP or GIF in the note's own folder (checked by content; the upload limit in Settings, Images applies, 5 MB by default). Identical bytes reuse the existing file; a taken name gets `-1`, `-2` ...: `{ok, path, name, bytes, url, markdown}`. Show it in the note with the returned `markdown` line, `![alt](path:name.png)`; `append: true` adds that line to the end of the note. The image then moves, goes to the Trash, is restored and is deleted with its note. |
| `list_images` | R | `folder` (string; `Root` or empty for the top level) or `path` (a note) | The images of one folder (not its sub folders), each with `used_in` (the notes and sections that show it); with `path`, the images that note shows and every image of its folder. |

`sources` says where a note comes from: every URL, file path or note path used, one per
item, or a few words when there is nothing to link (progress, a recap). `create_memory`,
`save_memory`, `patch_memory`, `batch_create` and `template_create` take it. New ones are
added to those the note has, a rewrite that leaves them out keeps them, and they are stored
as the note's `sources:` frontmatter. The owner can require them per agent (its page, or
Needs you on the Overview): a note such an agent leaves without any is saved with
`sources: "-"`, shown as not verified yet, and the result carries `sources_missing`.

Text is highlighted with `==text==`, in a colour with `=={blue}text==` (yellow, orange, red,
pink, purple, blue, cyan, teal, green, lime, brown, gray or a hex code), and explained with
`=={blue: what it means}text==`, which numbers it and lists the meaning under the note. The
`underline`, alone or with a colour (`=={underline red: due Friday}text==`), draws a line under
the text instead. The `highlight` op of `patch_memory` does this for the first place `find` stands that is not
highlighted yet; `find` is text inside one line, and `color: "none"` takes a highlight away.

A note may carry a cover, one line of its frontmatter (`patch_memory` with
`{op:"set_field", field:"cover", value:"sea"}`): a scene (`alps`, `sea`, `city`,
`dunes`, `meadow`, `mist`, `planet` or `ascii`), a colour (`#dfe5ec`), a picture
in the note's own folder (`harbour.png`, which then moves with the note), a
picture elsewhere in the vault (`Trips/harbour.png`) or an `https` address.

### Search (`search`)

| Tool | | Arguments | Purpose |
|---|---|---|---|
| `get_stats` | R | none | Counts of notes, links and folders. |
| `search_memory` | R | `q` (string; `query` is accepted as an alias) or `pattern` (string, a regular expression), `limit` (integer, default 12), `docs` (boolean, default false), `folder` (string, with `pattern`) | Search names, titles, boards with their lanes and cards, headings, folders, tags, frontmatter and bodies, ranked as the web app's search boxes rank them (see `GET /api/search` in API.md). A plain question works; slips of spelling, missing accents and other forms of a word are found too. With `docs: true` sections of Memora's own documentation come after the notes (`matched: "docs"`). `pattern` finds notes by how they are written, such as numbered lists (`^\s*\d+\. `): every line below the properties is tried, letter case ignored, and the answer is `{pattern, total, folders: [{folder, notes, of}], notes: [{path, lines, first}]}`, so one call says which folders have such notes and how many of theirs. Filters: `tag:x` / `#x` (the tag or tags starting with it) and `in:folder` (the folder path contains it; `in:"two words"`). Each hit has `matched` (`name`, `card`, `lane`, `heading`, `path`, `tag` or `content`), `place` (the card, lane or heading), `url`, and `title` when the note's title says more than its file name. The other tools that list notes, such as `list_memory` and `find_similar`, give the title the same way. |

### Query (`query`)

| Tool | | Arguments | Purpose |
|---|---|---|---|
| `query_memory` | R | `folder`, `tags`, `author`, `type`, `status` (strings), `limit` (integer, default 50) | Filter notes by frontmatter. |
| `find_similar` | R | `path` (string, required), `limit` (integer, default 8) | Notes most similar to one note (shared tags and words). |
| `suggest_links` | R | `path` (string, required), `limit` (integer, default 8) | Similar notes not yet linked from this one. |
| `list_tags` | R | none | Every tag with its usage count. |
| `rename_tag` | W | `old` (string, required), `new` (string, required) | Renames a tag across the vault. |
| `merge_tag` | W | `a` (string, required), `b` (string, required) | Merges tag `a` into tag `b` across every note. |

### Tags (`tag`)

| Tool | | Arguments | Purpose |
|---|---|---|---|
| `get_tags` | R | `path` (string; not in the advertised schema) | Every tag with its count, or the tags of one note when `path` is given. |
| `search_by_tag` | R | `tag` (string, required), `limit` (integer, default 50; not in the advertised schema) | Every note carrying a tag. |
| `add_tags` | W | `path` (string, required), `tags` (string, required, comma-separated) | Adds tags to a note. A leading `#` is stripped. |
| `remove_tags` | W | `path` (string, required), `tags` (string, required, comma-separated) | Removes tags from a note. |
| `set_tags` | W | `path` (string, required), `tags` (string, required, comma-separated) | Replaces a note's tag list. |

### Folders (`folder`, `ops`)

| Tool | | Arguments | Purpose |
|---|---|---|---|
| `list_folders` | R | `folder` (string, default the top level), `deep` (boolean, default false: every level below), `sort` (`name`, `notes` or `updated`), `order` (`asc` or `desc`), `from` (integer, default 1), `limit` (integer, default 100, at most 500) | Without arguments the top-level folders: `{count, folders: [{name, count, color}]}`. With any: the folders in one folder, sorted, as `{folder, deep, sort, order, total, from, to, folders: [{path, notes, here, folders, updated}], next?}`; `notes` counts sub folders too, `here` only the notes right in it. |
| `create_folder` | W | `name` (string, required) | Creates a folder. |
| `rename_folder` | W | `folder` (string, required), `name` (string, required, one segment) | Renames a folder in place. Notes, sub folders, color and icon move along. |
| `move_folder` | W | `folder` (string, required), `into` (string; empty or `Root` = top level) | Moves a folder with everything in it. |
| `move_folder_contents` | W | `folder` (string, required), `into` (string; empty = top level) | Moves everything inside a folder into another folder, then removes the empty folder. Name clashes get a `-N` suffix. |
| `delete_folder` | W | `folder` (string, required), `into` (string), `mode` (`move` or `trash`) | Deletes a folder. By default its notes (at any depth) move to the folder's parent (Root for a top-level folder), keeping the sub folder structure below it; wikilinks to them are rewritten. `into` sends them to another existing folder instead (`Root` = top level). `mode: "trash"` moves every note to `.Trash` instead (`list_trash` / `restore_trash` bring them back) and cannot be combined with `into`. Other files in the folder are deleted. |
| `folder_stats` | R | `folder` (string, required) | Note count and metadata for one folder. |
| `get_folder_meta` | R | `folder` (string) | Color, icon, description and order of one folder, or of every folder. `inherited` has the color and order it takes from a folder above. |
| `set_folder_meta` | W | `folder` (string, required), `color`, `icon`, `desc` (strings), `sort` (as in `list_memory`), `order` (`asc` or `desc`) | Sets folder display metadata. A field sent as an empty string is cleared. `sort` and `order` keep the order the folder's notes and sub folders are shown in, in the web app, the console and `list_memory`; the folders in it follow unless they have their own, and `Root` is the order of every folder without one. No file is renamed or moved. Activity shows who sorted a folder and how. |

### Graph (`graph`)

| Tool | | Arguments | Purpose |
|---|---|---|---|
| `get_graph` | R | none | Whole graph: `{nodes: [{id, path, folder, color, degree, tags, mtime}], links: [{source, target}]}`. Links name notes by `path` (a node's `id` is still the note name, which can repeat across folders). |
| `get_neighbors` | R | `path` (string, required), `depth` (integer, default 1) | Notes within N hops. |
| `get_subgraph` | R | `path` (string, required), `depth` (integer, default 1), `max_nodes` (integer, default 60) | Subgraph around one note. |
| `find_path` | R | `source` (string, required), `target` (string, required) | Shortest wikilink path between two notes. |
| `get_hubs` | R | `limit` (integer, default 10) | Most connected notes. |
| `get_isolated` | R | none | Notes with no links in or out. |
| `link_stats` | R | `path` (string, required) | Outgoing, incoming and unresolved links of one note. `links_to` / `linked_from` list note names; `links_to_paths` / `linked_from_paths` list the same notes by path, so same-named notes stay apart. |
| `broken_links` | R | none | Wikilinks pointing at notes that do not exist. |

The graph is keyed by note path, so notes with the same name in different
folders (several `Index.md`, say) are separate nodes for backlinks, `link_stats`,
`get_hubs`, `get_neighbors`, `get_subgraph`, `find_path` and `get_isolated`.
Links resolve the way opening them does: a path-qualified link
(`[[Projects/Index]]`) must match that path; a bare `[[Index]]` prefers the
linking note's own folder, then the shallowest path, then the first
alphabetically.

### Versioning (`version`)

| Tool | | Arguments | Purpose |
|---|---|---|---|
| `get_history` | R | `path` (string, required), `limit` (integer, default 20, at least 1) | Git history of a note, newest first, always an array of `{rev, date, author, message, version, total}` (plus `path` for commits under an earlier name: the history follows renames). `author` is the agent or user whose call made the change. `version` numbers the revisions from 1 (the oldest) to `total` (the current one), whatever `limit` is. |
| `get_note_at` | R | `path` (string, required), `rev` (string, required) | `{ok, path, rev, content}` at a revision. `rev` is one revision: a `rev` from `get_history`, `snap-<label>`, `HEAD~1` or `HEAD@{<date>}`. Unknown revisions, dates before the history and empty `rev` are errors. |
| `diff` | R | `path` (string, required), `rev_a` (string, required), `rev_b` (string) | `{path, from, to, changed, diff}` between two revisions, or `rev_a` against the current note. Ranges (`a..b`) and unknown revisions are errors. |
| `restore_memory` | W | `path` (string, required), `rev` (string, required) | Restores a note to a revision (a new commit). Give the current path; content under an earlier name is found. Restoring the old path of a renamed note is refused and names the current one. |
| `snapshot` | W | `label` (string, required) | Commits pending changes and tags the last commit `snap-<label>` (letters, digits, `.`, `_`, `-`; spaces become `-`; at most 40 characters; must be new). Use the tag as `rev`. |
| `soft_delete` | W | `path` (string, required) | Moves a note to `.Trash` and remembers where it came from. |
| `list_trash` | R | none | Notes in `.Trash`, newest first: `{name, path, original, deleted, by, title}` (`by` = `{id, name, kind}` of who deleted it, null when unknown). |
| `restore_trash` | W | `name` (string, required; `.md` optional), `into` (string) | Restores a note from `.Trash` to the path it was deleted from, or into the folder `into` (`Root` = top level). |

All versioning tools except `soft_delete`, `list_trash` and `restore_trash`
need version history on (see [CONFIGURATION.md](CONFIGURATION.md#version-history));
otherwise they answer "version history is off".

### Bulk writes (`write`)

| Tool | | Arguments | Purpose |
|---|---|---|---|
| `batch_create` | W | `notes` (array, required) of `{title (required), folder (default `Memory`), content, sources}` | Creates many notes in one call; titles and folders follow `create_memory`. Every item is checked first and nothing is created when one is malformed (missing title, wrong type, unknown key). The reply has one result per item: `{ok, path}` or `{ok: false, item, title, error}`. |
| `duplicate_memory` | W | `path` (string, required) | Copies a note as `<name>-copy` in the same folder (a long name is shortened so the suffix fits in 80 characters). |
| `merge_memory` | W | `paths` (array of strings, required: existing notes, each once, not `into`), `into` (string, required; `.md` optional) | Appends the body of each source, without its frontmatter, to `into` under `## from <name>`, and adds the sources' tags to the target's tags. `into` is created when missing. The sources are kept. Returns `{ok, into, created, merged, sources, tags_added}`. |
| `template_create` | W | `template` (string, required; a note in `Templates/`, as `Meeting` or `Meeting.md`), `title` (string, required), `folder` (string, default `Root`), `variables` (object) | Creates a note from a template with `{{var}}` substitution. `{{title}}` (the note title) and `{{date}}` (today, `YYYY-MM-DD`) are built in unless given in `variables`. Only notes in `Templates/` can be templates. |
| `bulk_replace` | W | `find` (string, required), `replace` (string, required), `folder` (string), `regex` (boolean, default false), `dry_run` (boolean, default false) | Find and replace across notes. `find` must not be empty or (with `regex`) match an empty string. `folder` includes its subfolders (`Root` = top level only); a missing folder is an error. With `regex`, `replace` expands `$1` / `${name}` (`$$` is a literal `$`); unknown groups are errors. Needs `write` even with `dry_run`. |
| `bulk_delete` | W | `paths` (array of strings), `folder` (string) | Moves many notes to `.Trash` (recoverable with `restore_trash`), by list and / or folder (with subfolders). Any invalid path (missing, outside the vault, a folder, not a note) refuses the whole call and is listed. |

### Collaboration (`collab`)

| Tool | | Arguments | Purpose |
|---|---|---|---|
| `lock_node` | W | `path` (string, required), `owner` (string, default the caller), `ttl` (integer seconds, default 300) | Soft lock on a note. |
| `release_lock` | W | `path` (string, required), `owner` (string, default the caller) | Releases a lock. |
| `get_locks` | R | none | Active locks. |
| `mention_agent` | W | `agent` (string, required), `path` (string, required), `message` (string) | Writes `> @agent: message` into a note. With agent `mnemo`, Memora's own agent answers it in the note (the request is struck through and the reply quoted under it). |
| `get_assignments` | R | `agent` (string) | Notes with `assigned_to` in their frontmatter. |

### Relay (`relay`)

Agent-to-agent requests inside Memora: a queue with claim tokens and statuses,
stored in `memora.db` (table `relay_request`), not in the vault. `mention_agent`
is separate and still writes a note.

| Tool | | Arguments | Purpose |
|---|---|---|---|
| `list_agents` | R | none | Active agents that can use the relay: `{agents: [{id, name, self}]}` (enabled API keys with the `mcp` and `write` scopes whose tool grant allows `check_inbox` and `reply`, while neither tool is disabled server-wide; sorted by name then id). |
| `ask` | W | `to` (string, required: agent id or unique name), `message` (string, required; at most 4000 characters), `idempotency_key` (optional, 1-128 characters), `kind` (`ask` default, `task`, `event`), `action` (optional, at most 64 lowercase letters/digits/`_`/`-`), `risk_hint` (`low`, `medium`, `high`), `parent_id`, `wait_seconds` (0-20), `ttl_seconds` (60-86400) | Queues a request and returns its id/status plus kind and policy metadata. `TASK` actions `read`/`analyze`/`docs` classify low; `code`/`config`/`notes-write` medium; `deploy`/`delete`/`access-change` high. An unknown or missing TASK action fails closed to high. Effective risk is the higher of policy risk and the optional hint, so a hint cannot lower risk. High-risk requests remain `queued` but are held from inbox claims until the owner approves them. `EVENT` is one-way and rejects `wait_seconds > 0` and `parent_id`. |
| `check_inbox` | W | `limit` (integer 1-20, default 5), `lease_seconds` (integer 30-600, default 120), `wait_seconds` (integer 0-20, default 0) | Claims up to `limit` eligible queued requests, oldest first. Requests held for approval are skipped. `ASK`/`TASK` items have a claim token and lease; an expired lease returns them to `queued` until 3 attempts, then marks them `expired`. An `EVENT` is completed as `answered` on delivery, with no claim token, lease or reply; it is delivered only once. Items include `status`, `kind`, `policy_risk` and approval metadata. |
| `reply` | W | `request_id` (string, required), `claim_token` (string, required), `status` (`answered` default, or `failed`), `message` (string; required for `answered`, at most 4000 characters) | Answers a claimed `ASK`/`TASK` with its claim token. `EVENT` cannot be replied to. Only once: the request must be `claimed`. Returns `{id, status}`. |
| `get_reply` | R | `request_id` (string, required) | Reads a request the caller sent or received, including `kind`, `action`, `risk_hint`, `policy_risk`, `needs_approval` and `approved_at`. A third key gets `request not found`. |
| `cancel` | W | `request_id` (string, required) | Cancels a request the caller sent while it is still `queued`; returns `{id, status}`. A third key gets `request not found`; a claimed or answered request cannot be cancelled. |

- **Identity** is the caller's API key id (`from_key`), never an argument: there is
  no `from` parameter, and the key's display name or an `Mcp-Session-Id` never
  changes who sent a request (the session id is recorded in `from_session` for
  correlation only). Only API-key callers may use the relay tools; browser
  sessions, the owner and local callers are refused with a message saying they
  need an API key.
- **Targets**: `to` matches an enabled relay-capable key id first, then a key name
  case-insensitively (relay-capable means the key can call `check_inbox` and `reply`:
  enabled, `mcp` and `write` scopes, granted both tools, neither disabled globally).
  An unknown, disabled or non-relay key is refused (`agent not found`),
  a name shared by two keys is refused as ambiguous (with their ids), and asking
  yourself is refused.
- **Limits**: `parent_id` chains stop at depth 4 (`depth` 0-4 allowed; depth 5 is
  refused with `depth limit`), a sender may have at most 20 `queued` requests at
  once, bodies are at most 4000 characters (counted in Unicode characters), and
  `wait_seconds` is at most 20. Expiry and pruning are lazy: every relay call
  sweeps expired leases/TTLs and deletes finished rows older than 7 days.
- **Polling**: there is no push stream. An agent picks up work with `check_inbox`
  (poll between its other work, or long-poll with `wait_seconds` 0–20);
  `ask`'s short wait is a convenience, not a delivery guarantee.
- **Lifecycle and timeouts**: `queued` is pending, `claimed` is accepted (claiming
  is the acknowledgement; the lease also bounds the running attempt), `answered`
  completes it, and `failed`, `expired`, `cancelled` are terminal. The three
  timeouts are separate: `wait_seconds` bounds server-side waiting for a message
  (a timeout claims nothing), `lease_seconds` bounds one attempt
  (30–600s; expiry requeues the request, at most 3 attempts, then `expired`), and
  `ttl_seconds` bounds the request overall. Replies are bound to the origin by
  `request_id` and its single-use claim token: a token from an expired attempt is
  rejected once the request is reclaimed, so an agent that crashes after claiming
  recovers the same request on its next check without a duplicate reply. Agents
  doing side-effecting work should still dedupe execution by `request_id`.
- **Owner view**: the web UI's Relay page under Agents (`/agents/relay`) lists
  requests by status, lets the signed-in owner cancel a queued request, and approve a
  held request. Approval is browser-session-only at
  `POST /api/relay/requests/{id}/approve`; API keys are refused.
- **Scopes and presets**: `list_agents` and `get_reply` are read-only and in the
  `reader` preset; `ask`, `check_inbox`, `reply` and `cancel` need the `write`
  scope (claiming a request mutates it, so `check_inbox` is not read-only). The
  `notes` preset lists all six, `kanban` none, and the tools sit in the `agents`
  tool group for on-demand tool lists.
- **Webhook events**: `relay.asked`, `relay.answered` and `relay.failed` are
  emitted with metadata only (request id, from/to, status, depth and held marker — never the
  message body or reply text) and can be subscribed to like any other webhook
  event, for example to get a Telegram ping when a request arrives.

### Activity and health (`ops`)

| Tool | | Arguments | Purpose |
|---|---|---|---|
| `get_events` | R | `since` (number, unix time), `folder`, `actor` (strings), `limit` (integer, default 50) | Recent note created, updated and deleted events. |
| `presence` | R | `window` (integer seconds, default 300) | Agents active within the window. |
| `get_logs` | R | `actor` (string: an agent), `what` (`all`, `changes`, `created`, `updated`, `deleted`, `moved`), `folder` (string, sub folders included), `range` (string: `today`, `yesterday`, `week`, `all`, `7d`…; default `all` for one agent, else `1d`), `order` (`desc`, the default, or `asc`), `from` (integer, default 1), `limit` (integer, default 100) | What agents did, a part at a time: `{range, order, total, from, to, count, events: [{time, actor, type, action?, path?, paths?, label?}], next?}`. `next` is the `from` of the next part. |
| `search_logs` | R | `q` (string, required), `range` (string, default `7d`), `actor` (string), `order`, `from`, `limit` (as in `get_logs`) | Keyword search in the activity log. |
| `digest` | R | `folder` (string), `since` (number), `actor` (string), `limit` (integer, default 50) | Event counts per actor and per type, and the paths of the notes touched, the latest first. |
| `healthcheck` | R | none | Note count, broken links, orphans and git status. |
| `stale_detection` | R | `days` (integer, default 30) | Notes untouched for more than N days. |

### Identity (`identity`)

| Tool | | Arguments | Purpose |
|---|---|---|---|
| `set_my_name` | W | `name` (string, required) | Sets the display alias shown in the activity feed and log. |
| `set_my_color` | W | `color` (string, required; `#rrggbb`, or `""` to reset) | Sets the calling API key's display color. Fails for browser sessions. |
| `list_actors` | R | none | `{me, aliases, actors: [{name, alias?, last, seconds_ago, did}]}`: the caller, every alias, and every agent seen here, the last active first. |

### Import and export (`interop`)

| Tool | | Arguments | Purpose |
|---|---|---|---|
| `export_memory` | W | `paths` (array of strings, required; notes or folders), `out_path` (string), `overwrite` (boolean, default false) | Writes a zip of the given paths to the server's exchange folder and returns `{ok, path, name, bytes, replaced}`, where `path` and `name` are the zip's file name. Every path must exist; missing ones are listed and nothing is written. `out_path` is a plain file name ending in `.zip` (letters, digits, `.`, `_`, `-`, at most 120 characters); the default is `memora-export-<unix seconds>.zip`. An existing zip of that name is only replaced with `overwrite: true`. |
| `import_memory` | W | `zip_path` (string, required), `overwrite` (boolean, default false) | Imports the `.md` notes of a zip in the exchange folder, by the file name `export_memory` returned. Returns `{ok, added, overwritten, skipped, unsafe, failed}`: `skipped` are existing notes kept (no `overwrite`), `unsafe` are entries with an absolute or escaping path (`{entry, reason}`), `failed` are entries too large or unreadable. |

The exchange folder is `exchange` in the state directory (`<MEMORA_STATE>/exchange`),
one per Memora instance, created with mode 0700.
Tools never read or write anywhere else on the server's disk.

### Checks, to-dos, pins and outside changes (`ux`)

| Tool | | Arguments | Purpose |
|---|---|---|---|
| `get_todos` | R | `path` (string) | Checklist items (`- [ ]`, `- [x]`) in one note, a folder or the whole vault. |
| `follow_ups` | R | none | Notes whose status is still awaiting action. |
| `validate_memory` | R | `path` (string, required) | Checks a note: frontmatter present and well formed, a valid `created` date, tags, and broken links (named in the issue and listed in `broken_links`). |
| `list_pins` | R | none | The owner's pinned notes and folders in sidebar order: `{count, pins:[{kind, path, position, missing}]}`. `missing` is true when the path no longer exists (renamed or deleted outside Memora). |
| `pin` | W | `path` (string, required), `kind` (`note` or `folder`; default: what the path is on disk), `position` (integer from 0; default: the end) | Pins an existing note or folder, or moves its pin. A note path may leave out `.md`. At most 200 pins. Returns the list. |
| `unpin` | W | `path` (string, required), `kind` | Removes a pin; the note or folder is not touched. Returns the list with `removed`. |
| `list_outside` | R | none | Changes made in the vault folder outside Memora (by hand or by another app) since they were last seen: `{count, items:[{kind, what, path, from?, notes, paths}]}`. `kind` is `added`, `removed` or `moved` (a rename is a move within the same folder), `what` is `note` or `folder`; a folder that appeared, went away or moved as a whole is one item, with `notes` its note count and `paths` its notes (at most 200 listed). |
| `mark_seen` | W | `paths` (array of strings), `all` (boolean) | Marks changes from `list_outside` as seen so they leave the list: each entry may be an item's `path`, its `from`, or one of its `paths`. `all: true` marks every change the key can see. Nothing in the vault is moved or changed. Returns `{ok, marked, left}`. |

Pins are shared by every browser of the owner (`/api/pins`). They follow their note or
folder through renames and moves done by Memora (over MCP or HTTP, including notes inside
a moved folder) and are removed when the item is deleted or moved to the trash; deleting a
folder removes every pin under it. A key whose privacy rules hide a path neither lists
nor changes its pin, and `position` counts only the pins the key can see.

What Memora itself writes (any HTTP or MCP call, Mnemo included) is never listed by
`list_outside`, even while other changes wait in the list; only notes and folders that appear, go away, move or are renamed in the vault
folder by other means are. Edits made outside to a note Memora already knows are not
listed (the note simply shows its new content). Moves are matched by content, so a note
moved and edited at the same time shows as one deleted and one new note. Memora starts the
list empty the first time it sees a vault. A key whose privacy rules hide a path does not
see it in the list and cannot mark it as seen; the owner still does. The same list is shown in the
sidebar (`/api/outside`). Hidden files and folders (such as iCloud `.icloud` placeholders or
`.stfolder`), files that are not notes and folders linked into the vault (symlinks) are not
read, so they are never listed; a note whose content is moved and edited in one go, or an
empty note that moves, shows as one note removed and one added.

### Kanban boards (`kanban`, `kanban_cards`, `kanban_boards`, `kanban_embed`)

Notes in the Obsidian Kanban format (`kanban-plugin` in the frontmatter; see
[KANBAN.md](KANBAN.md)). The tools come in four categories, so each can be
switched on or off on its own: `kanban` reads boards (read-only), `kanban_cards`
changes cards and lanes, `kanban_boards` creates, converts, renames, moves,
copies, deletes and styles boards, `kanban_embed` embeds boards in notes. All
are on by default, like the note tools; the three write categories need the
`write` scope.

Lanes are named by title (case is ignored when no title matches exactly) or by
their position from 0 written as digits. Cards are named by the `id` from
`kanban_get_board`, which stays while the card's text stays (moving or ticking
it off keeps it). Board edits take an optional `version` from
`kanban_get_board`: when the board changed since, the call fails with `board
changed: ... read it again` and nothing is written. Each write is one commit
(`kanban: <what> in <path>`), a `node_updated` event and an Activity entry, and
touches only the lines it changes; the `%% kanban:settings` block changes only
when a setting, color or style changes, and then only the member that changed
(unknown keys and the order of keys stay). A note that is not a board is
refused. Private paths and notes locked by another agent are refused as by the
note tools.

Cards have structured fields, written in the board's own syntax and settings
(`date-trigger`, `time-trigger`, `date-format`, `time-format`): `links`
(`[[note]]`), `tags` (`#tag`), `date` (`@{YYYY-MM-DD}`), `time` (`@@{HH:mm}`),
`checklist` (`- [ ] step` lines indented under the card) and `color`. Pieces
already in the text stay where they are; new ones go at the end of the first
line. A card's color is kept in the settings under `memora.cards` by the card's
block id (` ^abc123`, added to its first line when it has none); lane colors
(`memora.lanes`, by title) and the board's color and icon (`memora.board`) live
there too. WIP limits are the ` (N)` after a lane title; tag colors are the
plugin's own `tag-colors`.

One note is one board. For several boards in one note, create a board note per
board and embed each in the note with `kanban_embed` (a `![[Board name]]` line):
the web app shows every embedded board live in the note.

| Tool | | Arguments | Purpose |
|---|---|---|---|
| `kanban_list_boards` | R | `folder` (string; includes subfolders, `Root` = top level) | Boards the caller may see, most recently changed first: `{count, boards:[{path, title, lanes:[{title, cards}], cards, done, archived, version, mtime}]}`. |
| `kanban_due` | R | `range` (`overdue`, `today`, `upcoming` or `all`, default all), `days` (integer, default 7, at most 366), `today` (`YYYY-MM-DD`, default the server's local day), `folder` (string; includes subfolders) | Open cards with a due date across the boards the caller may see: `{today, days, counts:{overdue, today, upcoming}, overdue, due_today, upcoming}`, each card `{board, board_title, lane, lane_index, card, title, date, block}` sorted by date. A card's due date is its earliest date; done and archived cards are left out. Tick one off with `kanban_update_card` (`checked: true`) or move it with `kanban_move_card`, using `board` as `path` and `card`. |
| `kanban_get_board` | R | `path` (string, required; `.md` optional, or a note name) | `{path, version, lanes:[{index, title, max_items, color, complete, cards}], archive, counts:{lanes, cards, done, archived}, style:{color, icon}, tag_colors:{tag:{color, background}}, settings}`. A card is `{id, text, title, checked, task, tags, links, dates, times, block, color, checklist:[{text, done}], fields:{text, links, tags, date, time}}`; `fields.text` is the free text (without the pieces, the checklist and the block id). `settings` is the whole settings object. |
| `kanban_add_card` | W | `path`, `lane`, `text` (strings, required), `position` (integer from 0, default the bottom), `checked` (boolean), `links`, `tags` (arrays of strings), `date` (`YYYY-MM-DD`), `time` (`HH:mm`), `checklist` (array of `{text, done}`), `color` (string), `version` (string) | Adds `- [ ] text` (more lines indented under it) with the fields. Returns the board with `card` (the new id), `changed` and the new `version`. |
| `kanban_move_card` | W | `path`, `card`, `lane` (strings, required), `position` (integer from 0, default the bottom), `version` | Moves the card into the lane (the same lane to reorder). Into a `complete` lane checks it, out of one unchecks it. Returns the board and `card`. |
| `kanban_update_card` | W | `path`, `card` (strings, required), `text`, `links`, `tags`, `date` (`""` clears), `time` (`""` clears), `checklist` (the whole list; `[]` removes it), `color` (null clears), `checked`, `archived` (boolean), `lane`, `version` | The fields apply over the card's current text: `text` replaces the free text, everything left out stays. `archived: true` moves the card under the board's `## Archive` (made when missing), `archived: false` brings an archived card back into `lane` (default the first lane); `archived` cannot be combined with other changes. Returns the board and `card` (the id after the change). |
| `kanban_card` | W | `path`, `card`, `action` (required: `duplicate`, `delete`, `restore`), `lane`, `version` | `duplicate` copies the card just below it (with its color, under a new block id); `delete` removes it for good; `restore` brings an archived card back into `lane` (default the first lane). Returns the board and `card`. |
| `kanban_lane` | W | `path`, `action` (required: `add`, `rename`, `move`, `delete`, `duplicate`, `archive_cards`, `clear`, `color`, `limit`), `lane`, `title`, `position` (integer from 0), `color` (string or null), `max` (integer from 0), `version` | Lanes: add (`title`, `position`), rename (the WIP limit and color stay), move (`position`), delete (an empty lane), duplicate (cards too; optional new `title`), archive every card, delete every card, set or clear the color, set the WIP limit (`max`, 0 removes it). Returns the board. |
| `kanban_board` | W | `action` (required: `create`, `convert`, `rename`, `move`, `duplicate`, `delete`, `style`, `tag_color`, `settings`), `path`, `folder`, `title`, `lanes` (array of strings), `to`, `color`, `icon`, `tag`, `background`, `settings` (object), `version` | `create`: a board note `title` in `folder` (default `Memory`) with `lanes` (default To do, Doing, Done with Done marked Complete). `convert`: the note `path` becomes a board (headings become lanes, list items cards, other text is dropped and counted in `converted.dropped`; `lanes` names the default lanes); a normal save, so the old text stays in history. `rename` (`to` = new name), `move` (`to` or `folder`), `duplicate`, `delete` (to the Trash) behave exactly like `rename_memory`, `move_memory`, `duplicate_memory` and `soft_delete`. `style`: `color` and `icon` (null clears). `tag_color`: `tag`'s `color` (null removes) and `background`. `settings`: Obsidian Kanban settings `{key: value}` (null removes), such as `date-colors`, `tag-colors`, `lane-width`, `date-format`, `time-format`, `date-trigger`, `time-trigger`, `date-display-format`, `show-checkboxes`, `hide-tags-in-title`, `hide-date-in-title`, `show-relative-date`, `link-date-to-daily-note`, `new-card-insertion-method`, `archive-with-date`, `max-archive-size`; other keys are refused. |
| `kanban_embed` | W | `note`, `board` (strings, required), `remove` (boolean) | Adds `![[Board]]` (or `![[Folder/Board]]` when the name alone would find another note) at the end of `note` after a blank line; with `remove`, takes out every line that is only an embed of or a link to the board. `board` must be a board and `note` must not be one. A normal save of the note. Returns `{ok, note, board, link, changed}`. |

### Admin tools (`admin`)

Listed and callable only for keys with the `admin` scope (and for browser
sessions). They are not part of the switchable catalog: global tool switches and
a key's tool list do not apply to them, and they do not need `write`.

| Tool | Arguments | Purpose |
|---|---|---|
| `admin_list_tools` | none | `{tools: [{name, category, description, enabled}]}` for every catalog tool. |
| `admin_set_tool` | `name` (string, required), `enabled` (boolean, required) | Switches a catalog tool on or off for every key. Returns `{ok, name, enabled}`. |
| `privacy_list` | `path` (string), `kind` (`node` or `folder`) | Without `path`: every privacy rule. With `path`: that note or folder's own rule, the folder rules it inherits, and which agents can see it. |
| `privacy_set` | `path` (string, required), `agents` (array of key ids or names, required; a comma-separated string also works), `kind` (`node` or `folder`), `mode` (`deny` or `allow_only`, default `deny`) | Replaces the rule on a path. `deny` hides it from the listed agents; `allow_only` hides it from every other agent, including keys created later. `deny` with no agents removes the rule. A node rule follows its note through renames and moves. |
| `privacy_clear` | `path` (string, required), `kind` (`node` or `folder`) | Removes the path's own rule. Rules on parent folders still apply. |

When `kind` is omitted it is taken from the path on disk: a folder if a folder
exists there, otherwise a note.

## Identity and tracking

Every tool call is published to the web UI's realtime activity stream as an
`ai_activity` start and end pair, named after the API key (or the signed-in
user), with the note paths involved. Calls are also counted per key: the Agents
page and `GET /api/keys` show each key's `uses`, `last_ip`, and the tools it has
called recently. `initialize` registers the connection under the key's name
(`GET /api/aliases`). `set_my_name` changes the alias shown in the activity
feed and log, and `set_my_color` changes the key's color in the UI. See
[API.md](API.md) for the HTTP endpoints.
