# Agent 06 — Secrets & Configuration

Commit yang direview: `562307e`. Tidak ada nilai rahasia yang dikutip di laporan ini.

## 1. Ruang lingkup & file yang direview

- Dibaca penuh: `src/main.rs`, `src/config.rs`, `src/config/cors.rs`, `src/config/local_env.rs`, `src/util/logging.rs`,
  `src/auth.rs`, `src/api/{auth_middleware,upload,errors,request_log,health}.rs`, `src/db/password.rs`, `examples/*.rs`,
  `.env.*.example`, `compose*.yaml`, `Dockerfile*`, `railway.toml`, `.gitignore`, `.dockerignore`, `.railwayignore`,
  `scripts/*`, `.github/workflows/ci.yml`, `.gitlab-ci.yml`, `docs/*`, `README.md`, `SECURITY.md`, `CONTRIBUTING.md`.
- Dibaca sebagian (bagian konfigurasi, bootstrap, siklus user): `src/db/postgres_impl.rs`, `src/db/postgres_security.rs`,
  `src/db/postgres_lifecycle.rs`, `src/api/routes.rs`, `src/lib.rs`.
- Riwayat Git: seluruh ref lokal (6 commit) dipindai untuk pola token umum, private key, URL berisi kredensial,
  assignment password/secret, string berentropi tinggi, dan nama file sensitif.
- `sha256sum -c SHA256SUMS` dijalankan pada working tree, dan pada tiap commit di riwayat (kecuali merge).
- Perilaku bootstrap (A06-01, A06-02, A06-03) diuji pada salinan terisolasi dengan PostgreSQL lokal sekali pakai;
  schema dan salinan uji sudah dihapus.

## 2. Kontrol yang sudah ada

| Kontrol | Bukti |
| --- | --- |
| Backend default PostgreSQL; `memory` harus dipilih eksplisit; nilai tidak dikenal ditolak | `src/main.rs:60-62`, `:109` |
| Startup gagal bila `DATABASE_URL` kosong atau skema URL salah | `src/db/postgres_impl.rs:62-75` |
| `POSTGRES_AUTO_MIGRATE` hanya menerima `true`/`false` | `src/db/postgres_impl.rs:89-93` |
| Kunci JWT produksi selalu acak; properti DB `is.test` tidak lagi memilih kunci statis | `src/main.rs:40`, `src/auth.rs:34-36` |
| Error parser env tidak menampilkan nilai (ada test) | `src/config/local_env.rs:27-37`, `:61-67` |
| Logging statement SQL dimatikan | `src/db/postgres_impl.rs:136-141` |
| Log request tanpa query string, token, body | `src/api/request_log.rs:7-11` |
| CORS: origin persis, tanpa wildcard | `src/config/cors.rs:14-28` |
| Compose menolak `POSTGRES_PASSWORD` kosong; `.env.opensource.example` membiarkannya kosong | `compose.yaml:8`, `.env.opensource.example:4` |
| `.env*` diabaikan Git, Docker context, dan upload Railway | `.gitignore:4-5`, `.dockerignore:4-5`, `.railwayignore:8-9` |
| Image tidak membawa password database, dan diuji | `scripts/test-postgres-image.sh:10-13` |
| Login registry memakai `--password-stdin`; `RAILWAY_TOKEN` hanya di dua step, bukan step `npm install` | `.gitlab-ci.yml:61`, `.github/workflows/ci.yml:91-102` |

## 3. Temuan

### A06-01 — Kredensial bootstrap lama dapat membuat ulang administrator setelah email admin diganti

- **Severity usulan:** MEDIUM. **Confidence:** HIGH (direproduksi).
- **Lokasi:** `src/db/postgres_impl.rs:95-107`, `:188-211`.
- **Bukti:**
  ```rust
  "SELECT EXISTS(SELECT 1 FROM USERS WHERE EMAIL=$1 AND IDENT_MASTER IS NULL)"
  ...
  super::postgres_security::grant_admin(&mut tx, user["id"]...).await?;
  ```
  Uji lokal: bootstrap → ganti email dan password admin lewat `update_user_model` → `bootstrap_user` dipanggil lagi seperti
  saat restart. Hasil: user baru dibuat, login dengan kredensial bootstrap awal berhasil, dan user itu memiliki
  `UserAccount` level 4.
- **Akar masalah:** "sudah pernah bootstrap" disimpulkan dari keberadaan email saat ini, bukan dari penanda provisioning
  atau keberadaan administrator lain.
- **Dampak & pemicu:** bila `POSTGRES_BOOTSTRAP_USER` belum dihapus, setiap restart setelah email admin diubah membuka
  kembali akun admin penuh dengan password awal. Penyerang perlu mengetahui kredensial awal itu (mantan operator,
  pembaca variable hosting atau `docker inspect`). Penggantian password dan email admin tidak mencabut akses tersebut.
- **Mitigasi yang ada:** dokumentasi meminta variable dihapus (`README.md:54`, `docs/RAILWAY.md:46-47`, `SECURITY.md:62`);
  penggantian password saja aman; user yang dihapus tetap mereservasi emailnya. Tidak ada penegakan atau peringatan di kode.
- **Standar:** ASVS 4.0.3 V2.5.4, V2.10.2; CWE-798 (terkait), CWE-1188.
- **Rekomendasi:** di dalam transaksi yang sama, lewati pembuatan bila sudah ada master user dengan `UserAccount` level 4
  (atau simpan penanda di `systemprop`). Catat `tracing::warn!` setiap startup saat variable bootstrap masih terisi.
  Kontrak HTTP tidak berubah.

### A06-02 — `POSTGRES_BOOTSTRAP_ADMIN_EMAIL` memberi ulang hak admin pada setiap startup

- **Severity usulan:** LOW. **Confidence:** HIGH (direproduksi).
- **Lokasi:** `src/db/postgres_impl.rs:109-113`; `src/db/postgres_security.rs:199-216`, `:349-350`.
- **Bukti:** `repo.grant_security_admin(&email).await?` dipanggil tanpa syarat. Uji lokal: assignment profile dihapus
  (level 4 hilang) → grant dipanggil lagi seperti saat restart → level 4 kembali.
- **Akar masalah:** variable yang didokumentasikan sebagai "once" (`.env.opensource.example:14-15`) diperlakukan sebagai
  keadaan yang selalu ditegakkan.
- **Dampak & pemicu:** pencabutan hak admin lewat API batal diam-diam pada deploy atau restart berikutnya. Pemegang akun
  memperoleh kembali haknya tanpa tindakan. Bila email itu kemudian berubah, `?` membuat service gagal start.
- **Mitigasi yang ada:** dokumentasi meminta variable dikosongkan; profile yang dinonaktifkan dengan `deactivation_date`
  tidak diaktifkan kembali.
- **Standar:** ASVS V4.1.3, V14.1.
- **Rekomendasi:** berikan grant hanya bila belum ada administrator level 4 aktif, atau catat provisioning per email
  di `systemprop`; tambahkan peringatan startup.

### A06-03 — Placeholder konfigurasi berfungsi sebagai kredensial lemah

- **Severity usulan:** LOW. **Confidence:** HIGH.
- **Lokasi:** `.env.postgres.example:5`, `:23`; `compose.postgres.yaml:7`; `src/db/postgres_impl.rs:97-104`; `README.md:31`.
- **Bukti:** kedua password database di `.env.postgres.example` berisi placeholder yang tidak kosong, sehingga penjaga
  `${POSTGRES_PASSWORD:?...}` tidak pernah aktif bila file disalin apa adanya. Untuk bootstrap, kode hanya memeriksa
  string tidak kosong; uji lokal menunjukkan contoh format literal dari dokumentasi diterima dan membuat admin.
- **Akar masalah:** contoh berisi nilai yang valid, dan tidak ada validasi panjang atau penolakan placeholder.
- **Dampak & pemicu:** operator yang lupa mengedit mendapat password publik. Database pada `compose.postgres.yaml` hanya
  terikat ke `127.0.0.1` (`:9`), jadi pemanfaatannya memerlukan akses host atau jaringan Compose. Untuk admin API,
  kredensial lemah dapat dipakai dari jaringan mana pun yang mencapai port 9091.
- **Mitigasi yang ada:** `.env.opensource.example` sudah memakai nilai kosong; binding loopback database.
- **Standar:** ASVS V2.1.1, V2.10.2, V14.1.
- **Rekomendasi:** kosongkan `DATABASE_PASSWORD` dan `POSTGRES_PASSWORD` di `.env.postgres.example`; tolak password
  bootstrap di bawah 12 karakter dan email tanpa `@` khusus pada jalur `from_env` (jangan pada `bootstrap_user`, yang
  dipakai test dengan password pendek).

### A06-04 — Panduan koneksi database publik tidak menetapkan mode TLS; default dapat turun ke plaintext

- **Severity usulan:** MEDIUM. **Confidence:** HIGH untuk perilaku, MEDIUM untuk paparan (bergantung deployment).
- **Lokasi:** `src/db/postgres_impl.rs:76`; `docs/RAILWAY.md:34-36`; `.env.postgres.example:3`; `compose.postgres.external.yaml:1`.
- **Bukti:** `PgConnectOptions::from_str(url)` tidak diikuti `ssl_mode`. SQLx 0.8.6 memakai `Prefer`
  (`sqlx-postgres/src/options/ssl_mode.rs:19`): jawaban `N` dilanjutkan tanpa TLS, dan sertifikat tidak diverifikasi
  kecuali `verify-ca`/`verify-full` (`connection/tls.rs:27-59`). Driver juga mengirim password polos bila server memintanya
  (`connection/establish.rs`, `Authentication::CleartextPassword`). Dokumentasi menyarankan `DATABASE_PUBLIC_URL` dan
  "Gunakan TLS" tanpa menyebut `sslmode`.
- **Akar masalah:** kebijakan TLS diserahkan ke URL tanpa validasi, peringatan, atau contoh konkret.
- **Dampak & pemicu:** pihak aktif di jalur jaringan antara API dan database publik dapat menurunkan atau mencegat koneksi,
  memperoleh password database, lalu membaca dan mengubah data keuangan. Penyadap pasif tidak cukup bila server mendukung TLS.
- **Mitigasi yang ada:** jaringan privat Railway/Compose untuk topologi standar; `sslmode` pada URL atau `PGSSLMODE` dihormati;
  `SECURITY.md` meminta operator memeriksa kebijakan sertifikat.
- **Standar:** ASVS V9.2.1, V9.2.2.
- **Rekomendasi:** dokumentasikan `sslmode=verify-full&sslrootcert=...` (minimal `require`, dengan catatan bahwa `require`
  tidak mengautentikasi server) untuk host publik, dan beri peringatan startup bila host bukan lokal/privat sementara mode
  masih `Prefer`. Jangan memaksa default baru, karena koneksi Compose tanpa TLS akan gagal.
  Kemungkinan tumpang tindih dengan agent database.

### A06-05 — `compose.1.0.0.yaml` mengarahkan pengguna ke rilis sebelum perbaikan keamanan

- **Severity usulan:** MEDIUM. **Confidence:** MEDIUM (isi registry dan tag remote tidak diperiksa).
- **Lokasi:** `compose.1.0.0.yaml:19`; `README.md:35-39`; `Cargo.toml:3`; `scripts/publish-postgres-image.sh:29-31`.
- **Bukti:** tag image `1.0.0` hanya diterbitkan dari tag Git, dan rilis 1.0.0 adalah commit `422974d`. Commit berikutnya
  yang berisi perbaikan (`6b1d9d2`, `fe34015`, `562307e`) tetap berversi `1.0.0`, sedangkan `docs/OPEN-SOURCE-RELEASE.md`
  melarang retag. Pada `422974d`, `user_change_password` tidak memeriksa pelaku sama sekali (`src/api/routes.rs:201-217` di
  commit tersebut) dan `akun_get_by_id` tidak memfilter pemilik (`:271-284`).
- **Akar masalah:** perbaikan keamanan tidak disertai kenaikan versi, sehingga tidak ada versi terkunci yang aman.
- **Dampak & pemicu:** pada deployment baru dengan file ini, setiap user yang login dapat mengganti password user lain,
  termasuk admin, dan membaca akun keuangan milik orang lain.
- **Mitigasi yang ada:** `compose.yaml` dan `compose.latest.yaml` memakai `latest`; database yang sudah dimigrasikan versi
  baru seharusnya menolak binary lama karena migrasi tidak dikenal (perilaku SQLx, tidak diuji di sini).
- **Standar:** ASVS V14.2.1, V1.14.
- **Rekomendasi:** rilis versi baru (misalnya `1.0.1`) dari commit saat ini, tambahkan file Compose untuk versi itu, dan
  tandai `1.0.0` sebagai tidak didukung di README, SECURITY.md, dan CHANGELOG.

### A06-06 — `record-golden.sh` membocorkan password lewat URL/argumen proses dan menulis data nyata ke path yang tidak diabaikan Git

- **Severity usulan:** LOW. **Confidence:** HIGH.
- **Lokasi:** `scripts/record-golden.sh:28`, `:31`, `:22`, `:64-73`; `.gitignore:1-12`.
- **Bukti:** `curl ... "$BASE$LOGIN_PATH?email=$EMAIL&password=$PASSWORD"` terlihat di daftar proses dan access log server;
  token juga menjadi argumen `-H`. Hasil seperti `users_list.json` dan `golden/headers/*.txt` ditulis ke direktori yang
  dilacak; `git check-ignore` tidak menemukan aturan untuk path itu.
- **Akar masalah:** script perekam memakai direktori fixture publik sebagai output dan bentuk login query string.
- **Dampak & pemicu:** kontributor yang menjalankan script terhadap sistem nyata lalu memakai `git add .` dapat menerbitkan
  data user dan header. User lokal lain di mesin yang sama dapat membaca password.
- **Mitigasi yang ada:** `golden/README.md` melarang memasukkan rekaman produksi; tidak ada rekaman semacam itu di riwayat Git.
- **Standar:** ASVS V8.3.1, V7.1.1.
- **Rekomendasi:** kirim login lewat body form dari stdin (`--data-urlencode email@file`/`--config -`), tulis output ke
  `.runtime/golden/` yang sudah diabaikan, dan salin fixture sintetis secara manual.

### A06-07 — Port API HTTP polos dibuka di semua interface oleh Compose

- **Severity usulan:** LOW. **Confidence:** HIGH.
- **Lokasi:** `compose.yaml:38`, `compose.latest.yaml:38`, `compose.1.0.0.yaml:38`, `compose.postgres.yaml:41`,
  `compose.postgres.external.yaml:16`, `compose.gitlab-postgres.yaml:13`.
- **Bukti:** `"${HOST_PORT:-9091}:9091"` tanpa alamat host, sedangkan database pada `compose.postgres.yaml:9` memakai `127.0.0.1`.
- **Akar masalah:** binding default tidak mengikuti asumsi "di belakang reverse proxy TLS".
- **Dampak & pemicu:** siapa pun di jaringan yang mencapai host dapat mengakses API langsung, melewati gateway dan rate limit
  di edge; login dan token melintas tanpa enkripsi.
- **Mitigasi yang ada:** `SECURITY.md` meminta HTTPS; README hanya mencontohkan `localhost`. Railway tidak terpengaruh.
- **Standar:** ASVS V9.1.1, V14.1.
- **Rekomendasi:** `"${HOST_BIND:-127.0.0.1}:${HOST_PORT:-9091}:9091"` dan dokumentasikan `HOST_BIND`. Ini mengubah
  perilaku bagi yang mengakses langsung dari LAN, jadi catat di CHANGELOG. Kemungkinan tumpang tindih dengan agent infrastruktur.

### A06-08 — `SHA256SUMS` usang dan tidak diperiksa CI

- **Severity usulan:** INFORMATIONAL. **Confidence:** HIGH.
- **Lokasi:** `SHA256SUMS`; `docs/OPEN-SOURCE-RELEASE.md:21`; `docs/RELEASE-VALIDATION.md:19`.
- **Bukti:** 35 dari 75 entri gagal. Sepuluh file terlacak lain tidak tercantum, antara lain `src/db/password.rs`,
  `src/db/postgres_finance.rs`, `src/api/login_limit.rs`, dan dua migrasi. Jumlah gagal per commit: `422974d` 0,
  `1a2884f` 2, `6b1d9d2` 18, `fe34015` 32, `562307e` 35. Tidak ada CI atau script yang menjalankannya.
- **Akar masalah:** manifest snapshot rilis ikut terbawa ke branch yang terus berubah.
- **Dampak & pemicu:** selisih cocok dengan commit yang sah dan bukan tanda perubahan jahat. Namun manifest tidak lagi dapat
  membedakan file sah dari file yang diubah, dan karena tidak ditandatangani serta berada di repo yang sama, manifest ini
  memang tidak melindungi dari penyerang yang dapat menulis ke repo.
- **Mitigasi yang ada:** Git sendiri memberi integritas konten; checksum migrasi diperiksa SQLx.
- **Standar:** ASVS V10.3.2, V14.2.
- **Rekomendasi:** hapus dari branch dan hasilkan sebagai artefak rilis bertanda tangan, atau perbarui dan jalankan
  `sha256sum -c` di CI.

## 4. Diperiksa dan dinyatakan memadai

- **Rahasia di riwayat Git:** tidak ditemukan. Kredensial yang ada hanya untuk database sekali pakai di CI dan smoke test
  (`.github/workflows/ci.yml:28`, `:37`; `.gitlab-ci.yml:34-35`; `scripts/test-postgres-image.sh:27`, `:35-36`),
  contoh dokumentasi (`CONTRIBUTING.md:18`), dan nilai test. Tidak ada file `.env` nyata, private key, atau dump.
- **Kunci JWT statis** (`src/auth.rs:43`): publik, tetapi hanya dipakai test; `main.rs:40` memanggil `new(false)`.
  Komentar di `src/auth.rs:5-6` masih menyebut `is.test` sebagai pemicu dan sebaiknya diperbarui.
- **`SEED_USER`** dengan nilai cadangan (`src/main.rs:113-117`): hanya backend `memory`, di luar scope produksi.
- **Rahasia ke image:** `COPY` di Dockerfile eksplisit per path; tidak ada `ARG`/`ENV` berisi rahasia.
- **Rahasia ke log:** error startup (`src/main.rs:27`) tidak memuat URL atau password; error parser URL dan env tidak menggemakannya.
- **`FILETRANSFER_ROLES`** dicocokkan dengan header klien, tetapi hak level 4 di database tetap wajib (`src/api/upload.rs:108`).
- **Kredensial bootstrap di environment container** terlihat lewat `docker inspect`; ini pola yang didokumentasikan.
  Risikonya bergantung pada masa pakai variable (A06-01, A06-02).

## 5. Cakupan & keterbatasan

- Hanya ref lokal yang dipindai; tag remote, registry, variable Railway, dan secret GitHub/GitLab tidak diperiksa.
- Pemindaian rahasia memakai pola dan entropi buatan sendiri, bukan alat khusus seperti gitleaks.
- Repositori privat asal, yang menurut `docs/OPEN-SOURCE-RELEASE.md` memuat fixture user nyata, tidak tersedia untuk direview.
- Serangan downgrade TLS tidak dilakukan; A06-04 berdasarkan pembacaan kode SQLx 0.8.6.
- Backend Oracle hanya diperiksa pada jalur konfigurasinya.
