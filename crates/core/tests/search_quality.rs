//! What people type, and the note they mean: a small vault in two languages with boards, long
//! notes, notes that share a name and words that stand everywhere. A change to the search has to
//! keep all of these.

use memora_core::MemoryStore;

const VAULT: &[(&str, &str)] = &[
    ("Rumah/Listrik.md", "# Listrik\n\nSudah bayar tagihan bulan ini. Token cadangan ada di laci.\n"),
    ("Rumah/Index.md", "# Rumah\n\nSemua catatan tentang rumah.\n\n- [[Listrik]]\n- [[Kebun]]\n"),
    ("Rumah/Kebun.md", "# Kebun\n\n## Jadwal menyiram\n\nPagi dan sore, kecuali kalau hujan.\n\n## Pupuk\n\nSebulan sekali.\n"),
    ("Rumah/Belanja.md", "---\nkanban-plugin: board\n---\n\n## Harus dibeli\n\n- [ ] Susu kedelai untuk Ibu\n- [ ] Lampu teras\n- [ ] Sabun cuci piring\n\n## Sudah\n\n- [x] Beras lima kilo\n"),
    ("Kantor/Index.md", "# Kantor\n\nSemua catatan tentang kantor.\n"),
    ("Kantor/Rapat_mingguan.md", "# Rapat mingguan\n\nYang hadir: Ann, Budi. Bahas anggaran dan jadwal rilis.\n"),
    ("Kantor/Anggaran.md", "---\ntags: [uang, kantor]\n---\n\n# Anggaran 2027\n\nBiaya server naik, biaya iklan turun.\n"),
    ("Kantor/Proyek.md", "---\nkanban-plugin: board\n---\n\n## Backlog\n\n- [ ] Halaman pembayaran\n- [ ] Notifikasi lewat webhook\n\n## Dikerjakan\n\n- [ ] Perbaiki penyimpanan gambar\n\n## Selesai\n\n- [x] Login dengan sidik jari\n"),
    ("Kantor/Kontrak.md", "# Kontrak kerja sama\n\nBerlaku sampai Maret. Perpanjangan dibicarakan sebulan sebelumnya.\n"),
    ("Server/Backup.md", "# Backup\n\n## How to restore\n\nStop the server, then put the files back. The backup is checked first.\n"),
    ("Server/Nginx.md", "# Reverse proxy\n\nTimeouts for the web socket are set to an hour.\n"),
    ("Server/Certificates.md", "# Certificates\n\nRenewed every ninety days by a timer.\n"),
    ("Server/Index.md", "# Home server\n\nEverything about the machine in the closet.\n"),
    ("Recipes/Pancakes.md", "# Pancakes\n\nFlour, eggs, oat milk. Rest the batter for an hour.\n"),
    ("Recipes/Nasi goreng.md", "# Nasi goreng\n\nResep dari Ibu: bawang, kecap, telur.\n"),
    ("Recipes/Crème brûlée.md", "# Crème brûlée\n\nCream, sugar, patience.\n"),
    ("Travel/Packing list.md", "# Packing list for the coast\n\nSun cream, towels, the charger.\n"),
    ("Travel/Japan.md", "# Trip to Japan\n\n## Trains\n\nBuy the rail pass before leaving.\n\n## Food\n\nRamen in every town.\n"),
    ("Health/Dentist.md", "# Dentist\n\nNext appointment in June, bring the insurance card.\n"),
    ("Health/Obat.md", "# Obat\n\nVitamin D setiap pagi. Obat batuk di lemari.\n"),
    ("Reading/Deep_work.md", "---\ntitle: Deep Work, notes on focus\n---\n\nShut the door. Plan the day in blocks.\n"),
    ("Reading/Atomic habits.md", "# Atomic habits\n\nSmall changes add up. Make it easy.\n"),
    ("Journal/2026-12-20.md", "Hari yang panjang. Akhirnya jalan pagi lagi, lalu kerja sampai sore.\n"),
    ("Journal/2026-12-21.md", "Menulis pengumuman rilis. Malamnya makan nasi goreng.\n"),
    ("Ideas/Startup.md", "# Startup ideas\n\nAn app that reminds people to water their plants.\n"),
    ("Ideas/Kado.md", "# Kado ulang tahun\n\nUntuk Ann: buku atau tanaman kecil.\n"),
    ("People/Budi.md", "# Budi\n\nNomor teleponnya berubah. Suka kopi tanpa gula.\n"),
    ("Server/Log.md", LOG),
    ("People/Ann.md", "# Ann\n\nBirthday on the third of May. Allergic to nuts.\n"),
];

/// Everything was mentioned here once: a log answers few questions.
const LOG: &str = "# Log\n\nSetup of the machine, keamanan and jaringan. Moved the backup, then restore was tried. \
Webhook ke telegram dicoba, bot token lama. Resep, anggaran, kontrak, listrik dan kebun disebut di sini. \
Dentist, insurance, vitamin and the rail pass too. Notifikasi dan penyimpanan gambar sudah dibahas. \
Lampu, beras, sabun, rapat, rilis, jadwal, siram, tanaman, tagihan, bayar, cadangan, sertifikat, socket.\n\n\
Day one. Day two. Day three. Nothing happened, and that was fine. The fan was loud again. The disk was \
fine. The fan was cleaned. Nothing happened. Day four. Day five. The fan is quiet. The disk is fine.\n";

/// (typed, the note that is meant)
const ASKED: &[(&str, &str)] = &[
    // names and titles
    ("listrik", "Rumah/Listrik.md"),
    ("home server", "Server/Index.md"),
    ("notes on focus", "Reading/Deep_work.md"),
    ("deep work", "Reading/Deep_work.md"),
    ("rapat mingguan", "Kantor/Rapat_mingguan.md"),
    ("recipes pancakes", "Recipes/Pancakes.md"),
    ("kebun rumah", "Rumah/Kebun.md"),
    ("trip japan", "Travel/Japan.md"),
    ("packing", "Travel/Packing list.md"),
    // slips
    ("listirk", "Rumah/Listrik.md"),
    ("pancaeks", "Recipes/Pancakes.md"),
    ("certifcates", "Server/Certificates.md"),
    ("anggran 2027", "Kantor/Anggaran.md"),
    ("dentits", "Health/Dentist.md"),
    ("resep nasi gorneg", "Recipes/Nasi goreng.md"),
    // still typing, and wrong
    ("lisrt", "Rumah/Listrik.md"),
    ("dnetis", "Health/Dentist.md"),
    ("pancka", "Recipes/Pancakes.md"),
    // accents left out
    ("creme brulee", "Recipes/Crème brûlée.md"),
    // boards: lanes, cards, and what they are called
    ("susu kedelai", "Rumah/Belanja.md"),
    ("harus dibeli", "Rumah/Belanja.md"),
    ("lampu teras", "Rumah/Belanja.md"),
    ("notifikasi webhook", "Kantor/Proyek.md"),
    ("web hook", "Kantor/Proyek.md"),
    ("sidik jari", "Kantor/Proyek.md"),
    ("backlog", "Kantor/Proyek.md"),
    // headings
    ("jadwal menyiram", "Rumah/Kebun.md"),
    ("how to restore", "Server/Backup.md"),
    ("pupuk", "Rumah/Kebun.md"),
    // other forms of a word
    ("menyimpan gambar", "Kantor/Proyek.md"),
    ("simpan gambar", "Kantor/Proyek.md"),
    ("restoring", "Server/Backup.md"),
    ("certificate renewal", "Server/Certificates.md"),
    ("habit", "Reading/Atomic habits.md"),
    ("penganggaran", "Kantor/Anggaran.md"),
    ("perpanjang kontrak", "Kantor/Kontrak.md"),
    ("siram kebun", "Rumah/Kebun.md"),
    // one word as two, two as one
    ("websocket timeout", "Server/Nginx.md"),
    ("back up", "Server/Backup.md"),
    // plain questions
    ("kapan harus siram tanaman di kebun", "Rumah/Kebun.md"),
    ("how do i restore the backup", "Server/Backup.md"),
    ("apa yang ibu suruh beli", "Rumah/Belanja.md"),
    ("sampai kapan kontrak berlaku", "Kantor/Kontrak.md"),
    ("what is ann allergic to", "People/Ann.md"),
    ("when is the dentist appointment", "Health/Dentist.md"),
    ("tagihan listrik sudah dibayar belum", "Rumah/Listrik.md"),
    ("nomor telepon budi", "People/Budi.md"),
    ("where do i buy the rail pass", "Travel/Japan.md"),
    ("gimana cara menjadwalkan siram kebun", "Rumah/Kebun.md"),
    ("restore backup server", "Server/Backup.md"),
    ("log", "Server/Log.md"),
    // text, tags, folders
    ("bayar tagihan", "Rumah/Listrik.md"),
    ("vitamin", "Health/Obat.md"),
    ("oat milk", "Recipes/Pancakes.md"),
    ("#uang", "Kantor/Anggaran.md"),
    ("index in:kantor", "Kantor/Index.md"),
];

#[test]
fn people_find_what_they_mean() {
    let dir = std::env::temp_dir().join(format!("memora-quality-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (path, text) in VAULT {
        let file = dir.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    let store = MemoryStore::new(&dir);
    let mut wrong = Vec::new();
    for (typed, meant) in ASKED {
        let hits = store.search(typed, 5);
        if hits.first().map(|h| h.path.as_str()) != Some(meant) {
            let got: Vec<String> = hits
                .iter()
                .map(|h| format!("{} [{}]", h.path, h.matched))
                .collect();
            wrong.push(format!("{typed:?} means {meant}, got {got:?}"));
        }
    }
    // The other tools that search take a word the same way.
    let tagged = |t: &str| store.search_by_tag_impl(t, 5).unwrap().len();
    assert_eq!(
        (tagged("uang"), tagged("unag"), tagged("sepeda")),
        (1, 1, 0)
    );
    let query = |t: &str| store.query_memory_impl(None, Some(t), None, None, None, 5);
    assert_eq!((query("kantro").len(), query("sepeda").len()), (1, 0));
    // What is not there is not made up.
    for typed in ["quantum chromodynamics", "zzzzzz", "xylophone lessons"] {
        let hits = store.search(typed, 5);
        if !hits.is_empty() {
            wrong.push(format!("{typed:?} is not there, got {:?}", hits[0].path));
        }
    }
    std::fs::remove_dir_all(&dir).ok();
    assert!(
        wrong.is_empty(),
        "{} wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Two thousand notes, searched as somebody types: no letter may wait.
#[test]
fn a_large_vault_answers_at_once() {
    let dir = std::env::temp_dir().join(format!("memora-large-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let some = [
        "harbor", "ledger", "meadow", "signal", "copper", "winter", "garden", "planet",
    ];
    for i in 0..2000usize {
        let file = dir.join(format!("F{}/note {i}.md", i % 40));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let text: String = (0..120)
            .map(|k| format!("{}{} ", some[(i * 7 + k * 3) % 8], (i * k) % 997))
            .collect();
        std::fs::write(file, format!("# Note {i}\n\n{text}\n")).unwrap();
    }
    let store = MemoryStore::new(&dir);
    store.search("harbor", 5);
    let began = std::time::Instant::now();
    for q in [
        "wintre",
        "gardne planet",
        "the ledger of the harbor",
        "coper",
    ] {
        store.search(q, 12);
    }
    let took = began.elapsed().as_millis() / 4;
    std::fs::remove_dir_all(&dir).ok();
    eprintln!("a search took {took} ms");
    assert!(took < 1500, "{took} ms");
}
