# V4 — Verifikasi independen: infrastruktur, dependency, database, konfigurasi

Commit: `562307e` (HEAD) dan `422974d` (`v1.0.0`). Tanggal: 2026-12-29.
Verifier tidak menulis temuan yang diperiksa.

**Metode.** Semua lokasi dibaca langsung. Pengujian memakai salinan terpisah, server lokal, PostgreSQL 16 sekali pakai,
dan kredensial tiruan. Registry, GitLab, Railway, dan layanan produksi tidak dihubungi. Satu-satunya akses remote adalah
`git ls-remote --tags origin`. Kesesuaian ASVS 4.0.3 dinilai dari pengetahuan tentang standarnya; teksnya tidak diunduh.

## Ringkasan

| ID | Verdict | Severity akhir | Confidence | Patchable |
| --- | --- | --- | --- | --- |
| A08-1 | VERIFIED | HIGH | MEDIUM | partial |
| A08-2 | VERIFIED | LOW (turun) | HIGH | yes |
| A08-3 | VERIFIED | LOW | HIGH | yes |
| A08-4 | VERIFIED | INFORMATIONAL (turun) | HIGH | partial |
| A08-5 | VERIFIED | LOW | HIGH | yes |
| A08-6 | DUPLICATE (A05-2) | LOW | HIGH | lihat A05-2 |
| A08-7 | VERIFIED | LOW | MEDIUM | partial |
| A08-8 | VERIFIED | INFORMATIONAL | HIGH | yes |
| A08-9 | VERIFIED | INFORMATIONAL | HIGH | partial |
| A07-1 | DUPLICATE (A08-2) | LOW | HIGH | lihat A08-2 |
| A07-2 | ALREADY MITIGATED (prosedural) | INFORMATIONAL | MEDIUM | yes, opsional |
| A07-3 | FALSE POSITIVE (sebagai kerentanan) | INFORMATIONAL | HIGH | tidak perlu |
| A07-4 | VERIFIED | INFORMATIONAL | HIGH | yes |
| A05-1 | VERIFIED | MEDIUM | HIGH perilaku, MEDIUM paparan | partial |
| A05-2 | VERIFIED | LOW | HIGH | partial |
| A05-4 | VERIFIED | INFORMATIONAL (turun) | HIGH | yes |
| A05-6 | NEEDS MANUAL REVIEW | INFORMATIONAL | MEDIUM | partial (dokumentasi) |
| A06-03 | VERIFIED | LOW | HIGH | yes, rekomendasi perlu dikoreksi |
| A06-04 | DUPLICATE (A05-1) | MEDIUM | HIGH | lihat A05-1 |
| A06-05 | DUPLICATE (A08-1) | HIGH | MEDIUM | lihat A08-1 |
| A06-06 | VERIFIED | LOW | HIGH | yes |
| A06-07 | DUPLICATE (A08-5) | LOW | HIGH | lihat A08-5 |
| A06-08 | DUPLICATE (A08-9) | INFORMATIONAL | HIGH | lihat A08-9 |

## Agent 08

### A08-1 — Rilis 1.0.0 belum memuat perbaikan keamanan

- **Verdict:** VERIFIED. **Confidence:** MEDIUM (HIGH untuk source tag, isi image tidak diketahui). **Severity akhir:** HIGH.
- **Lokasi terverifikasi:** `compose.1.0.0.yaml:19`; `Cargo.toml:3`; `CHANGELOG.md:3`; `SECURITY.md:3`; `README.md:35-45`;
  `scripts/publish-postgres-image.sh:29-40`. Pada `422974d`: `src/api/routes.rs:166`, `:201-217`, `:220-233`, `:271-284`.
- **Alasan — terbukti dari repo:**
  - Remote punya tag annotated `v1.0.0` yang menunjuk ke `422974d`. `Cargo.toml` di commit itu dan di HEAD sama-sama `1.0.0`.
  - Pada `422974d`, middleware mewajibkan token, tetapi `user_change_password` dan `akun_get_by_id` tidak menerima `AuthUser`
    sehingga tidak dapat memeriksa pelaku.
  - Uji dinamis atas source `422974d` dengan user biasa tanpa role: mengganti password administrator → 200, lalu login sebagai
    administrator berhasil dan `GET /api/v2/user` → 200. Membaca akun keuangan user lain → 200 berisi data.
    `GET /api/v2/user/{id admin}` mengembalikan `password`, `pwdHash`, dan `salt` yang tidak null.
  - Pembanding pada HEAD: penggantian password admin ditolak (406) dan akun user lain menghasilkan 200 dengan body kosong.
  - Setelah HEAD memigrasikan schema, binary lama gagal start ("migration 202610200002 was previously applied but is missing").
    Klaim kedua agent yang sebelumnya belum diuji kini terbukti; volume baru atau volume lama yang belum dimigrasikan tetap rentan.
- **Tidak terbukti dari repo:**
  - Apakah image `:1.0.0` ada di registry. `docs/RELEASE-VALIDATION.md:36` menyatakan publikasi GitLab belum dijalankan, dan
    `README.md:25-26` menyatakan image harus dipublikasikan dahulu.
  - Dari commit mana image itu dibangun bila ada. `docs/OPEN-SOURCE-RELEASE.md:96-99` menyebut tag GitLab dibuat di repositori
    GitLab privat yang terpisah; tag GitHub tidak memicu pipeline GitLab. Kalimat A06-05 bahwa rilis 1.0.0 "adalah commit
    `422974d`" hanya benar untuk source GitHub.
  - Isi `latest`, proteksi tag, dan apakah ada yang menjalankan 1.0.0.
- **Kontrol kompensasi:** `compose.yaml` dan `compose.latest.yaml` memakai `latest`; penyerang memerlukan akun valid. `SECURITY.md`
  pada tag memperingatkan bahwa v1.0.0 bukan audit keamanan yang selesai, tetapi tidak menyebut kelemahan ini.
- **Alasan severity:** satu-satunya versi yang dirilis dan dinyatakan didukung memungkinkan user biasa mengambil alih administrator.
  Bila pemilik memastikan image 1.0.0 tidak pernah terbit dan tidak ada deployment dari tag, turunkan ke MEDIUM.
- **Batas uji:** binary lama dibangun dengan `Cargo.lock` HEAD karena crate versi lama tidak tersedia offline. Source aplikasinya tidak diubah.
- **Penilaian remediasi:** benar. Kenaikan versi harus serentak di `Cargo.toml`, `Cargo.lock` (build memakai `--locked`),
  `Dockerfile:19`, `Dockerfile.postgres:21`, `ci.yml:65`, README, SECURITY, dan CHANGELOG. File `compose.1.0.1.yaml` baru berguna
  setelah image terbit. ASVS V14.2.1 dan SSDF RV.2 cocok; PS.3 kurang tepat.
- **Patchable:** partial. Versi, dokumentasi, dan pemindahan `latest` hanya dari default branch dapat dipatch. Tag, publikasi image,
  dan pemberitahuan pengguna harus dilakukan pemilik.

### A08-2 — Pipeline penerbit image tanpa RustSec dan Trivy

- **Verdict:** VERIFIED. **Confidence:** HIGH. **Severity akhir:** LOW (turun dari MEDIUM).
- **Lokasi terverifikasi:** `.gitlab-ci.yml:37-40`, `:62-70`; pembanding `ci.yml:49-57`, `:66-67`; `README.md:7`; `SECURITY.md:63`.
- **Kontrol kompensasi:** `--locked`, test, smoke test, `docker build --pull`, dan `apk upgrade` (`Dockerfile:27`).
- **Alasan:** kedua pemeriksaan memang tidak ada. Severity turun karena ini celah proses: tidak ada advisory RustSec yang mengenai crate
  build produksi saat ini, dan penyerang tidak dapat memicunya. Pipeline sebenarnya berjalan di repositori GitLab terpisah, jadi isi
  `.gitlab-ci.yml` di sana dapat berbeda.
- **Penilaian remediasi:** benar. Runner memerlukan akses ke GitHub dan database Trivy. Ketersediaan `curl`/`python3` di
  `docker:28.1.1-cli` tidak dapat dipastikan di sini, sehingga `apk add` eksplisit tepat. Pemindaian harus sebelum
  `publish-postgres-image.sh`. V14.2.1 dan V1.14.3 cocok.
- **Patchable:** yes, `.gitlab-ci.yml` dan `SECURITY.md`. Hasilnya tidak dapat diuji tanpa GitLab dan Docker.

### A08-3 — `Dockerfile.postgres` tertinggal

- **Verdict:** VERIFIED. **Confidence:** HIGH. **Severity akhir:** LOW.
- **Lokasi terverifikasi:** `Dockerfile.postgres:20`, `:29-31`, `:44-45`; `compose.postgres.yaml:23`; `compose.postgres.external.yaml:8`;
  `src/config.rs` (default `C:\vmh\files\input`).
- **Kontrol kompensasi:** UID non-root dan hardening Compose. Image ini dibangun lokal dan tidak dipublikasikan.
- **Alasan:** `Dockerfile.postgres` identik dengan `Dockerfile` pada `422974d`; perubahan sesudahnya hanya masuk ke `Dockerfile`.
  Tidak ada pipeline yang memakainya. Koreksi kecil: `/app/uploads` ditambahkan di `6b1d9d2`, bukan `562307e`.
- **Penilaian remediasi:** mengarahkan kedua Compose ke `Dockerfile` adalah pilihan paling kecil. File lama tidak perlu dihapus oleh patch;
  pemilik dapat memensiunkannya.
- **Patchable:** yes, satu baris per file Compose.

### A08-4 — Tag image yang dapat berubah

- **Verdict:** VERIFIED. **Confidence:** HIGH. **Severity akhir:** INFORMATIONAL (turun dari LOW).
- **Lokasi terverifikasi:** `Dockerfile:3`, `Dockerfile.postgres:3`, `.gitlab-ci.yml:27`, `:29`, `:44`, `:46`, `compose.yaml:4`. Juga `ci.yml:24`
  dan direktif `# syntax=docker/dockerfile:1.7` (`Dockerfile:1`), yang belum disebut.
- **Kontrol kompensasi:** versi Rust dan Docker spesifik, `--locked`, runtime dipin; `SECURITY.md:68` mengakui digest akhir tidak dibuktikan CI.
- **Alasan:** faktanya benar, tetapi perlu kompromi image resmi di hulu. Ini hardening. Standar yang dikutip kurang tepat: V14.2.4
  mengatur asal komponen dari repositori tepercaya, dan syarat itu terpenuhi. V10.3.2 atau V14.1.1 lebih dekat.
- **Penilaian remediasi:** benar, tetapi digest tanpa Renovate/Dependabot membekukan patch keamanan.
- **Patchable:** partial. Digest harus diambil dari registry, yang tidak diakses; jangan mengarang nilainya.

### A08-5 — API HTTP terbuka di semua interface

- **Verdict:** VERIFIED. **Confidence:** HIGH. **Severity akhir:** LOW.
- **Lokasi terverifikasi:** `compose.yaml:38`, `compose.latest.yaml:38`, `compose.1.0.0.yaml:38`, `compose.postgres.yaml:41`,
  `compose.postgres.external.yaml:16`, `compose.gitlab-postgres.yaml:13`; `src/main.rs:48-51`.
- **Kontrol kompensasi:** `SECURITY.md:18` meminta HTTPS. Tidak ada peringatan bahwa port terbuka ke jaringan.
- **Alasan:** `docker compose config` tidak menghasilkan `host_ip` untuk port API, sedangkan database memakai `127.0.0.1`. V9.1.1 cocok.
- **Penilaian remediasi:** sintaks `"${HOST_BIND:-127.0.0.1}:${HOST_PORT:-9091}:9091"` diuji dan menghasilkan `host_ip: 127.0.0.1`.
  Ini mengubah default bagi klien LAN dan reverse proxy yang mengakses lewat IP host; catat di CHANGELOG dan README.
- **Patchable:** yes, enam file Compose dan contoh env. Kontrak HTTP tidak berubah.

### A08-6 — API sebagai superuser PostgreSQL

- **Verdict:** DUPLICATE dari A05-2 (lokasi, akar masalah, dan perbaikan sama). **Confidence:** HIGH. **Severity akhir:** LOW.
- Usulan init script untuk role non-superuser lebih praktis bagi Compose daripada pemisahan dua role dan sebaiknya digabung ke A05-2.
- **Patchable:** lihat A05-2.

### A08-7 — Railway CLI tanpa verifikasi integritas dari repo

- **Verdict:** VERIFIED. **Confidence:** MEDIUM. **Severity akhir:** LOW.
- **Lokasi terverifikasi:** `.github/workflows/ci.yml:97-102`; pembanding `:55` dan `scripts/scan-runtime.sh:8`.
- **Kontrol kompensasi:** versi dipatok, instalasi tidak menerima token, hanya dari `main`, dan dokumentasi meminta project token.
- **Alasan:** tidak ada lockfile atau checksum di repo, dan CLI kemudian menerima `RAILWAY_TOKEN`. Perlu kompromi hulu. npm tetap memeriksa
  integritas terhadap metadata registry yang sama. Perilaku skrip instalasi paket tidak diperiksa.
- **Penilaian remediasi:** arahnya benar. V10.3.2 cocok; V14.2.4 tidak.
- **Patchable:** partial. Checksum rilis harus diambil dan diperiksa pemilik.

### A08-8 — Upload gagal pada Compose yang read-only

- **Verdict:** VERIFIED (cacat fungsional). **Confidence:** HIGH. **Severity akhir:** INFORMATIONAL.
- **Lokasi terverifikasi:** `compose.yaml:40-42` dan lima varian; `Dockerfile:41-42`; `src/api/upload.rs` (`File::create_new`);
  `scripts/test-postgres-image.sh:34-38`, `:63-64`.
- **Kontrol kompensasi:** gagal secara aman dan hanya level 4 yang dapat memanggilnya. `docs/RAILWAY.md:109-112` membahas volume untuk Railway, bukan Compose.
- **Alasan:** binary HEAD dengan target upload pada filesystem read-only menghasilkan 500; dengan direktori yang dapat ditulis menghasilkan 200.
  Diuji lewat mount lokal, bukan container.
- **Penilaian remediasi:** benar, tetapi smoke test dengan `--read-only` juga harus memasang volume upload; tanpanya langkah upload di skrip itu
  akan gagal. Volume pada `compose.1.0.0.yaml` atau Compose berbasis `Dockerfile.postgres` tidak cukup, karena image itu tidak punya
  `/app/uploads` milik UID 65532 dan tidak menetapkan `FILETRANSFER_TARGET_DIRECTORY`.
- **Patchable:** yes, Compose dan smoke test; idealnya bersama A08-3.

### A08-9 — `SHA256SUMS` usang

- **Verdict:** VERIFIED. **Confidence:** HIGH. **Severity akhir:** INFORMATIONAL.
- **Lokasi terverifikasi:** `SHA256SUMS`; `docs/OPEN-SOURCE-RELEASE.md:21`; `docs/RELEASE-VALIDATION.md:19`.
- **Kontrol kompensasi:** dokumentasi menyebutnya manifest snapshot; Git menjaga integritas konten.
- **Alasan:** dijalankan ulang: 40 cocok, 35 gagal, dan 10 file terlacak lain tidak tercantum. Tidak ada tanda perusakan.
- **Penilaian remediasi:** membuat ulang manifest di branch hanya bertahan sampai commit berikutnya kecuali CI memeriksanya. Memindahkannya ke aset rilis lebih tepat.
- **Patchable:** partial. Catatan bahwa manifest berlaku untuk `v1.0.0` dapat dipatch; penghapusan adalah keputusan pemilik.

## Agent 07

### A07-1 — GitLab tanpa pemeriksaan dependency

- **Verdict:** DUPLICATE dari A08-2. **Confidence:** HIGH. **Severity akhir:** LOW. Severity usulan agent ini lebih tepat dan dipakai pada A08-2.
- **Patchable:** lihat A08-2.

### A07-2 — Tidak ada pemindaian terjadwal

- **Verdict:** ALREADY MITIGATED (hanya secara prosedural). **Confidence:** MEDIUM. **Severity akhir:** INFORMATIONAL.
- **Lokasi terverifikasi:** `.github/workflows/ci.yml:3-8`; `SECURITY.md:63`.
- **Kontrol kompensasi:** dokumentasi meminta operator menjalankan ulang CI saat ada advisory baru, dan `workflow_dispatch` tersedia.
- **Alasan:** tidak adanya jadwal benar, tetapi ini proses manual yang didokumentasikan tanpa konsekuensi baru. Mitigasinya bergantung pada
  kedisiplinan operator. Pengaturan Dependabot alerts di GitHub tidak terlihat dari repo.
- **Penilaian remediasi:** menambah trigger `schedule` aman terhadap deploy, karena syarat job deploy hanya menerima `push` dan
  `workflow_dispatch` (`ci.yml:76`). Sebaliknya, `workflow_dispatch` pada `main` ikut men-deploy bila deploy diaktifkan.
- **Patchable:** yes, sebagai hardening opsional.

### A07-3 — Empat advisory hanya di lockfile

- **Verdict:** FALSE POSITIVE sebagai kerentanan. **Confidence:** HIGH. **Severity akhir:** INFORMATIONAL (catatan).
- **Lokasi terverifikasi:** `Cargo.lock:298`, `:1120`, `:1384`, `:1652`; `Cargo.toml:52-53`.
- **Alasan:** `cargo audit` direproduksi: RUSTSEC-2023-0071, RUSTSEC-2026-0459, RUSTSEC-2026-0543, RUSTSEC-2024-0436. `cargo tree -i` untuk
  feature `postgres` dan target musl tidak menemukan keempat crate, jadi kode rentannya tidak ikut dibangun. Tidak adanya catatan
  pengecualian bukan deficiency: gate proyek adalah cargo-deny, bukan cargo-audit.
- **Belum diketahui:** apakah cargo-deny 0.22.3 menandainya; alat itu tidak tersedia. Lihat run CI terakhir.
- **Penilaian remediasi:** satu catatan dokumentasi cukup. Jangan menambahkan `ignore` tanpa kebutuhan.
- **Patchable:** tidak perlu.

### A07-4 — Dependency langsung yang tidak dipakai

- **Verdict:** VERIFIED. **Confidence:** HIGH. **Severity akhir:** INFORMATIONAL.
- **Lokasi terverifikasi:** `Cargo.toml:35`, `:42`, `:61`, `:62`; `src/auth.rs:11`, `:18`.
- **Alasan:** satu-satunya pemakaian adalah alias mati `_HmacSha512`. Setelah keempat deklarasi dan dua baris itu dihapus di salinan,
  31 unit, 39 contract, dan 6 compatibility test lulus. V14.2.2 cocok.
- **Penilaian remediasi:** benar. `Cargo.lock` wajib ikut diperbarui. Feature `oracle` tidak dibangun; `grep` tidak menemukan pemakaian di sana.
- **Patchable:** yes.

## Agent 05

### A05-1 — TLS database oportunistik tanpa verifikasi

- **Verdict:** VERIFIED. **Confidence:** HIGH untuk perilaku, MEDIUM untuk paparan. **Severity akhir:** MEDIUM.
- **Lokasi terverifikasi:** `src/db/postgres_impl.rs:76`, `:118-143`; `examples/migrate_postgres.rs:9-16`; `docs/RAILWAY.md:34-36`;
  sqlx-postgres 0.8.6 `connection/tls.rs`, `options/mod.rs`; sqlx-core 0.8.6 `tls_rustls.rs`.
- **Alasan:** server tiruan di localhost yang menjawab `N` lalu meminta `CleartextPassword` menerima password tiruan dari binary HEAD dalam plaintext.
  Dengan `sslmode=require` klien berhenti. `PGSSLMODE` yang salah ketik diabaikan dan API tetap berjalan; nilai salah di URL ditolak saat startup.
  Dari source, `Require` memakai verifier yang menerima sertifikat apa pun.
- **Kontrol kompensasi:** URL private Railway dan jaringan Compose; `SECURITY.md:64` meminta kebijakan sertifikat diperiksa. Pemicu memerlukan
  posisi aktif di jalur jaringan, terutama pada topologi lintas project. Topologi produksi tidak diketahui. V9.2.1 dan V9.2.2 cocok.
- **Penilaian remediasi:** benar bahwa default ketat akan memutus Compose: `require` dan `verify-full` gagal terhadap server tanpa TLS (diuji).
  `verify-full` untuk `DATABASE_PUBLIC_URL` belum tentu berhasil, karena CA dan hostname sertifikat Railway harus diperiksa dahulu; bila hostname
  tidak cocok, `verify-ca` dengan `PGSSLROOTCERT` adalah alternatif. `require` hanya mencegah plaintext, tidak mengautentikasi server.
- **Patchable:** partial. Peringatan startup (`get_ssl_mode()` tersedia di SQLx), opsi menolak start, dan dokumentasi dapat dipatch. Nilai produksi tidak.

### A05-2 — Runtime memakai superuser

- **Verdict:** VERIFIED. **Confidence:** HIGH untuk Compose. **Severity akhir:** LOW.
- **Lokasi terverifikasi:** `compose.yaml:7`, `:26`; `compose.latest.yaml:7`, `:26`; `compose.1.0.0.yaml:7`, `:26`; `compose.postgres.yaml:6`, `:31`;
  `src/db/postgres_impl.rs:89-94`.
- **Kontrol kompensasi:** nilai SQL di-bind, database tidak terbuka ke jaringan, dan `POSTGRES_AUTO_MIGRATE=false` tersedia.
- **Alasan:** user yang sama dipakai untuk inisialisasi dan runtime. Status superuser berasal dari perilaku image resmi, bukan dari repo.
  Dampaknya hanya muncul setelah kompromi lain. V1.2.2 cocok; V1.2.1 (akun sistem operasi) kurang tepat.
- **Penilaian remediasi:** benar secara umum. Role runtime memerlukan `UPDATE` pada tabel yang dikunci dengan `FOR UPDATE`/`FOR SHARE`, dan `SELECT`
  pada semua tabel yang divalidasi saat startup. Kumpulan GRANT belum diuji. Init script tidak berjalan pada volume lama.
- **Patchable:** partial. Dokumentasi atau init script untuk volume baru dapat dipatch; database yang sudah ada dan Railway perlu langkah manual.

### A05-4 — Keunikan email master tidak ditegakkan database

- **Verdict:** VERIFIED (hardening). **Confidence:** HIGH. **Severity akhir:** INFORMATIONAL (turun dari LOW).
- **Lokasi terverifikasi:** `migrations/postgres/0001_initial.sql:51`; `src/db/postgres_impl.rs:595-600`, `:687`, `:1131-1132`.
- **Kontrol kompensasi:** advisory lock dan pemeriksaan konflik; `change_password` menolak ID revisi, sehingga email lama tidak dapat kembali ke master lewat jalur itu.
- **Alasan:** dampaknya terbukti: dengan duplikat yang disisipkan lewat SQL, satu aktif dan satu tidak aktif, user aktif menerima akun milik duplikat pada
  `GET /api/v1/akunkeuangan`. Tidak ada jalur API yang ditemukan untuk membuat duplikat; hanya impor atau SQL manual. V4.2.1 cukup dekat; V1.2.2 tidak cocok.
- **Penilaian remediasi:** indeks unik parsial diuji: 8 dari 9 integration test lulus. Satu yang gagal hanya karena
  `tests/postgres_repository.rs:114-121` mengharapkan tepat 4 migrasi, jadi angka itu harus ikut diubah. Bila produksi sudah punya duplikat,
  migrasi gagal dan API tidak start; pemilik harus memeriksa data dahulu.
- **Patchable:** yes, migrasi baru dan pembaruan test.

### A05-6 — Backup dan enkripsi at-rest

- **Verdict:** NEEDS MANUAL REVIEW. **Confidence:** MEDIUM. **Severity akhir:** INFORMATIONAL.
- **Lokasi terverifikasi:** `SECURITY.md:50`, `:64`; `README.md:45-46`; `docs/RAILWAY.md:103-104`.
- **Kontrol kompensasi:** dokumentasi meminta backup, uji restore, dan (`SECURITY.md:64`) peninjauan retensi backup, yang tidak disebut di temuan.
- **Alasan:** repo tidak menyebut enkripsi atau hak akses backup, tetapi kondisi sebenarnya ada di hosting. V8.1.5 dan V8.1.6 cocok.
- **Penilaian remediasi:** wajar sebagai checklist operator.
- **Patchable:** partial, hanya dokumentasi.

## Agent 06

### A06-03 — Placeholder sebagai kredensial lemah

- **Verdict:** VERIFIED. **Confidence:** HIGH. **Severity akhir:** LOW.
- **Lokasi terverifikasi:** `.env.postgres.example:5`, `:23`; `compose.postgres.yaml:7`, `:9`; `src/db/postgres_impl.rs:95-107`; `README.md:31`.
- **Kontrol kompensasi:** port database hanya di loopback; `.env.opensource.example` kosong dan ditolak Compose (diuji); nilai bootstrap di contoh kosong.
- **Alasan:** `docker compose config` menerima `.env.postgres.example` apa adanya, sehingga penjaga `:?` tidak berfungsi. Bagian bootstrap lebih lemah,
  karena operator harus sengaja mengisi password yang buruk. V2.10.2 dan V2.1.1 cocok.
- **Penilaian remediasi:** mengosongkan kedua password benar. **Koreksi:** menolak password pendek langsung di `from_env` dapat membuat service yang sehat
  gagal restart bila variable lama masih terisi, walaupun user sudah ada. Terapkan hanya saat user akan dibuat, atau cukup beri peringatan.
  Syarat `@` juga perlu hati-hati karena data lama memakai login tanpa `@` (`.env.postgres.example:11`).
- **Patchable:** yes; contoh env adalah patch paling aman.

### A06-04 — TLS database publik

- **Verdict:** DUPLICATE dari A05-1. **Confidence:** HIGH. **Severity akhir:** MEDIUM.
- Saran `sslmode=require` sebagai minimum sudah dimasukkan ke A05-1. Deteksi "host privat" rapuh; opsi konfigurasi eksplisit lebih jelas.
- **Patchable:** lihat A05-1.

### A06-05 — `compose.1.0.0.yaml` ke rilis lama

- **Verdict:** DUPLICATE dari A08-1. **Confidence:** MEDIUM. **Severity akhir:** HIGH. Kode terbukti dan diuji; isi image tidak. **Patchable:** lihat A08-1.

### A06-06 — `record-golden.sh`

- **Verdict:** VERIFIED. **Confidence:** HIGH. **Severity akhir:** LOW.
- **Lokasi terverifikasi:** `scripts/record-golden.sh:16`, `:22`, `:28`, `:31`, `:64-73`; `.gitignore:1-12`.
- **Kontrol kompensasi:** `golden/README.md` melarang rekaman produksi; default `BASE` adalah localhost; hanya alat developer.
- **Alasan:** password masuk ke URL dan argumen proses, bertentangan dengan `SECURITY.md:18-19`. `git check-ignore` tidak menemukan aturan untuk
  `golden/headers/` atau `users_list.json`. Komentar `:8` ("hanya data milik user yang login") tidak sesuai dengan `users_list`. V8.3.1 cocok.
- **Penilaian remediasi:** benar; form body didukung kedua endpoint login pada service Rust. Dukungan sistem Java lama tidak diuji.
- **Patchable:** yes, hanya skrip dan `.gitignore`.

### A06-07 — Port API di semua interface

- **Verdict:** DUPLICATE dari A08-5. **Confidence:** HIGH. **Severity akhir:** LOW. **Patchable:** lihat A08-5.

### A06-08 — `SHA256SUMS`

- **Verdict:** DUPLICATE dari A08-9. **Confidence:** HIGH. **Severity akhir:** INFORMATIONAL. **Patchable:** lihat A08-9.

## Keterbatasan

- Daemon Docker tidak tersedia: tidak ada build image, smoke test, atau Trivy. Compose hanya diperiksa dengan `docker compose config`.
- cargo-deny dan pipeline GitLab/GitHub tidak dijalankan.
- Pengujian memakai PostgreSQL 16, sedangkan target produksi adalah 17.
- Salinan source, target build, dan schema uji milik verifier sudah dihapus. Source repositori tidak diubah.
