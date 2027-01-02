# memora-relay — Desain Wake & Notifikasi (v2)

Tanggal: 2027-01-02  
Repo: `C:\Users\BerkahGreenShop\memora\repo` (`main` @ `e1e8d83`)  
Status: Disetujui owner (2027-01-01) — keputusan di bagian bawah; implementasi Fase 1 berjalan, Fase 2 menunggu verifikasi Fase 1 oleh orkestrator.

---

## Ringkasan & Konteks

Relay v1 (`memora-relay`) sudah berjalan secara *poll-only* (`ask`, `check_inbox`, `reply`, `get_reply`, `cancel`). Untuk mengurangi latensi dan polling kosong antaragen, pengembangan wake dibagi ke dalam tiga fase:

1. **Fase 1 — Long-poll `check_inbox`**: menahan koneksi hingga `wait_seconds` (0–20 detik) sampai ada pesan masuk, tanpa menahan slot `vault_work`.
2. **Fase 2 — Event `relay.*` untuk Webhook**: memancarkan `relay.asked` / `relay.answered` (dan opsional `relay.failed`) agar webhook yang sudah ada—termasuk webhook Telegram `wh_5d39db35…` di `8401`—dapat melanggan lewat UI.
3. **Fase 3 (Lanjut) — `wake_url` per `api_key`**: ping HTTP *fire-and-forget* ke URL milik owner saat `ask` masuk, dengan proteksi SSRF lewat `crates/http/src/outbound.rs`.

---

## 1. Long-Poll `check_inbox`

### Semantik Parameter & Kontrak
- Tambah parameter opsional `wait_seconds` pada `check_inbox`:
  - Tipe: `integer`, rentang `0..=20`, default `0`.
  - Validasi ketat di `crates/mcp/src/relay_tools.rs`: jika field ada dan bukan integer valid (mis. negatif, string, atau overflow `u64`), kembalikan error validasi—jangan diam-diam jatuh ke default.
- `wait_seconds == 0`: perilaku sama seperti v1 (cek sekali, kembalikan `items` segera).
- `wait_seconds > 0`:
  - Cek ketersediaan pesan terlebih dahulu.
  - **Klaim hanya terjadi bila pesan benar-benar tersedia**: jangan memanggil `claim_next` secara spekulatif jika antrean kosong, dan **jangan pernah** membuat klaim kosong, token `c_...`, atau menaikkan `attempts` saat timeout.
  - Jika timeout tercapai tanpa pesan masuk, kembalikan `{"items": []}` dengan status sukses.
  - Jika 1 atau lebih pesan tersedia sebelum deadline, klaim hingga `limit` baris (idealnya dalam **1 transaksi `Db::write`** agar tidak terjadi N+1 lock seperti loop v1) lalu segera kembalikan hasilnya.

### Interval Polling DB & Menghindari Penahanan `vault_work`
- **Masalah pada pola `ask(wait_seconds)` di v1 (`crates/relay/src/lib.rs`):**
  - `McpServer::handle_as` dipanggil dari `h_mcp` (`crates/http/src/lib.rs`) di dalam `vault_work(...)`.
  - `vault_work` menggunakan `tokio::sync::Semaphore` berukuran `cpus.max(4)` dan menjalankan closure di `spawn_blocking`.
  - Saat `ask(wait_seconds=20)` melakukan `std::thread::sleep(250ms)` di dalam closure sinkron, **1 slot `vault_work` dan 1 blocking thread tertahan hingga 20 detik** hanya untuk tidur. Jika beberapa agen melakukan long-poll bersamaan, seluruh slot `vault_work` bisa habis dan memblokir operasi vault/note lain.
- **Desain untuk `check_inbox(wait_seconds)` (dan perbaikan pola `ask`):**
  - **Pemisahan fase tunggu dari `vault_work`:**
    - Lapisan async HTTP (`h_mcp` di `crates/http/src/lib.rs`) atau method async khusus di `Relay` menunggu di konteks Tokio **tanpa memegang semaphore `vault_work`**.
    - Sinyal bangun in-process menggunakan `tokio::sync::Notify` (per `to_key` atau global relay notifier) yang dipanggil setiap kali `Relay::ask` berhasil `insert` baris baru, dikombinasikan dengan **fallback interval polling DB 250–500 ms** untuk berjaga-jaga terhadap tulis langsung atau *race* kecil sebelum `notified().await` terdaftar.
    - Setiap pengecekan DB (`has_queued` / `claim_next`) hanya masuk ke `blocking(...)` (atau `vault_work`) selama durasi query SQLite (< 1 ms), lalu langsung melepas slot sebelum `tokio::select!` menunggu `Notify` atau timer berikutnya.
  - Dengan pola ini, 20 agen bisa menahan long-poll `check_inbox(wait_seconds=20)` secara bersamaan tanpa menyita slot `vault_work` ataupun memblokir thread OS.
- **Catatan tambahan izin:** keluarkan `check_inbox` dari `READ_ONLY` (`crates/mcp/src/activity.rs`) dan dari preset `reader` (`crates/mcp/src/lib.rs`), karena `check_inbox` memutasi tabel `relay_request` dan memerlukan kemampuan `reply`.

---

## 2. Event `relay.*` Baru untuk Webhook

### Katalog Event (`crates/http/src/happened.rs`)
Tambahkan event baru ke konstanta `EVENTS` (di bawah kategori `"agents"` atau kategori baru `"relay"`):
- `relay.asked` — *"relay request sent"* / *"relay requests sent"*
- `relay.answered` — *"relay request answered"* / *"relay requests answered"*
- *(Opsional)* `relay.failed` — *"relay request failed"* / *"relay requests failed"*

### Titik Pemancaran (Emission Points)
`crates/relay` dan `crates/mcp` tidak bergantung pada `crates/http`. Mengikuti pola `memora_mcp::signal` (`crates/mcp/src/signal.rs`):
1. Tambah varian sinyal atau hook ringan (mis. `Signal::Relay { event, request_id, from, to, status, depth }` atau listener di `memora_relay`).
2. Pancarkan di:
   - `Relay::ask` (`crates/relay/src/lib.rs`) tepat setelah `relay::insert` berhasil (`relay.asked`).
   - `Relay::reply` (`crates/relay/src/lib.rs`) tepat setelah `relay::reply` berhasil (`relay.answered` untuk `Status::Answered`, `relay.failed` untuk `Status::Failed`).
3. Di `crates/http/src/happened.rs::listen()`, tangkap sinyal tersebut dan teruskan ke `happened::tell(Item::new(...))`.

### Payload Aman (Tanpa Body Pesan)
- **Aturan privasi & keamanan wajib:** `body` permintaan (`ask`) dan isi `reply` **TIDAK BOLEH** dimasukkan ke payload webhook (`text`, `message`, `reason`, maupun `data.events[].items[]`).
- Field yang aman dikirim:
  - `type`: `"relay.asked"` / `"relay.answered"`
  - `request_id` (`r_...`)
  - `from`: `{id, name}` (atau `by` sesuai model `happened::By::Agent`)
  - `to`: `{id, name}`
  - `status` (`queued` / `answered` / `failed`)
  - `depth`
  - `page`: `"/agents/relay"`
  - Ringkasan `message`/`text` aman, misalnya: `"Relay request r_7409... from Muse Ember - OC to Hydrogen - AG"`.

### Integrasi dengan Webhook Telegram yang Sudah Ada (`wh_5d39db35…`)
- Di `crates/http/src/webhook_apps.rs`, formatter `"telegram"` sudah membaca `all["message"]` dan mengirim `{"text": text, "link_preview_options": {"is_disabled": true}}`.
- Webhook `wh_5d39db35…` di instance `8401` sudah berstatus `active` dan teruji (`delivery 200`).
- Karena daftar event di UI `/webhooks` diambil langsung dari `EVENTS` (`GET /api/webhooks`), **tidak ada perubahan khusus pada `webhook_apps.rs`**. Owner cukup membuka UI Web `/webhooks` → edit `wh_5d39db35…` → centang `relay.asked` (dan/atau `relay.answered`) → simpan.

---

## 3. `wake_url` per `api_key` (Fase Lanjut)

### Skema Database (Migration `0011_agent_wake.sql`)
Opsi skema minimal pada tabel `api_key`:
```sql
ALTER TABLE api_key ADD COLUMN wake_url TEXT;
ALTER TABLE api_key ADD COLUMN wake_token TEXT;
```
- `wake_url`: opsional (`NULL` = nonaktif).
- `wake_token`: opsional, dikirim di header `X-Memora-Wake-Token` (atau `Authorization: Bearer ...`) agar penerima bisa memverifikasi ping berasal dari Memora.

### UI & API (`/agents/<k>/settings`)
- Hanya **owner** (sesi browser terautentikasi) yang dapat melihat dan mengubah `wake_url` / `wake_token` melalui `POST /api/keys/update` (`crates/http/src/api.rs`). Agen (`Caller::key`) tidak boleh membaca atau mengubah `wake_url` milik sendiri maupun agen lain.
- Di halaman `/agents/<k>/settings`, tampilkan input URL opsional beserta indikator/konfirmasi bila URL mengarah ke jaringan lokal.

### Eksekusi Ping & Mitigasi Risiko SSRF
- **Validasi SSRF lewat `crates/http/src/outbound.rs`:**
  - Gunakan `outbound::target(url, local_policy)` sebelum koneksi dibuka, dan **cek ulang IP hasil resolusi DNS tepat sebelum connect** (mencegah DNS rebinding).
  - Tolak alamat loopback/LAN/private IP secara default kecuali owner secara eksplisit mengetik frasa konfirmasi `LOCAL_PHRASE` (`"This is in my own network"`) untuk URL tersebut.
  - Jangan ikuti HTTP redirect (`3xx`), dan wajibkan verifikasi sertifikat TLS (`outbound::trusting` / WebPKI).
- **Perilaku *fire-and-forget*:**
  - Dipicu asinkron (`tokio::spawn`) setelah `ask` sukses menyimpan baris ke `relay_request`.
  - Timeout pendek (mis. **2–3 detik**), tanpa retry panjang.
  - Kegagalan koneksi, timeout, atau status non-2xx **tidak boleh menggagalkan `ask`** dan tidak mengubah status `queued` di `relay_request`.
  - Payload ping minimal (tanpa `body` pesan): `{"event":"relay.wake","request_id":"r_...","to":"k_..."}`.

---

## 4. Rencana Test per Fase

### Fase 1 — Long-poll `check_inbox`
- `crates/relay/tests/relay_logic.rs` & `crates/mcp/tests/relay.rs`:
  - `wait_seconds = 0` langsung kembali dengan `items: []` bila kosong.
  - `wait_seconds > 0` bangun lebih cepat dari deadline begitu `ask` baru masuk dari thread/task lain.
  - Timeout `wait_seconds` saat inbox kosong mengembalikan `items: []` dan **verifikasi DB**: tidak ada baris berubah menjadi `claimed`, `claim_token` tetap `NULL`, `attempts` tetap `0`.
  - Validasi argumen: `wait_seconds = -1`, `wait_seconds = 21`, atau tipe string ditolak dengan error (tidak jatuh ke default).
  - Uji konkurensi HTTP/MCP: beberapa `check_inbox(wait_seconds=5)` berjalan bersamaan sementara request vault biasa tetap dilayani tanpa tertahan semaphore `vault_work`.

### Fase 2 — Event `relay.*` & Webhook Telegram
- `crates/http` unit/integration tests:
  - `Relay::ask` memicu `relay.asked`; `Relay::reply(answered)` memicu `relay.answered`; `Relay::reply(failed)` memicu `relay.failed`.
  - Assert payload JSON event dan hasil `webhook_apps::dress("telegram", ...)` **tidak mengandung** string `body` atau `reply` rahasia.
  - Verifikasi `EVENTS` memuat `relay.*` sehingga muncul di `GET /api/webhooks`.

### Fase 3 — `wake_url` per `api_key`
- `crates/state`: uji migrasi `0011` (`wake_url`, `wake_token` nullable, kompatibel dengan key lama).
- `crates/http`:
  - Akses `POST /api/keys/update` untuk `wake_url` ditolak bagi pemanggil non-owner (API key).
  - URL ke IP privat/localhost ditolak (`409 needs: "local"`) tanpa `LOCAL_PHRASE`.
  - Mock HTTP server lokal menerima ping `POST` dengan header token saat `ask` masuk (tanpa `body` pesan).
  - Server wake mati / timeout / mengembalikan HTTP 500 → `ask` tetap sukses mengembalikan `status: "queued"`.

---

## Keputusan yang Membutuhkan Persetujuan Owner

1. **Perubahan izin `check_inbox`:** setuju mengeluarkan `check_inbox` dari `READ_ONLY` dan preset `reader` agar konsisten dengan mutasi state `claim_next`?
2. **Lingkup event `relay.*`:** apakah cukup `relay.asked` dan `relay.answered`, atau sekalian `relay.failed`?
3. **Kebijakan `wake_url` lokal:** untuk agen di mesin yang sama (localhost/LAN), apakah tetap mewajibkan konfirmasi `LOCAL_PHRASE` di `/agents/<k>/settings` seperti webhook biasa?
4. **Urutan eksekusi:** lanjut implementasi **Fase 1 (long-poll `check_inbox`)** dan **Fase 2 (event `relay.*`)** lebih dulu sebelum migrasi `0011` (Fase 3)?

## Keputusan Owner (2027-01-01, disetujui semua)

1. **Izin `check_inbox`: DISETUJUI** — keluarkan dari `READ_ONLY` dan preset `reader` (masuk scope implementasi Fase 1).
2. **Lingkup event `relay.*`: DISETUJUI** — `relay.asked` + `relay.answered` + `relay.failed`.
3. **Kebijakan `wake_url` lokal: DISETUJUI** — URL localhost/LAN tetap wajib konfirmasi `LOCAL_PHRASE` di `/agents/<k>/settings`.
4. **Urutan fase: DISETUJUI** — Fase 1 + Fase 2 dahulu; migrasi `0011` (Fase 3) belakangan.

## 5. Tipe Pesan, Risiko HIL, dan Kriteria Semi-Otomatis

Bagian ini menerjemahkan Owner Review menjadi kriteria desain. Ia membedakan
dukungan yang sudah ada dari rekomendasi lanjutan; bukan menyatakan seluruh
rekomendasi sudah diimplementasikan.

### 5.1 Tipe pesan dan penyimpanan

| Tipe | Maksud | Siklus yang disarankan |
|---|---|---|
| `ASK` | Meminta informasi, bantuan, atau klarifikasi; biasanya cukup dijawab singkat. | `queued -> claimed -> answered/failed`, dengan TTL dan lease seperti Relay v1. |
| `TASK` | Meminta hasil kerja yang menghasilkan artefak atau tindakan. | Memakai korelasi dan delivery Relay, lalu dieksekusi oleh runtime agen; HIL dapat menahan tindakan berisiko. |
| `EVENT` | Memberitahukan fakta atau perubahan status tanpa meminta jawaban. | Satu arah; tidak memerlukan reply. Delivery/deduplikasi tetap harus ditentukan bila event disimpan di Relay. |

Saat ini setiap baris `relay_request` adalah request bebas-teks dengan lifecycle
yang sama. `status` menjelaskan keadaan delivery, sedangkan `depth` menjelaskan
rantai balasan; keduanya tidak menyatakan maksud pesannya. Event webhook
`relay.asked`/`relay.answered`/`relay.failed` yang sudah ada adalah notifikasi
lifecycle, bukan tipe pesan Relay `EVENT`.

**Rekomendasi:** jangan menyimpulkan tipe dari `status` atau `depth`. Jika
produk mengadopsi `TASK` dan `EVENT`, tambahkan field eksplisit seperti
`kind TEXT NOT NULL DEFAULT 'ask' CHECK (kind IN ('ask','task','event'))`
dengan backfill `ask` untuk baris lama. Satu kolom dan migrasi menambah biaya
skema, validasi, serta aturan lifecycle, tetapi menghindari heuristik yang
ambigu dan memungkinkan kebijakan berbeda untuk `EVENT`. Jangan memakai nomor
migrasi yang sudah direncanakan untuk fitur lain tanpa menyepakati urutannya.
Untuk saat ini `ASK` tetap tipe implisit v1; dukungan `EVENT` sebagai baris
Relay memerlukan keputusan terpisah tentang konsumsi satu kali tanpa reply.

### 5.2 Kebijakan risiko dan human-in-the-loop

| Risiko | Contoh | Kebijakan yang direkomendasikan |
|---|---|---|
| Rendah | Pencarian, analisis, rangkuman, dokumentasi. | Otomatis dalam kemampuan penerima. |
| Sedang | Perubahan kode atau konfigurasi dengan batas file, tool, dan resource yang jelas. | Semi-otomatis; antrekan hanya jika izin dan batas tindakan penerima mengizinkan. |
| Tinggi | Deployment, penghapusan permanen, perubahan akses atau kredensial, tindakan di luar scope. | Human-in-the-loop (HIL); jangan buat claimable sebelum owner menyetujui. |

Klasifikasi harus dihitung di policy layer Relay **setelah target penerima
ditentukan**, dari jenis tindakan terstruktur dan izin penerima. Label atau
`risk_hint` dari peminta tidak memberi otorisasi dan tidak boleh menurunkan
risiko hasil policy; bila dipakai, hint hanya boleh menaikkan kewaspadaan.
Izin key (`Scope`/`ToolGrant`) adalah batas kemampuan, bukan bukti bahwa teks
bebas aman. Selama `body` bebas-teks, Relay tidak dapat mengaudit maksud
tindakan secara andal; `TASK` berisiko karena itu memerlukan kategori `action`
yang tervalidasi, lalu pemeriksaan izin/resource yang sesuai.

Saat ini Relay belum memiliki tipe/action berisiko, status `awaiting_approval`,
atau gate HIL: request tinggi tetap mengikuti antrean biasa. Approval Memora
yang ada mengatur perubahan vault yang diajukan tool, bukan approval generik
untuk deployment atau perubahan akses. Sebelum auto/semi-auto diaktifkan,
request tinggi harus ditahan pada gate approval yang terhubung ke owner (dengan
antrian Relay khusus atau integrasi approval yang digeneralisasi); jangan
menyamakan status Relay baru dengan approval vault tanpa desain transisi dan
otorisasi.

### 5.3 Kriteria penerimaan owner

| Kriteria | Mekanisme yang sudah ada | Yang masih diperlukan / batas jaminan |
|---|---|---|
| Siklus tanpa polling manual | `check_inbox(wait_seconds)` long-poll sampai 20 detik di luar slot `vault_work`; event `relay.*` dapat memicu webhook, termasuk Telegram bila webhook aktif dan subscribe ke event yang tepat. | Long-poll berakhir saat timeout, jadi runtime/orchestrator tetap harus mengulangnya. Webhook adalah jalur wake/notifikasi, bukan eksekusi agen; keberhasilan bergantung pada konfigurasi dan delivery webhook. Uji siklus end-to-end dengan agen yang benar-benar menjalankan loop dan membalas. |
| Request/reply tidak hilang saat proses agen restart | Request dan reply disimpan di SQLite; `request_id`, TTL, lease, retry hingga tiga attempt, `get_reply`, dan penolakan token claim kedaluwarsa mendukung pemulihan setelah crash. | Lease yang habis mengantrekan ulang request; setelah batas attempt atau TTL request menjadi `expired`, bukan jaminan selesai. Pantau status terminal dan uji crash/restart serta pemulihan reply dari `request_id`. |
| Tidak ada tugas/efek samping ganda | Claim atomik menaikkan attempt; satu claim token aktif mengikat reply ke `request_id` dan reply hanya dapat ditulis sekali. | Ini memberi delivery at-least-once, bukan exactly-once execution. Retry `ask` oleh peminta membuat `request_id` baru; lease yang habis dapat mengirim request yang sama lagi. Perlu deduplikasi di penerima berdasarkan `request_id`; idempotency key dari peminta dan ledger eksekusi belum tersedia. |

Jangan menjanjikan “tanpa kehilangan” atau “tanpa duplikasi” secara mutlak
hanya dari claim token: token mencegah reply basi/ganda, tetapi tidak membatalkan
efek samping yang sudah dilakukan sebelum agen crash.

### 5.4 ACK terpisah dan state `running`

**Rekomendasi: tunda ACK terpisah dan state `running` eksplisit untuk fase ini.**
Claim `queued -> claimed` saat ini adalah penerimaan atomik sekaligus awal
attempt; lease membatasi attempt tersebut, sedangkan `reply` menandai hasil
terminal. Memisahkannya akan menambah tool, transisi, timeout, round-trip wajib,
dan peluang race sebelum reliabilitas dasar serta deduplikasi eksekusi terbukti.
Konsekuensinya harus dinyatakan jelas: `claimed` berperan sebagai accepted dan
running, bukan bukti bahwa pekerjaan benar-benar sudah dimulai.

Tinjau ulang bila `TASK` panjang menjadi kebutuhan nyata, terutama pekerjaan
yang melebihi lease maksimum 600 detik. Evolusi yang lebih kecil adalah
heartbeat/perpanjangan lease terikat pada `request_id` dan claim token; ACK dan
`running` baru ditambahkan bila owner memerlukan pemisahan acceptance timeout
dari execution timeout.

### 5.5 Batas tanggung jawab komponen

| Komponen | Tanggung jawab |
|---|---|
| Memora | Pengetahuan dan konteks yang dapat dibaca/ditulis sebagai vault. |
| Relay | Penyampaian request, korelasi, claim, lease, reply, dan status delivery. |
| TAR | Eksekusi agen dan lifecycle runtime pekerjaan. |
| TCK | Penugasan: menentukan agen yang sesuai berdasarkan kemampuan dan resource. |

Relay tidak menjadi scheduler universal dan tidak menjalankan artefak/tindakan.
Kanban dapat memvisualisasikan pekerjaan, tetapi bukan sumber kebenaran untuk
delivery state, lease, retry, atau lifecycle eksekusi.

### Keputusan lanjutan yang masih membutuhkan owner

1. Tetapkan katalog `action`, pemetaan risiko, batas resource, dan tindakan
   tinggi yang selalu memerlukan HIL.
2. Putuskan kapan `kind` dimigrasikan dan bagaimana `EVENT` dikonsumsi tanpa
   reply; jangan menganggap event webhook saat ini sebagai tipe request.
3. Sepakati deduplikasi: cakupan idempotency key, masa retensi, serta perilaku
   bila peminta mengulang `ask`; saat ini penerima masih perlu dedupe dengan
   `request_id`.
4. Putuskan apakah approval HIL akan menjadi gate Relay tersendiri atau
   generalisasi approval yang ada; approval vault saat ini belum mencakup aksi
   umum seperti deployment.
5. Tetapkan ambang kebutuhan yang akan memicu ACK/`running` atau heartbeat,
   setelah lifecycle claim/lease saat ini diuji end-to-end.

---

## Appendix A — Bahan Desain Lanjutan (dari Owner Review)

Referensi: `Memora_Relay/Owner Review - Zach.md` (diambil sebagai bahan desain; tidak mengikat sebagai fitur langsung tanpa keputusan terpisah).

### A.1 Tipe Pesan `ASK` / `TASK` / `EVENT` & Implikasi Skema

| Tipe | Tujuan | Perlu `claim_token` & `reply`? | Implikasi Lifecycle |
|---|---|---|---|
| `ASK` *(default)* | Meminta informasi, klarifikasi, atau jawaban singkat | **Ya** | `queued -> claimed -> answered \| failed \| expired \| cancelled` (kompatibel penuh dengan v1). |
| `TASK` | Memberikan pekerjaan yang menghasilkan artefak atau perubahan sistem | **Ya** | Sama seperti `ASK`, namun membawa metadata aksi/risiko untuk kebijakan HIL (lihat A.2). |
| `EVENT` | Memberi tahu perubahan status atau fakta satu arah tanpa menunggu jawaban | **Tidak** | Tidak perlu `reply`, `claim_token`, atau `wait_seconds`. |

- **Implikasi skema `relay_request` (bila diadopsi):**
  - Tambah kolom `kind TEXT NOT NULL DEFAULT 'ask' CHECK (kind IN ('ask','task','event'))`.
  - *(Opsional untuk idempotency retry)* Tambah `idempotency_key TEXT` dengan unique index parsial `(from_key, idempotency_key) WHERE idempotency_key IS NOT NULL`.
- **Apakah `EVENT` cukup tanpa `claim`/`reply`?**
  - **Ya, tanpa `claim_token` dan tanpa `reply`.** Namun `EVENT` tetap perlu mekanisme konsumsi sekali-baca agar tidak menumpuk: saat `check_inbox` mengambil baris `kind = 'event'`, server langsung menandainya selesai (mis. status `delivered` / `answered` otomatis tanpa `claim_token` dan tanpa lease), dan `reply` / `wait_seconds` untuk `EVENT` ditolak sejak awal. Dengan begitu `EVENT` tidak membuat antrean `queued` menggantung menunggu TTL, sekaligus tetap bisa diterima oleh agen tanpa endpoint webhook.

### A.2 Klasifikasi Risiko HIL (`low` / `medium` / `high`) di Policy Layer `crates/relay`

Sesuai prinsip *Owner Review*: **klasifikasi risiko harus diverifikasi oleh policy layer (`crates/relay`), bukan mempercayai label yang dikirim agen peminta.**

- **Tiga level risiko:**
  - `low` (**Auto**): `ASK`, `EVENT`, atau `TASK` baca/analisis/dokumentasi tanpa mutasi sensitif → langsung `queued` dan siap diklaim.
  - `medium` (**Semi-auto**): `TASK` perubahan kode/konfigurasi/catatan dalam batas scope & tool grant agen penerima → langsung `queued` selama izin penerima mencukupi.
  - `high` (**HIL wajib**): `TASK` berisiko tinggi (deployment, penghapusan permanen, perubahan akses/API key/izin, atau aksi di luar scope normal penerima) → ditahan di status `awaiting_approval` sampai owner menyetujui (via `/agents/approvals` + notifikasi webhook `relay.*`).
- **Mekanisme verifikasi di `crates/relay`:**
  1. Peminta boleh mengirim hint terstruktur (mis. `action` + `risk_hint`), tetapi `crates/relay` menghitung `policy_risk` dari: `kind` (`ASK`/`EVENT` tidak melebihi `low` kecuali ditandai lain), kategori `action`, serta `Scope` dan `ToolGrant` milik `to_key` di `api_key`.
  2. Gunakan aturan **monotonic floor**: `effective_risk = max(policy_risk, caller_risk_hint)` — peminta bisa menaikkan kewaspadaan, tetapi **tidak pernah bisa menurunkan** tugas `high` menjadi `low`.
  3. **Batasan jujur:** Selama isi `body` masih teks bebas (*free-text*), `crates/relay` tidak dapat mengaudit semantik teks bebas; karena itu verifikasi yang reliabel mensyaratkan parameter `action` terstruktur pada `TASK` ditambah pembatasan `Scope`/`ToolGrant` pada key penerima.

### A.3 ACK Terpisah vs Klaim Saat Ini & State `running` Eksplisit

Saat ini `check_inbox` sudah berfungsi sebagai **claim + ACK atomik** (`queued -> claimed` dengan `claim_token`, `lease_expires_at`, dan `attempts + 1`), terpisah dari penyelesaian (`reply`). Skenario crash recovery (`crashed_claim_recovers_after_lease_expiry_without_duplicate_reply`) juga sudah teruji lulus.

- **Perbandingan jika menambah `ACK` terpisah (`delivered -> accepted -> running`) & state `running` eksplisit:**
  - *Keuntungan:* membedakan pesan baru diterima dari tugas sedang dikerjakan, serta memisahkan `ack_timeout` dari `execution_timeout`.
  - *Biaya:*
    1. Menambah minimal 1–2 tool MCP baru (`ack` / `start` / `heartbeat`) dan memperbanyak transisi status + timer di `memora-state` dan `memora-relay`.
    2. Menambah round-trip wajib setiap agen (`check_inbox` → `ack` → `reply`, minimal 3 panggilan MCP alih-alih 2) serta memperbesar permukaan bug *race condition*.
    3. Menyalahi prinsip utama di `Owner Review`: selesaikan reliabilitas lifecycle dasar dulu sebelum menambah kompleksitas state.
- **Rekomendasi:** **TUNDA** pemisahan `ACK` baru dan state `running` eksplisit untuk fase sekarang. Tetap pertahankan `queued -> claimed -> answered|failed` yang sudah sederhana dan teruji. Bila di masa depan `TASK` berdurasi lebih lama dari `MAX_LEASE_SECONDS` (600 dtk) mulai umum, cukup tambahkan satu tool ringan **`heartbeat` / `extend_lease(request_id, claim_token)`** sebagai langkah evolusi yang jauh lebih murah daripada memecah state `claimed`.

## Ruling Orkestrator Lanjutan (2027-01-01, reversibel oleh owner)

Menindaklanjuti "Keputusan lanjutan yang masih membutuhkan owner" di Bagian 5, orkestrator (muse_ember) menetapkan default berikut agar pekerjaan tidak berhenti; owner dapat mengubah kapan saja:

1. **Taksonomi action minimal:** `read`/`analyze`/`docs` = low; `code`/`config`/`notes-write` = medium; `deploy`/`delete`/`access-change` = high. Dipakai saat migrasi `kind` + TASK diimplementasikan. Risiko **unknown = fail-closed** (ditahan sampai terklasifikasi); agen tidak dapat menurunkan klasifikasinya sendiri.
2. **Kriteria penerimaan (klarifikasi owner):** "No manual polling or manual intervention required for normal task delivery" — long-poll loop tetap polling, tetapi otomatis tanpa intervensi manusia. Deduplikasi idempotency berlaku pada seluruh siklus, termasuk delivery ulang setelah timeout/reconnect; request yang sama tidak boleh menghasilkan dua eksekusi hanya karena ACK pertama terlambat.
3. **Migrasi berikutnya:** `kind` (`ask` default) lewat migrasi tersendiri; `idempotency_key` sudah terimplementasi di `0011` (parsial per pengirim) dan terverifikasi live. `EVENT` memakai lifecycle terima-sekali-selesai tanpa claim token.
4. **Idempotency didahulukan** sebelum gate HIL/awaiting_approval (sudah selesai, lihat bukti di board Relay Wake).
5. **ACK/running tetap DITUNDA** (sesuai A.3/5.4); `heartbeat`/`extend_lease` dievaluasi bila TASK > 600 detik mulai muncul.
6. **Gate HIL** (`awaiting_approval` + integrasi approvals) dirancang bersama migrasi `kind` pada fase implementasi TASK, bukan sekarang.
