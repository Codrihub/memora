# memora-relay — rancangan singkat (v1)

Tanggal: 2027-01-01
Repo: `Codrihub/memora` v3.5.3 (AGPL-3.0-or-later), clone lokal `C:\Users\BerkahGreenShop\memora\repo`

## Tujuan

Agen yang terdaftar di Memora (masing-masing punya API key) bisa saling mengirim
tugas lewat antrean dengan status dan balasan — tanpa Tailscale, tanpa menumpang
catatan (`mention_agent`) yang tidak punya klaim atau status.

## Kenapa ini cocok dengan arsitektur yang ada

- `memora-state` memegang semua SQL + migrasi `memora.db` (`Db::write` =
  `BEGIN IMMEDIATE`), jadi klaim atomik dan batas waktu bisa dijamin di satu
  transaksi.
- `memora-mcp` memegang katalog tool; `Caller` sudah membawa `id` (= id API key),
  `name` (nama key), `perms`. Identitas pengirim ditentukan server dari key.
- `McpServer::handle_as` dijalankan di `spawn_blocking` (lewat `vault_work` di
  `memora-http`), jadi `ask` yang menunggu sebentar tidak memblokir runtime.
- Tidak ada nama tool yang bentrok: `ask`, `reply`, `cancel`, `check_inbox`,
  `get_reply`, `list_agents` belum dipakai.
- Request global di-timeout 30 detik di `memora-http`.

## Pendekatan

1. **Relay di dalam Memora (dipilih)** — crate baru `memora-relay`, tabel baru di
   `memora.db` (migrasi 0010), 6 tool di katalog MCP.
2. Tincan berdampingan — sudah jalan di mesin ini lewat Tailscale, tapi relay-nya
   di Linux (`abi-server`) dan identitas memakai roster Tincan, bukan API key
   Memora.
3. Antrean lewat catatan (`mention_agent` + `get_assignments`) — tanpa status,
   tanpa klaim atomik; dua agen bisa mengambil tugas yang sama.

## Desain

### Crate dan lapisan

- `crates/state`:
  - `migrations/0010_relay.sql` — tabel antrean.
  - `src/relay.rs` — semua SQL antrean (insert, klaim, balas, expire, prune).
  - Tanpa trigger revisi domain (relay bukan cache server; tidak menambah
    `REVISION_TRIGGERS`).
- `crates/relay` (`memora-relay`, library baru di workspace):
  - Mesin status, validasi argumen, aturan batas (kedalaman, ukuran pesan, TTL,
    lease, percobaan ulang), pembersihan baris lama.
  - Depends ke `memora-state` (dan `memora-gateway` untuk `random_token`); tanpa
    SQL sendiri.
- `crates/mcp`:
  - `src/relay_tools.rs` — 6 `spec(...)` kategori baru `relay`, grup `agents` di
    `toolset.rs`; `activity.rs` READ_ONLY memuat `check_inbox`, `get_reply`,
    `list_agents`; `lib.rs` (`catalog`, `all_tool_names`, `answer`,
    `call_tool_inner`) merutekan nama relay ke `relay_tools::call`.
  - `Caller.session` diisi `Mcp-Session-Id` di `memora-http::h_mcp`.
  - `ask`/`reply` mempublikasikan event hub (`relay_request`, `relay_reply`) agar
    UI browser bisa menampilkannya kemudian — **ditunda, tidak di v1**.
- `crates/http` (opsional, tidak untuk v1): halaman antrean di UI; `/ws` sudah
  ada untuk browser.

### Tabel

```sql
CREATE TABLE relay_request (
  id               TEXT PRIMARY KEY,          -- 'r_' + 128-bit hex
  from_key         TEXT NOT NULL REFERENCES api_key(id),
  to_key           TEXT NOT NULL REFERENCES api_key(id),
  from_session     TEXT,                      -- Mcp-Session-Id pemanggil ask
  body             TEXT NOT NULL,             -- <= 4000 karakter
  status           TEXT NOT NULL DEFAULT 'queued'
                   CHECK (status IN ('queued','claimed','answered','failed','expired','cancelled')),
  depth            INTEGER NOT NULL DEFAULT 0,
  root_id          TEXT,                      -- id ask pertama dalam rantai
  claim_token      TEXT,                      -- diisi saat diklaim
  claimed_at       INTEGER,
  lease_expires_at INTEGER,
  attempts         INTEGER NOT NULL DEFAULT 0,
  expires_at       INTEGER NOT NULL,          -- batas antre (default 1 jam)
  reply            TEXT,
  answered_at      INTEGER,
  created_at       INTEGER NOT NULL,
  updated_at       INTEGER NOT NULL
);
CREATE INDEX relay_inbox ON relay_request(to_key, status, created_at);
CREATE INDEX relay_outbox ON relay_request(from_key, created_at);
```

### Identitas dan target

- Pengirim = `caller.id` (id API key dari `mw_auth`). Agen **tidak boleh** mengisi
  nama pengirim; parameter `from` tidak ada.
- `list_agents` mengembalikan key aktif yang boleh memakai tool relay:
  `id`, `name`, `self` (bool). `online` (dari `last_seen` key / alias) ditunda,
  tidak di v1. Menyebut nama agen lain memang membuka daftar nama key ke agen —
  tercatat sebagai keputusan yang disengaja untuk localhost/self-host.
- Target `ask(to, ...)`: cocokkan `id` key; kalau bukan id, cocokkan nama key dan
  tolak bila ambigu. `to` tidak boleh diri sendiri (atau boleh, tapi tak berguna).
- `Mcp-Session-Id` pemanggil disimpan di `from_session` untuk korelasi.

### Status dan transisi

```
queued ──claim──▶ claimed ──reply(answered)──▶ answered
   │                 └─────reply(failed)────▶ failed
   │                 └─lease habis & attempts < 3──▶ queued (attempts+1)
   │                 └─lease habis & attempts >= 3──▶ expired
   ├─expires_at lewat──▶ expired
   └─cancel oleh peminta──▶ cancelled
```

- Klaim: `UPDATE relay_request SET status='claimed', claim_token=?, claimed_at=?,
  lease_expires_at=?, attempts=attempts+1 WHERE id = (SELECT id FROM relay_request
  WHERE to_key=? AND status='queued' ORDER BY created_at LIMIT 1) RETURNING ...`
  di dalam `Db::write` (`BEGIN IMMEDIATE`).
- Kedaluwarsa lease dan TTL dicek malas (lazy) di awal setiap operasi relay; prune
  baris selesai > 7 hari juga malas di setiap operasi relay (tanpa task latar).
- Balasan: hanya pemegang `claim_token` (dan `to_key` = pemanggil) yang boleh
  `reply`; satu balasan per request; transisi hanya dari `claimed`.
- `cancel`: hanya `from_key`, hanya saat `queued`.

### Tool

| Tool | Argumen | Hasil |
|---|---|---|
| `list_agents` | — | daftar key aktif yang bisa memakai relay |
| `ask` | `to`, `message`, `wait_seconds?` (0–20, default 0), `ttl_seconds?` (60–86400, default 3600), `parent_id?` (request yang sedang kamu kerjakan; server menurunkan `depth` dan `root_id` darinya) | `{id, status, reply, to}` |
| `check_inbox` | `limit?` (1–20, default 5), `lease_seconds?` (30–600, default 120) | item terklaim: `{id, from, body, depth, claim_token, lease_expires_at}` |
| `reply` | `request_id`, `claim_token`, `message?`, `status?` (`answered` default / `failed`) | `{id, status}` |
| `get_reply` | `request_id` | `{id, status, reply, from, to, timestamps}` |
| `cancel` | `request_id` | `{id, status}` |

- `ask` dengan `wait_seconds > 0`: loop tidur pendek (mis. 250 ms) sambil membaca
  DB sampai `answered`/`failed`/habis waktu, lalu kembalikan ID + status. Cap 20
  detik agar di bawah timeout request 30 detik.
- Di katalog, `ask`/`reply`/`cancel` butuh scope `write`; `check_inbox` /
  `get_reply` / `list_agents` read-only.
- Preset key: `reader` mendapat `list_agents`, `check_inbox`, `get_reply`;
  `notes` mendapat keenamnya; `kanban` tidak.
- Hanya pemanggil API key (agen) yang boleh memakai tool relay; sesi browser
  pemilik ditolak dengan pesan jelas.
- Batas: `depth <= 4` (ditolak di atasnya), maks 20 `queued` per `from_key`, pesan
  <= 4000 karakter. Bila `depth` melebihi batas, `ask` gagal dengan pesan jelas.

### Privasi, keamanan, loop

- Pesan relay hidup di `memora.db`, **bukan** di vault; tidak ikut aturan privasi
  folder dan tidak muncul di pencarian/catatan. Agen yang boleh membaca catatan
  rahasia tetap bisa menyalin isinya lewat pesan — relay tidak bisa mencegah itu.
- Pesan antaragen diperlakukan sebagai data; tidak ada eksekusi aksi.
- `cancel` dan `reply` dicek kepemilikan berdasarkan `caller.id`.
- `ask` tidak menulis catatan; tidak ada efek samping vault.

## Non-goal v1

- Membangunkan agen tanpa polling (stream SSE / webhook ke agen). Webhook yang ada
  hanya bisa diatur pemilik yang login.
- Halaman UI antrean, ekstensi Chrome, council, task list, akses publik.
- Enkripsi isi pesan antrean (DB sudah 0600, sama seperti state lain).
- Event hub `relay_request`/`relay_reply` dan field `online` di `list_agents`
  (keduanya ditunda; tidak ada di implementasi v1).

## Status implementasi

- Selesai: `crates/relay` masuk workspace; migrasi 0010 dan `memora_state::relay`;
  enam tool MCP + `Caller.session`; preset/scope/grup; dokumentasi
  `docs/MCP.md`, `docs/ARCHITECTURE.md`, `docs/DATABASE.md`.
- Tes: klaim atomik (klaim berikutnya hanya request berikutnya), lease habis →
  requeue/expired, balasan dengan token salah ditolak, `cancel` setelah klaim
  ditolak, `ask` wait_seconds berpindah ke answered, depth > batas ditolak.
- Catatan lisensi: AGPL-3.0-or-later; distribusi biner/hosting publik yang
  dimodifikasi mewajibkan sumber tersedia.
