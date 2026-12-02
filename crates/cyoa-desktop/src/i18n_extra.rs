//! Hand-maintained English -> Indonesian pairs for Rust-only GUI text.
//! Looked up by `crate::i18n::tr`/`trd`; these win over the generated table.

pub const EN_ID_EXTRA: &[(&str, &str)] = &[
    // AI Assist
    (
        "Custom provider requires a base URL.",
        "Provider custom butuh base URL.",
    ),
    (
        "Max AI calls per download",
        "Maks panggilan AI per download",
    ),
    ("Max HTML characters", "Maks karakter HTML"),
    ("Max JS characters", "Maks karakter JS"),
    (
        "Temperature must be a number (or blank).",
        "Temperature harus angka (atau kosong).",
    ),
    (
        "Temperature must be between 0 and 2.",
        "Temperature harus antara 0 dan 2.",
    ),
    ("AI mode is off.", "Mode AI mati."),
    ("No API key available.", "Tidak ada API key."),
    ("Testing provider connection…", "Menguji koneksi provider…"),
    (
        "Provider test failed. Check key, model, endpoint, and network.",
        "Tes provider gagal. Periksa key, model, endpoint, dan jaringan.",
    ),
    (
        "Optional recovery provider, model, mode, credentials, and endpoints.",
        "Provider, model, mode, kredensial, dan endpoint pemulihan opsional.",
    ),
    (
        "Service that handles AI requests.",
        "Layanan yang menangani permintaan AI.",
    ),
    ("Provider model identifier.", "ID model dari provider."),
    ("AI mode", "Mode AI"),
    (
        "Controls when AI recovery may run.",
        "Mengatur kapan pemulihan AI boleh berjalan.",
    ),
    ("Key storage", "Penyimpanan key"),
    (
        "Keyring is safest; session is temporary.",
        "Keyring paling aman; session hanya sementara.",
    ),
    (
        "Provider credential; Ollama does not need one.",
        "Kredensial provider; Ollama tidak butuh.",
    ),
    ("Ollama uses local API", "Ollama memakai API lokal"),
    (
        "Address of the local Ollama server.",
        "Alamat server Ollama lokal.",
    ),
    (
        "OpenAI-compatible custom endpoint.",
        "Endpoint custom yang kompatibel OpenAI.",
    ),
    ("Max calls", "Maks panggilan"),
    (
        "AI calls allowed per download (0–50).",
        "Jumlah panggilan AI per download (0–50).",
    ),
    ("Max HTML chars", "Maks karakter HTML"),
    (
        "HTML sent to the model (1000–50000).",
        "HTML yang dikirim ke model (1000–50000).",
    ),
    ("Max JS chars", "Maks karakter JS"),
    (
        "JavaScript sent to the model (1000–50000).",
        "JavaScript yang dikirim ke model (1000–50000).",
    ),
    (
        "0–2; blank uses the provider default.",
        "0–2; kosong = bawaan provider.",
    ),
    (
        "Configure and save here—no additional Settings window is opened.",
        "Atur dan simpan di sini—tidak membuka jendela Pengaturan lain.",
    ),
    ("Clear key", "Hapus key"),
    ("AI provider test", "Tes provider AI"),
    ("System (default)", "Sistem (bawaan)"),
    ("Custom…", "Custom…"),
    // Main window
    ("Enter a project URL.", "Masukkan URL project."),
    (
        "URL must start with http:// or https://",
        "URL harus diawali http:// atau https://",
    ),
    ("System", "Sistem"),
    (
        "download failed (job did not finish)",
        "download gagal (job tidak selesai)",
    ),
    (
        "Queue is empty — add a URL first.",
        "Antrean kosong — tambahkan URL dulu.",
    ),
    (
        "CYOA Manager: library.sqlite3 not found; registration skipped.",
        "CYOA Manager: library.sqlite3 tidak ditemukan; pendaftaran dilewati.",
    ),
    (
        "download worker unavailable or queue full",
        "worker download tidak tersedia atau antrean penuh",
    ),
    ("Batch list", "Daftar batch"),
    (
        "No valid URLs found in batch file.",
        "Tidak ada URL valid di file batch.",
    ),
    (
        "[Server] Serve preview is disabled in Settings — not starting the server.",
        "[Server] Serve preview dimatikan di Pengaturan — server tidak dijalankan.",
    ),
    ("[Server] Preview stopped.", "[Server] Preview dihentikan."),
    ("Off", "Mati"),
    ("Custom DNS:", "DNS custom:"),
    ("Fonts", "Font"),
    ("Font Analysis", "Analisis Font"),
    ("YT Audio", "Audio YT"),
    ("▶ Continue", "▶ Lanjutkan"),
    (
        "[Pause] Download paused by user",
        "[Pause] Download dijeda oleh pengguna",
    ),
    ("[Pause] Download continued", "[Pause] Download dilanjutkan"),
    ("■ Stop Serve", "■ Hentikan Serve"),
    ("⚡ Start Serve", "⚡ Mulai Serve"),
    (
        "Serve the last website folder on 127.0.0.1 and open it",
        "Jalankan folder website terakhir di 127.0.0.1 lalu buka",
    ),
    (
        "Choose a downloaded website folder to serve on 127.0.0.1",
        "Pilih folder website hasil download untuk dijalankan di 127.0.0.1",
    ),
    ("Hide Details", "Sembunyikan Detail"),
    ("Show Details", "Tampilkan Detail"),
    ("Copy Error", "Salin Error"),
    ("Export List", "Ekspor List"),
    (
        "Queue is empty. Add at least one URL before exporting.",
        "Antrean kosong. Tambahkan minimal satu URL sebelum ekspor.",
    ),
    ("CSV list", "Daftar CSV"),
    ("Text list", "Daftar teks"),
    ("All files", "Semua file"),
    ("Export Complete", "Ekspor Selesai"),
    ("Export Failed", "Ekspor Gagal"),
    (
        "Retry Assets: reading the website report and manifest...",
        "Retry Assets: membaca report dan manifest website...",
    ),
    ("No failed items found.", "Tidak ada item gagal."),
    (
        "No failed_assets.txt, archive_manifest.json or failed job found in the output folder.",
        "Tidak ditemukan failed_assets.txt, archive_manifest.json, atau job gagal di folder output.",
    ),
    ("Retry Failed Images", "Ulang Gambar Gagal"),
    (
        "No failed image URLs found in failed_images.txt",
        "Tidak ada URL gambar gagal di failed_images.txt",
    ),
    (
        "Please wait for the current download to finish.",
        "Tunggu download yang sedang berjalan selesai.",
    ),
    (
        "[Retry Images] No images were successfully downloaded.",
        "[Retry Images] Tidak ada gambar yang berhasil diunduh.",
    ),
    (
        "No skipped_youtube_audio.txt found.",
        "skipped_youtube_audio.txt tidak ditemukan.",
    ),
    (
        "No YouTube URLs to retry.",
        "Tidak ada URL YouTube untuk diulang.",
    ),
    ("Cancelled", "Dibatalkan"),
    (
        "No results yet. Run a download first.",
        "Belum ada hasil. Jalankan download dulu.",
    ),
    // CYOA Manager
    ("DB found.", "DB ditemukan."),
    (
        "DB not found. Select library.sqlite3 or install/open CYOA Manager once.",
        "DB tidak ditemukan. Pilih library.sqlite3 atau pasang/buka CYOA Manager sekali.",
    ),
    (
        "Import, export, auto-add, library path, and manual project registration.",
        "Impor, ekspor, auto-add, lokasi library, dan pendaftaran project manual.",
    ),
    (
        "Auto-add successful downloads",
        "Otomatis tambahkan download yang berhasil",
    ),
    (
        "When enabled, successful project.json outputs are registered into CYOA Manager.",
        "Jika aktif, output project.json yang berhasil didaftarkan ke CYOA Manager.",
    ),
    ("Browse", "Telusuri"),
    (
        "Select or auto-detect library.sqlite3",
        "Pilih atau deteksi otomatis library.sqlite3",
    ),
    ("LIBRARY ACTIONS", "AKSI LIBRARY"),
    ("Browse CYOA Manager", "Telusuri CYOA Manager"),
    (
        "Queue URLs or Serve local projects from the Manager library.",
        "Antrekan URL atau Serve project lokal dari library Manager.",
    ),
    ("Export to CYOA Manager", "Ekspor ke CYOA Manager"),
    (
        "Export finished downloads or selected project.json files to the library.",
        "Ekspor download selesai atau file project.json terpilih ke library.",
    ),
    ("Add project.json", "Tambah project.json"),
    (
        "Register one local project.json/project.txt manually.",
        "Daftarkan satu project.json/project.txt lokal secara manual.",
    ),
    ("Add current session", "Tambah sesi ini"),
    (
        "Register successful downloads from the latest run.",
        "Daftarkan download berhasil dari run terakhir.",
    ),
    (
        "Scan folder for project.json",
        "Pindai folder untuk project.json",
    ),
    (
        "Recursively find project.json/project.txt and register them.",
        "Cari project.json/project.txt di semua subfolder lalu daftarkan.",
    ),
    ("Auto-add enabled.", "Auto-add aktif."),
    ("Auto-add disabled.", "Auto-add mati."),
    ("Select library.sqlite3", "Pilih library.sqlite3"),
    ("DB path saved.", "Lokasi DB disimpan."),
    (
        "DB path saved, but file was not found.",
        "Lokasi DB disimpan, tapi file tidak ditemukan.",
    ),
    ("Select project JSON or ZIP", "Pilih project JSON atau ZIP"),
    ("Library DB not found.", "DB library tidak ditemukan."),
    ("Project added.", "Project ditambahkan."),
    ("Add failed.", "Gagal menambahkan."),
    ("Library DB is invalid.", "DB library tidak valid."),
    (
        "Select folder containing project.json",
        "Pilih folder berisi project.json",
    ),
    (
        "Select project.json/project.txt files",
        "Pilih file project.json/project.txt",
    ),
    ("Project files", "File project"),
    (
        "Add finished downloads to the CYOA Manager library.",
        "Tambahkan download selesai ke library CYOA Manager.",
    ),
    ("Loading…", "Memuat…"),
    (
        "Could not start the library reader.",
        "Pembaca library tidak bisa dijalankan.",
    ),
    ("Library could not be read.", "Library tidak bisa dibaca."),
    (
        "Preparing the local viewer failed.",
        "Gagal menyiapkan viewer lokal.",
    ),
    (
        "Select exactly one project for Serve.",
        "Pilih tepat satu project untuk Serve.",
    ),
    (
        "This project has no local file.",
        "Project ini tidak punya file lokal.",
    ),
    ("Preparing local viewer…", "Menyiapkan viewer lokal…"),
    ("Search name, URL or file…", "Cari nama, URL, atau file…"),
    (
        "Library not found or empty.",
        "Library tidak ditemukan atau kosong.",
    ),
    ("No URL or local file", "Tidak ada URL atau file lokal"),
    ("Select All Matches", "Pilih Semua Hasil"),
    ("Queue URLs", "Antrekan URL"),
    (
        "Select projects with URLs.",
        "Pilih project yang punya URL.",
    ),
    ("Serve Local", "Serve Lokal"),
    (
        "Enable Serve in settings first.",
        "Aktifkan Serve di pengaturan dulu.",
    ),
    (
        "Add finished downloads to CYOA Manager",
        "Tambahkan download selesai ke CYOA Manager",
    ),
    (
        "auto-detect library.sqlite3",
        "deteksi otomatis library.sqlite3",
    ),
    // Pre-flight / reports
    ("Probe finished.", "Probe selesai."),
    ("Pre-flight Check", "Cek Pra-download"),
    (
        "Probing URLs before the download starts…",
        "Memeriksa URL sebelum download dimulai…",
    ),
    ("▶ Proceed with Download", "▶ Lanjutkan Download"),
    ("FAILED ASSETS / IMAGES", "ASET / GAMBAR GAGAL"),
    ("Reports Center", "Pusat Laporan"),
    ("📋 Reports Center", "📋 Pusat Laporan"),
    ("CYOA Success", "CYOA Berhasil"),
    ("CYOA Failed", "CYOA Gagal"),
    ("Asset Failed", "Aset Gagal"),
    ("Export CSV", "Ekspor CSV"),
    ("Copy Failed", "Salin yang Gagal"),
    ("No rows in this filter.", "Tidak ada baris di filter ini."),
    ("Exported", "Diekspor"),
    ("Export failed", "Ekspor gagal"),
    // Settings: pages
    (
        "Output, authentication, feature helpers, and archive behavior.",
        "Output, autentikasi, fitur pembantu, dan perilaku arsip.",
    ),
    (
        "DNS transport, proxy routing, and a fail-closed VPN guard.",
        "Transport DNS, rute proxy, dan penjaga VPN fail-closed.",
    ),
    (
        "Configure credentials and network helpers directly on this page.",
        "Atur kredensial dan pembantu jaringan langsung di halaman ini.",
    ),
    ("Offline viewers", "Viewer offline"),
    (
        "Opt-in automation, compatibility recommendations, and local viewer archives.",
        "Otomasi opsional, rekomendasi kompatibilitas, dan arsip viewer lokal.",
    ),
    ("Tools & Maintenance", "Alat & Pemeliharaan"),
    (
        "Manage storage and portable settings without another app window.",
        "Kelola penyimpanan dan pengaturan portabel tanpa jendela lain.",
    ),
    (
        "Download behavior, integrations, and maintenance in one place.",
        "Perilaku download, integrasi, dan pemeliharaan di satu tempat.",
    ),
    (
        "Changes are saved when you press Save or toggle a switch.",
        "Perubahan disimpan saat menekan Simpan atau menggeser sakelar.",
    ),
    ("FIND A SETTING", "CARI PENGATURAN"),
    ("Search settings", "Cari pengaturan"),
    ("?   Open Guide", "?   Buka Panduan"),
    // Settings: archive policy
    ("Max pages (1–5000)", "Maks halaman (1–5000)"),
    (
        "Hard cap for same-origin story routes.",
        "Batas keras rute cerita dalam satu origin.",
    ),
    ("Max depth (0–100)", "Maks kedalaman (0–100)"),
    (
        "Route hops from entry; 0 means entry only.",
        "Lompatan rute dari halaman awal; 0 = halaman awal saja.",
    ),
    ("Runtime pages (1–100)", "Halaman runtime (1–100)"),
    (
        "Maximum pages rendered by the browser engine.",
        "Maks halaman yang dirender browser.",
    ),
    ("Settle time ms (250–15000)", "Waktu tunggu ms (250–15000)"),
    (
        "Wait after load/action for late assets.",
        "Tunggu setelah load/aksi untuk aset yang telat.",
    ),
    ("Scroll steps (1–1000)", "Langkah scroll (1–1000)"),
    (
        "Maximum incremental lazy-load scrolls.",
        "Maks scroll bertahap untuk lazy-load.",
    ),
    ("Max safe clicks (0–100)", "Maks klik aman (0–100)"),
    (
        "Maximum allowlisted clicks per runtime page.",
        "Maks klik yang diizinkan per halaman runtime.",
    ),
    ("No-progress rounds (1–10)", "Ronde tanpa kemajuan (1–10)"),
    (
        "Stop after this many rounds find nothing new.",
        "Berhenti setelah sekian ronde tidak menemukan hal baru.",
    ),
    ("Fast", "Cepat"),
    (
        "Small stories / quick checks: few routes, short waits.",
        "Cerita kecil / cek cepat: sedikit rute, tunggu singkat.",
    ),
    ("Balanced", "Seimbang"),
    (
        "Default caps (recommended for most sites).",
        "Batas bawaan (disarankan untuk kebanyakan situs).",
    ),
    ("Complete offline", "Offline lengkap"),
    (
        "Large or heavily scripted sites: more routes, longer settle and scroll, more safe clicks. Slower.",
        "Situs besar atau penuh script: lebih banyak rute, tunggu dan scroll lebih lama, lebih banyak klik aman. Lebih lambat.",
    ),
    // Settings: feature switches
    ("Deep scan", "Deep scan"),
    (
        "Discover assets from JS/CSS bundles.",
        "Temukan aset dari bundle JS/CSS.",
    ),
    ("Selenium fallback", "Fallback Selenium"),
    (
        "Browser fallback for difficult pages.",
        "Fallback browser untuk halaman sulit.",
    ),
    ("Serve preview", "Serve preview"),
    (
        "Local server for downloaded ICC folders.",
        "Server lokal untuk folder ICC hasil download.",
    ),
    ("Cheat panel", "Panel cheat"),
    (
        "⚙ cheat panel in offline viewers and the Serve preview.",
        "Panel cheat ⚙ di viewer offline dan Serve preview.",
    ),
    ("gallery-dl fallback", "Fallback gallery-dl"),
    (
        "Smart fallback for gallery URLs.",
        "Fallback pintar untuk URL galeri.",
    ),
    ("CYOAP Vue first", "CYOAP Vue dulu"),
    (
        "Probe dist/ CYOAP Vue sites before the standard download.",
        "Cek situs CYOAP Vue dist/ sebelum download standar.",
    ),
    ("itch.io downloader", "Downloader itch.io"),
    ("Optional itch.io backend.", "Backend itch.io opsional."),
    ("Wayback fallback", "Fallback Wayback"),
    (
        "Fetch files the site deleted (404) from the Internet Archive. Slower.",
        "Ambil file yang dihapus situs (404) dari Internet Archive. Lebih lambat.",
    ),
    ("FlareSolverr first", "FlareSolverr dulu"),
    ("Not validated yet.", "Belum divalidasi."),
    ("Light", "Terang"),
    ("Dark", "Gelap"),
    (
        "Token loaded and hidden.",
        "Token dimuat dan disembunyikan.",
    ),
    (
        "Cache operation stopped unexpectedly.",
        "Operasi cache berhenti tiba-tiba.",
    ),
    ("Image cache unavailable", "Cache gambar tidak tersedia"),
    (
        "Could not start cache operation.",
        "Operasi cache tidak bisa dimulai.",
    ),
    (
        "Chooses Folder or ZIP whenever output mode is Auto.",
        "Memilih Folder atau ZIP saat mode output Auto.",
    ),
    ("Currently: ZIP output", "Saat ini: output ZIP"),
    ("Currently: folder output", "Saat ini: output folder"),
    ("Saved: ZIP output", "Tersimpan: output ZIP"),
    ("Saved: folder output", "Tersimpan: output folder"),
    ("Download Features", "Fitur Download"),
    (
        "Optional helpers are applied immediately to the current session.",
        "Fitur pembantu opsional langsung berlaku di sesi ini.",
    ),
    ("Access & Credentials", "Akses & Kredensial"),
    (
        "Optional authentication used by download services.",
        "Autentikasi opsional untuk layanan download.",
    ),
    ("YouTube cookies", "Cookie YouTube"),
    (
        "Used by yt-dlp for login or age-restricted media; the file remains local.",
        "Dipakai yt-dlp untuk login atau media berbatas usia; file tetap lokal.",
    ),
    (
        "Netscape cookies.txt (optional)",
        "cookies.txt Netscape (opsional)",
    ),
    (
        "Required by itch-dl; keyring storage is preferred.",
        "Dibutuhkan itch-dl; sebaiknya disimpan di keyring.",
    ),
    (
        "Mirror linked web builds",
        "Mirror web build yang ditautkan",
    ),
    (
        "itch.io only (skip the CYOA download)",
        "Hanya itch.io (lewati download CYOA)",
    ),
    (
        "For itch.io URLs, run only itch-dl, like --itch-only.",
        "Untuk URL itch.io, jalankan itch-dl saja, seperti --itch-only.",
    ),
    ("Parallel downloads", "Download paralel"),
    ("JavaScript Archive Policy", "Kebijakan Arsip JavaScript"),
    (
        "Auto + Safe is recommended. These are safety caps for dynamic website discovery.",
        "Auto + Safe disarankan. Ini batas aman untuk penelusuran website dinamis.",
    ),
    ("Archive behavior", "Perilaku arsip"),
    ("Strategy", "Strategi"),
    (
        "Auto selects the lightest complete pipeline.",
        "Auto memilih pipeline lengkap yang paling ringan.",
    ),
    ("Safe interaction", "Interaksi aman"),
    (
        "Safe permits guarded scroll/click; Off never clicks.",
        "Safe mengizinkan scroll/klik terjaga; Off tidak pernah klik.",
    ),
    ("Discovery limits", "Batas penelusuran"),
    ("Browser runtime limits", "Batas runtime browser"),
    (
        "Every number is a safety cap, not a download target. Keep the defaults unless a site is incomplete.",
        "Setiap angka adalah batas aman, bukan target download. Biarkan bawaan kecuali situs tidak lengkap.",
    ),
    ("Save archive policy", "Simpan kebijakan arsip"),
    // Settings: Serve
    (
        "Open the browser when Serve starts",
        "Buka browser saat Serve dimulai",
    ),
    (
        "Off: copy the URL from the main window instead.",
        "Mati: salin URL dari jendela utama.",
    ),
    (
        "Inject Serve Tools (⚡ bar + ⚙ cheat panel)",
        "Sisipkan Serve Tools (bar ⚡ + panel cheat ⚙)",
    ),
    (
        "Off: pages are served exactly as downloaded.",
        "Mati: halaman disajikan persis seperti diunduh.",
    ),
    (
        "Start with cleared browser storage",
        "Mulai dengan storage browser kosong",
    ),
    (
        "Opens /__clear_cache__ first so old saves or cached builds don't interfere.",
        "Membuka /__clear_cache__ dulu agar save lama atau build tersimpan tidak mengganggu.",
    ),
    (
        "Serve automatically after a website download",
        "Serve otomatis setelah download website",
    ),
    (
        "Starts the preview as soon as a website folder finishes.",
        "Memulai preview begitu folder website selesai.",
    ),
    (
        "Local preview server on 127.0.0.1 (main window → Start Serve).",
        "Server preview lokal di 127.0.0.1 (jendela utama → Mulai Serve).",
    ),
    (
        "0 picks a random free port each time; set a number to keep the same URL.",
        "0 memilih port acak tiap kali; isi angka agar URL tetap sama.",
    ),
    ("Serve port must be 0–65535.", "Port Serve harus 0–65535."),
    ("0 = random", "0 = acak"),
    (
        "Follows JS/CSS/JSON references to fetch assets the page loads later. Raise the limits for big sites.",
        "Mengikuti referensi JS/CSS/JSON untuk mengambil aset yang dimuat belakangan. Naikkan batas untuk situs besar.",
    ),
    ("Save deep scan limits", "Simpan batas deep scan"),
    (
        "Use whole numbers for deep scan limits.",
        "Gunakan bilangan bulat untuk batas deep scan.",
    ),
    (
        "Use whole numbers for archive limits.",
        "Gunakan bilangan bulat untuk batas arsip.",
    ),
    ("Saved.", "Tersimpan."),
    ("Archive settings saved.", "Pengaturan arsip disimpan."),
    // Settings: network
    (
        "Allow internal network hosts (this session only)",
        "Izinkan host jaringan internal (sesi ini saja)",
    ),
    (
        "⚠ Internal hosts allowed for this session.",
        "⚠ Host internal diizinkan untuk sesi ini.",
    ),
    (
        "HTTP, HTTPS, SOCKS4/5, and SOCKS5h are accepted. SOCKS5h resolves names through the proxy.",
        "HTTP, HTTPS, SOCKS4/5, dan SOCKS5h diterima. SOCKS5h me-resolve nama lewat proxy.",
    ),
    ("Common proxy", "Proxy umum"),
    ("HTTP override", "Override HTTP"),
    ("HTTPS override", "Override HTTPS"),
    ("Bypass hosts / NO_PROXY", "Host bypass / NO_PROXY"),
    (
        "Choose system DNS, plain UDP/TCP, DNS-over-HTTPS (DoH), or DNS-over-TLS (DoT).",
        "Pilih DNS sistem, UDP/TCP biasa, DNS-over-HTTPS (DoH), atau DNS-over-TLS (DoT).",
    ),
    ("Protocol", "Protokol"),
    ("Port (0 = default)", "Port (0 = bawaan)"),
    ("Timeout (seconds)", "Timeout (detik)"),
    ("Fall back to system DNS", "Kembali ke DNS sistem"),
    ("VPN guard", "Penjaga VPN"),
    (
        "System follows the OS route table. Require blocks downloader requests unless a VPN-like interface is active; it never starts or changes a VPN.",
        "System mengikuti tabel rute OS. Require memblokir request downloader kecuali ada interface mirip VPN yang aktif; tidak pernah menyalakan atau mengubah VPN.",
    ),
    ("Policy", "Kebijakan"),
    (
        "Interface name contains (optional)",
        "Nama interface mengandung (opsional)",
    ),
    ("Validate offline", "Validasi offline"),
    ("Save & apply", "Simpan & terapkan"),
    (
        "Saved and applied to new requests.",
        "Disimpan dan berlaku untuk request baru.",
    ),
    (
        "Valid config, but required VPN interface is not active. No external request sent.",
        "Konfigurasi valid, tapi interface VPN yang diwajibkan tidak aktif. Tidak ada request keluar.",
    ),
    // Settings: integrations
    (
        "Mode, executable and config used for gallery URLs.",
        "Mode, program, dan config untuk URL galeri.",
    ),
    ("Executable", "Program"),
    ("gallery-dl (on PATH)", "gallery-dl (di PATH)"),
    ("Default config.json", "config.json bawaan"),
    ("Edit JSON", "Edit JSON"),
    (
        "Used only to refresh expired Discord attachment URLs.",
        "Hanya dipakai untuk memperbarui URL lampiran Discord yang kedaluwarsa.",
    ),
    ("Enter a token first.", "Masukkan token dulu."),
    (
        "Refresh expired Discord attachment URLs",
        "Perbarui URL lampiran Discord yang kedaluwarsa",
    ),
    (
        "Challenge-solving behavior for protected websites.",
        "Cara menyelesaikan challenge di website yang dilindungi.",
    ),
    (
        "Auto selects a solver only when challenged.",
        "Auto memakai solver hanya saat ada challenge.",
    ),
    ("Auto priority", "Prioritas Auto"),
    (
        "Solver attempted first in Auto mode.",
        "Solver yang dicoba pertama di mode Auto.",
    ),
    ("Session", "Sesi"),
    (
        "Controls challenge-cookie reuse.",
        "Mengatur pemakaian ulang cookie challenge.",
    ),
    (
        "Inherit uses the proxy from the main form.",
        "Inherit memakai proxy dari form utama.",
    ),
    ("cloudscraper first", "cloudscraper dulu"),
    (
        "Address of the running FlareSolverr service.",
        "Alamat layanan FlareSolverr yang berjalan.",
    ),
    ("Timeout (s)", "Timeout (dtk)"),
    (
        "Maximum time allowed to solve a challenge.",
        "Waktu maksimal untuk menyelesaikan challenge.",
    ),
    ("Wait after solve (s)", "Tunggu setelah selesai (dtk)"),
    (
        "Extra delay for the solved page to stabilize.",
        "Jeda tambahan agar halaman stabil.",
    ),
    (
        "Cloudflare settings saved.",
        "Pengaturan Cloudflare disimpan.",
    ),
    ("Testing FlareSolverr…", "Menguji FlareSolverr…"),
    ("Clear sessions", "Hapus sesi"),
    ("Clearing sessions…", "Menghapus sesi…"),
    (
        "Enter or save a token first.",
        "Masukkan atau simpan token dulu.",
    ),
    ("Testing…", "Menguji…"),
    // Settings: appearance
    ("Appearance", "Tampilan"),
    (
        "Theme mode, accent color, custom palette and UI scale.",
        "Mode tema, warna aksen, palet custom, dan skala UI.",
    ),
    ("Theme", "Tema"),
    ("Accent", "Aksen"),
    ("Custom accent color", "Warna aksen custom"),
    ("UI scale", "Skala UI"),
    ("Advanced colors", "Warna lanjutan"),
    (
        "Override any palette color for dark and light mode. ↺ resets one color.",
        "Ganti warna palet untuk mode gelap dan terang. ↺ mengembalikan satu warna.",
    ),
    ("Reset to default", "Kembalikan ke bawaan"),
    ("Reset theme to defaults", "Kembalikan tema ke bawaan"),
    (
        "Default accent, colors and 100% scale",
        "Aksen, warna, dan skala 100% bawaan",
    ),
    ("Background", "Latar"),
    ("Sidebar", "Sidebar"),
    ("Surface", "Permukaan"),
    ("Raised surface", "Permukaan timbul"),
    ("Input fields", "Kolom input"),
    ("Muted text", "Teks redup"),
    ("Border", "Garis tepi"),
    // Settings: tools
    ("Verify output", "Verifikasi output"),
    (
        "Check a downloaded folder against its package manifest, or write a new manifest.",
        "Cek folder hasil download terhadap manifest-nya, atau tulis manifest baru.",
    ),
    ("Output folder", "Folder output"),
    ("Verify", "Verifikasi"),
    ("Write manifest", "Tulis manifest"),
    (
        "Choose an existing output folder first.",
        "Pilih folder output yang ada dulu.",
    ),
    ("Writing manifest…", "Menulis manifest…"),
    ("Verifying…", "Memverifikasi…"),
    ("PROBLEMS FOUND", "MASALAH DITEMUKAN"),
    ("Modernize CYOAs", "Modernisasi CYOA"),
    (
        "Copy CYOAs into a new folder with modern offline viewers. Originals are never changed.",
        "Salin CYOA ke folder baru dengan viewer offline modern. File asli tidak pernah diubah.",
    ),
    ("Target", "Target"),
    ("Library (folder of CYOAs)", "Library (folder berisi CYOA)"),
    ("Single CYOA folder", "Satu folder CYOA"),
    ("Viewers from", "Viewer dari"),
    ("Registered offline viewers", "Viewer offline terdaftar"),
    ("Viewer collection folder", "Folder koleksi viewer"),
    ("Library folder", "Folder library"),
    ("CYOA folder", "Folder CYOA"),
    ("Folder to modernize", "Folder yang dimodernisasi"),
    ("Viewer collection", "Koleksi viewer"),
    (
        "Folder with viewer template ZIP/RAR files",
        "Folder berisi file template viewer ZIP/RAR",
    ),
    (
        "Empty or new folder (default: <source>_edited)",
        "Folder kosong atau baru (bawaan: <sumber>_edited)",
    ),
    (
        "Analyze only (report viewer types, change nothing)",
        "Analisis saja (laporkan jenis viewer, tanpa mengubah)",
    ),
    (
        "Fetch missing viewer assets from the internet",
        "Ambil aset viewer yang kurang dari internet",
    ),
    (
        "Off: only files already present are used (fully offline run).",
        "Mati: hanya file yang sudah ada yang dipakai (sepenuhnya offline).",
    ),
    ("Analyze", "Analisis"),
    ("Modernize", "Modernisasi"),
    ("Open output", "Buka output"),
    (
        "Choose an existing folder to modernize.",
        "Pilih folder yang ada untuk dimodernisasi.",
    ),
    (
        "Viewer collection folder not found.",
        "Folder koleksi viewer tidak ditemukan.",
    ),
    (
        "Output folder must be empty or absent.",
        "Folder output harus kosong atau belum ada.",
    ),
    ("Analyzing…", "Menganalisis…"),
    ("Modernizing…", "Memodernisasi…"),
    ("Settings file", "File pengaturan"),
    (
        "Edit the active settings.json.",
        "Edit settings.json yang aktif.",
    ),
    ("Settings folder", "Folder pengaturan"),
    (
        "Show the local settings/history folder.",
        "Tampilkan folder pengaturan/riwayat lokal.",
    ),
    ("Show", "Tampilkan"),
    ("Export settings", "Ekspor pengaturan"),
    (
        "Create a portable secret-safe export.",
        "Buat ekspor portabel yang aman dari secret.",
    ),
    ("Export…", "Ekspor…"),
    ("Import settings", "Impor pengaturan"),
    (
        "Merge a previous portable export.",
        "Gabungkan ekspor portabel sebelumnya.",
    ),
    ("Import…", "Impor…"),
    (
        "Check the app and downloaded projects for updates.",
        "Cek pembaruan aplikasi dan project yang sudah diunduh.",
    ),
    ("Image cache", "Cache gambar"),
    (
        "Speeds up repeated downloads; clearing it does not remove completed output.",
        "Mempercepat download berulang; menghapusnya tidak menghapus output yang sudah jadi.",
    ),
    ("Maximum size (GB)", "Ukuran maksimal (GB)"),
    ("Save limit", "Simpan batas"),
    ("Show folder", "Tampilkan folder"),
    ("Clear cache", "Hapus cache"),
    (
        "Remove cached images? Completed downloads are not touched.",
        "Hapus gambar di cache? Download yang sudah selesai tidak tersentuh.",
    ),
    ("Yes", "Ya"),
    ("No", "Tidak"),
    ("Enter a positive GB value.", "Masukkan nilai GB positif."),
    (
        "Saving limit and trimming cache…",
        "Menyimpan batas dan merapikan cache…",
    ),
    ("Clearing image cache…", "Menghapus cache gambar…"),
    (
        "Another settings import/export is still running.",
        "Impor/ekspor pengaturan lain masih berjalan.",
    ),
    ("Default Auto Output", "Output Auto Bawaan"),
    // Updates / batch / viewers
    ("No download history yet.", "Belum ada riwayat download."),
    ("Batch Check Center", "Pusat Cek Batch"),
    ("App update", "Pembaruan aplikasi"),
    ("Release page", "Halaman rilis"),
    ("Updated", "Diperbarui"),
    ("Errors", "Error"),
    ("Current", "Terbaru"),
    ("Queue Updated", "Antrekan yang Diperbarui"),
    ("Run Check", "Jalankan Cek"),
    (
        "Run the check to see results.",
        "Jalankan cek untuk melihat hasil.",
    ),
    ("Queue", "Antrean"),
    ("Queued for download", "Masuk antrean download"),
    ("Auto (recommended)", "Auto (disarankan)"),
    ("Viewer archive", "Arsip viewer"),
    (
        "Choose an archive or folder first.",
        "Pilih arsip atau folder dulu.",
    ),
    ("Registering…", "Mendaftarkan…"),
    ("Registration failed", "Pendaftaran gagal"),
    ("Automatic viewer handling", "Penanganan viewer otomatis"),
    (
        "Both workflows are opt-in and remain OFF by default. Auto is safest.",
        "Kedua alur ini opsional dan MATI secara bawaan. Auto paling aman.",
    ),
    (
        "JSON-only downloads → create a playable viewer folder",
        "Download JSON saja → buat folder viewer yang bisa dimainkan",
    ),
    (
        "Uses project schema/version plus HTML evidence to choose a compatible runtime.",
        "Memakai schema/versi project dan bukti HTML untuk memilih runtime yang cocok.",
    ),
    (
        "Full ICC website downloads → modernize viewer for file://",
        "Download website ICC penuh → modernisasi viewer untuk file://",
    ),
    (
        "Legacy is patched in place; Plus 2/Remix use matched local templates and preserve custom HTML.",
        "Legacy ditambal langsung; Plus 2/Remix memakai template lokal yang cocok dan mempertahankan HTML custom.",
    ),
    ("Viewer selection", "Pilihan viewer"),
    (
        "Manual choice overrides compatibility detection. Use only for testing.",
        "Pilihan manual mengabaikan deteksi kompatibilitas. Gunakan hanya untuk uji.",
    ),
    ("Recommended viewer set", "Set viewer yang disarankan"),
    (
        "Install both Required families before enabling Auto; Plus 2 must be the offline/local build.",
        "Pasang kedua keluarga Required sebelum mengaktifkan Auto; Plus 2 harus build offline/lokal.",
    ),
    ("MISSING · REQUIRED", "BELUM ADA · WAJIB"),
    ("MISSING · OPTIONAL", "BELUM ADA · OPSIONAL"),
    ("Registered archives", "Arsip terdaftar"),
    ("Open folder", "Buka folder"),
    (
        "Viewer ZIP/RAR or unpacked folder",
        "ZIP/RAR viewer atau folder yang sudah diekstrak",
    ),
    ("Archive…", "Arsip…"),
    ("Folder…", "Folder…"),
    ("Display name", "Nama tampilan"),
    ("Register", "Daftarkan"),
    // Window chrome
    ("CONFIGURATION", "KONFIGURASI"),
    ("CATEGORIES", "KATEGORI"),
    ("Advanced colors", "Warna lanjutan"),
    ("All", "Semua"),
    ("Session key not set", "Key sesi belum diisi"),
    (
        "No key found in OS Credential Manager",
        "Tidak ada key di OS Credential Manager",
    ),
    (
        "No key saved in settings.json",
        "Tidak ada key tersimpan di settings.json",
    ),
];
