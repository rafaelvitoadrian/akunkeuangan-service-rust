# 04 — Temuan Terverifikasi

40 temuan: 0 CRITICAL, 1 HIGH, 9 MEDIUM, 18 LOW, 12 INFORMATIONAL.
Nomor baris merujuk ke commit `562307e`. Rencana perbaikan, tes, dan estimasi ada di [06](06_REMEDIATION_PLAN.md).

## HIGH

### SEC-001 — Rilis 1.0.0 mendahului perbaikan otorisasi, tetapi versi di HEAD masih 1.0.0

- **Confidence:** MEDIUM. **Sumber:** A08-1 (duplikat: A06-05). **Komponen:** Rilis dan distribusi
- **Lokasi:** `Cargo.toml:3`, `README.md:35-44`, `compose.1.0.0.yaml:19`, `.github/workflows/ci.yml:65`
- **Akar masalah:** Tag `v1.0.0` menunjuk commit `422974d`, sebelum pemeriksaan pemilik dan hak admin ditambahkan. Perbaikannya masuk ke HEAD tanpa kenaikan versi.
- **Dampak:** Instance dari tag itu mengizinkan pengguna biasa mengganti password pengguna lain dan membaca akun pengguna lain. Keduanya direproduksi secara lokal pada kode tag tersebut.
- **Mitigasi yang ada:** Kode HEAD sudah benar. Isi image `1.0.0` di registry dan ada tidaknya instance yang berjalan tidak diperiksa.

## MEDIUM

### SEC-002 — Ganti password sendiri tidak meminta password lama

- **Confidence:** HIGH. **Sumber:** A01-1. **Komponen:** Autentikasi
- **Lokasi:** `src/api/routes.rs:209-226`, `src/models.rs:221-228`, `src/db/postgres_impl.rs:1083-1108`
- **Akar masalah:** DTO hanya memuat `identUser` dan `newPassword`; sesi yang sah dianggap cukup.
- **Dampak:** Pemegang token curian dapat mengambil alih akun secara permanen dan mengeluarkan pemilik aslinya.
- **Mitigasi yang ada:** Token berumur 120 menit; admin dapat mereset password.

### SEC-003 — Tidak ada panjang minimum password

- **Confidence:** HIGH. **Sumber:** A01-2. **Komponen:** Autentikasi
- **Lokasi:** `src/api/routes.rs:218`, `src/db/postgres_impl.rs:606`, `src/db/postgres_impl.rs:609`, `src/db/postgres_impl.rs:100-103`
- **Akar masalah:** Kode hanya menolak password kosong.
- **Dampak:** Password satu karakter diterima. Batas login 10 per menit per email tidak cukup melindungi password selemah itu.
- **Mitigasi yang ada:** Argon2id dan batas percobaan login.

### SEC-004 — Pihak anonim dapat menghabiskan kuota login semua pengguna

- **Confidence:** HIGH. **Sumber:** A01-3 (duplikat: A04-4). **Komponen:** Autentikasi dan ketersediaan
- **Lokasi:** `src/api/login_limit.rs:18`, `src/api/login_limit.rs:21`, `src/api/routes.rs:50`, `src/api/routes.rs:116`
- **Akar masalah:** Batas 300 per menit berlaku global tanpa membedakan sumber.
- **Dampak:** Sekitar 300 permintaan anonim per menit membuat semua login sah mendapat 429.
- **Mitigasi yang ada:** Kuota pulih tiap 60 detik; sesi aktif tetap berjalan; `SECURITY.md` menganjurkan batas di gateway.

### SEC-005 — TLS ke PostgreSQL bersifat oportunistik

- **Confidence:** HIGH. **Sumber:** A05-1 (duplikat: A06-04). **Komponen:** Koneksi database
- **Lokasi:** `src/db/postgres_impl.rs:76`, `docs/RAILWAY.md:34-36`
- **Akar masalah:** Tanpa `sslmode`, SQLx memakai `prefer` dan kembali ke koneksi polos bila server menolak TLS.
- **Dampak:** Pihak di jalur jaringan dapat membaca password database dan data keuangan. Uji lokal dengan server tiruan memperlihatkan password uji dikirim polos.
- **Mitigasi yang ada:** Jaringan privat Compose atau Railway mengurangi paparan.

### SEC-006 — Argon2 berjalan sambil menahan koneksi database dan row lock

- **Confidence:** HIGH. **Sumber:** A04-2 (duplikat: A01-5, A05-5). **Komponen:** Password dan pool koneksi
- **Lokasi:** `src/db/postgres_impl.rs:1085-1095`, `src/db/postgres_impl.rs:126-129`, `src/db/password.rs:6`
- **Akar masalah:** `encode` dipanggil setelah `pool.begin()`, padahal hanya ada dua slot Argon2.
- **Dampak:** Satu pengguna dengan 1.200 permintaan bersamaan menahan API bagi pengguna lain selama 28,8 detik.
- **Mitigasi yang ada:** Token gugur setelah perubahan pertama, tetapi permintaan yang sudah berjalan tetap selesai.

### SEC-007 — Teks tanpa batas panjang digandakan di setiap baris daftar

- **Confidence:** HIGH. **Sumber:** A04-1 (duplikat: A03-3). **Komponen:** API keuangan
- **Lokasi:** `src/db/postgres_impl.rs:473-489`, `src/db/postgres_impl.rs:697-699`, `src/db/postgres_impl.rs:823-827`, `src/db/postgres_impl.rs:885-901`
- **Akar masalah:** Akun dan kategori disalin ke tiap transaksi, sedangkan panjang teksnya tidak dibatasi.
- **Dampak:** Deskripsi 2 MB dengan 100 transaksi menghasilkan respons 200 MB dan RSS 430 MB dari satu GET.
- **Mitigasi yang ada:** Body maksimum 2 MiB; hanya data milik sendiri; akun dibuat admin.

### SEC-008 — Eksponen angka desimal tidak dibatasi

- **Confidence:** HIGH. **Sumber:** A03-2. **Komponen:** Parsing input
- **Lokasi:** `src/util/jackson_serde.rs:36-51`, `migrations/postgres/0001_initial.sql:79`
- **Akar masalah:** Nilai seperti `1e131071` diterima dan disimpan ringkas oleh PostgreSQL.
- **Dampak:** Delapan karakter input menjadi 131.072 digit di setiap baris respons. Lima puluh transaksi menghasilkan 19,7 MB.
- **Mitigasi yang ada:** Hanya data milik sendiri; PostgreSQL membatasi 131.072 digit.

### SEC-009 — Binding form berindeks mengalokasikan memori jauh di atas ukuran body

- **Confidence:** HIGH. **Sumber:** A03-1. **Komponen:** Parsing input
- **Lokasi:** `src/security.rs:293-302`, `src/api/security.rs:106-122`
- **Akar masalah:** Batas 256 berlaku per array, bukan untuk seluruh permintaan.
- **Dampak:** Body 400 KB memakai 369 MB, juga dari pengguna tanpa hak admin karena binding mendahului pemeriksaan hak.
- **Mitigasi yang ada:** Sesi sah wajib; body maksimum 2 MiB.

### SEC-010 — Identitas JSON bertingkat menyalin subtree di setiap level

- **Confidence:** HIGH. **Sumber:** A03-4. **Komponen:** Parsing input
- **Lokasi:** `src/util/jackson_serde.rs:104-111`
- **Akar masalah:** `value.clone()` dijalankan untuk setiap `id` atau `entityIdent`, termasuk yang bertingkat.
- **Dampak:** Body kecil dapat memakai CPU jauh lebih besar daripada body biasa berukuran sama.
- **Mitigasi yang ada:** Kedalaman JSON maksimum 128; body maksimum 2 MiB; sesi wajib.

## LOW

### SEC-011 — Waktu respons login membedakan akun yang ada

- **Confidence:** HIGH. **Sumber:** A01-4. **Komponen:** Autentikasi
- **Lokasi:** `src/db/postgres_impl.rs:30`, `src/db/postgres_impl.rs:33-45`
- **Akar masalah:** Argon2 hanya dijalankan bila akun aktif dan sudah memakai hash baru.
- **Dampak:** Email terdaftar dapat ditebak dari waktu respons (20,6 ms dibanding 0,2 ms di tingkat repository).
- **Mitigasi yang ada:** Pesan seragam; batas login global.

### SEC-012 — Tidak ada logout di server

- **Confidence:** HIGH. **Sumber:** A01-6. **Komponen:** Sesi
- **Lokasi:** `src/lib.rs:35-113`, `src/auth.rs:78`
- **Akar masalah:** Tidak ada endpoint yang memutar `session_version` atas permintaan pengguna.
- **Dampak:** Token yang bocor berlaku sampai 120 menit setelah pengguna merasa sudah keluar.
- **Mitigasi yang ada:** Umur token 120 menit; ganti password mencabut semua token.

### SEC-013 — Administrator terakhir dapat mengunci sistem

- **Confidence:** HIGH. **Sumber:** A02-01. **Komponen:** Otorisasi
- **Lokasi:** `src/db/postgres_impl.rs:989-998`, `src/db/postgres_security.rs:283-329`, `src/db/postgres_impl.rs:949-976`
- **Akar masalah:** Tidak ada pemeriksaan bahwa masih ada admin efektif setelah perubahan.
- **Dampak:** Kesalahan admin, atau dua admin yang saling mencabut hak, membuat sistem tanpa admin.
- **Mitigasi yang ada:** Admin tidak dapat menghapus dirinya; operator dapat memulihkan lewat variabel lingkungan.

### SEC-014 — Seluruh revisi pengguna dibaca pada permintaan pengguna biasa

- **Confidence:** HIGH. **Sumber:** A04-3. **Komponen:** API pengguna
- **Lokasi:** `src/db/postgres_impl.rs:327-330`, `src/db/postgres_security_graph.rs:22-28`, `src/api/security.rs:46`, `src/api/routes.rs:183`
- **Akar masalah:** `raw_users` memuat semua baris, termasuk revisi yang tidak pernah dirujuk.
- **Dampak:** Biaya setiap permintaan naik seiring jumlah revisi (96 ms pada 5.000 baris).
- **Mitigasi yang ada:** Hash tidak dikirim ke klien; biayanya kecil pada ukuran wajar.

### SEC-015 — Tidak ada batas waktu statement dan header

- **Confidence:** HIGH. **Sumber:** A04-5. **Komponen:** Ketersediaan
- **Lokasi:** `src/db/postgres_impl.rs:126-141`, `src/main.rs:51`
- **Akar masalah:** `statement_timeout` bernilai 0 dan `axum::serve` tidak memiliki batas waktu header.
- **Dampak:** Statement yang macet menahan koneksi pool; klien lambat menahan soket.
- **Mitigasi yang ada:** `acquire_timeout` 30 detik; edge mungkin menutup koneksi lambat.

### SEC-016 — Daftar tanpa pagination

- **Confidence:** HIGH. **Sumber:** A04-6. **Komponen:** API keuangan
- **Lokasi:** `src/db/postgres_impl.rs:430-432`, `src/db/postgres_impl.rs:1162-1164`, `src/api/routes.rs:500-502`
- **Akar masalah:** Kontrak lama mengembalikan daftar penuh.
- **Dampak:** 100.000 transaksi menghasilkan 143 MB dan RSS 324 MB untuk satu permintaan.
- **Mitigasi yang ada:** Hanya data milik sendiri; dukungan gzip.

### SEC-017 — API memakai superuser PostgreSQL di Compose

- **Confidence:** HIGH. **Sumber:** A05-2 (duplikat: A08-6). **Komponen:** Database
- **Lokasi:** `compose.yaml:7`, `compose.yaml:26`, `compose.latest.yaml:7`, `compose.postgres.yaml:6`
- **Akar masalah:** `POSTGRES_USER` image resmi adalah superuser dan dipakai langsung oleh API.
- **Dampak:** Bila API dikuasai penyerang, dampaknya meluas ke seluruh server database.
- **Mitigasi yang ada:** Query memakai bind; database tidak dibuka ke jaringan luar.

### SEC-018 — Menyunting revisi lama menghidupkan kembali password lama

- **Confidence:** HIGH. **Sumber:** A05-3 (duplikat: A01-8). **Komponen:** Password
- **Lokasi:** `src/db/postgres_impl.rs:612-614`, `src/db/postgres_lifecycle.rs:251-256`
- **Akar masalah:** `save_user` menyalin kredensial dari revisi yang disunting, bukan dari baris master.
- **Dampak:** Password yang sudah diganti dapat berlaku kembali tanpa peringatan.
- **Mitigasi yang ada:** Hanya admin level 4 dengan urutan yang tidak biasa.

### SEC-019 — Variabel bootstrap yang tertinggal membuat ulang administrator

- **Confidence:** HIGH. **Sumber:** A06-01 (duplikat: A01-7). **Komponen:** Bootstrap
- **Lokasi:** `src/db/postgres_impl.rs:95-107`, `src/db/postgres_impl.rs:188-211`
- **Akar masalah:** Pemeriksaan keberadaan hanya melihat email master saat ini.
- **Dampak:** Setelah email admin diubah, restart membuat admin baru dengan password awal.
- **Mitigasi yang ada:** Dokumentasi meminta variabel dihapus.

### SEC-020 — Hak administrator diberikan ulang pada setiap startup

- **Confidence:** HIGH. **Sumber:** A06-02. **Komponen:** Bootstrap
- **Lokasi:** `src/db/postgres_impl.rs:109-113`, `src/db/postgres_security.rs:199-216`
- **Akar masalah:** `POSTGRES_BOOTSTRAP_ADMIN_EMAIL` diproses setiap kali service start.
- **Dampak:** Hak yang sudah dicabut kembali setelah restart.
- **Mitigasi yang ada:** Dokumentasi meminta variabel dikosongkan.

### SEC-021 — Contoh konfigurasi berisi password yang dapat dipakai

- **Confidence:** HIGH. **Sumber:** A06-03. **Komponen:** Konfigurasi
- **Lokasi:** `.env.postgres.example:5`, `.env.postgres.example:23`
- **Akar masalah:** Placeholder adalah nilai yang sah, sehingga database berjalan dengan password yang diketahui umum.
- **Dampak:** Akses database dengan password contoh bila operator lupa menggantinya.
- **Mitigasi yang ada:** Port database Compose hanya terbuka di loopback.

### SEC-022 — Skrip perekam fixture membocorkan password dan menulis data nyata ke path terlacak

- **Confidence:** HIGH. **Sumber:** A06-06. **Komponen:** Alat pengembang
- **Lokasi:** `scripts/record-golden.sh:16`, `scripts/record-golden.sh:28`, `scripts/record-golden.sh:31`
- **Akar masalah:** Password masuk ke URL dan argumen proses; keluaran ditulis ke `golden/`.
- **Dampak:** Password terbaca di log atau daftar proses, dan data nyata dapat ikut ter-commit.
- **Mitigasi yang ada:** `golden/README.md` melarang rekaman produksi.

### SEC-023 — GitLab menerbitkan image tanpa pemeriksaan RustSec dan Trivy

- **Confidence:** HIGH. **Sumber:** A08-2 (duplikat: A07-1). **Komponen:** CI/CD
- **Lokasi:** `.gitlab-ci.yml:26-39`, `.gitlab-ci.yml:62-70`
- **Akar masalah:** Pemeriksaan hanya dipasang di GitHub Actions, sedangkan image diterbitkan GitLab.
- **Dampak:** Image dengan advisory yang sudah diketahui dapat terbit.
- **Mitigasi yang ada:** GitHub Actions menjalankan kedua pemeriksaan pada source yang sama.

### SEC-024 — `Dockerfile.postgres` tertinggal dari Dockerfile utama

- **Confidence:** HIGH. **Sumber:** A08-3. **Komponen:** Container
- **Lokasi:** `Dockerfile.postgres:20`, `compose.postgres.yaml:23`, `compose.postgres.external.yaml:8`
- **Akar masalah:** Dua Dockerfile dipelihara terpisah dan hanya satu yang dipindai.
- **Dampak:** Compose lokal memakai image dasar yang tidak dipatok dan tidak dipindai.
- **Mitigasi yang ada:** Hanya memengaruhi build lokal.

### SEC-025 — Compose membuka API HTTP di semua interface

- **Confidence:** HIGH. **Sumber:** A08-5 (duplikat: A06-07). **Komponen:** Container
- **Lokasi:** `compose.yaml:38`, `compose.latest.yaml:38`, `compose.1.0.0.yaml:38`, `compose.postgres.yaml:41`, `compose.postgres.external.yaml:16`, `compose.gitlab-postgres.yaml:13`
- **Akar masalah:** Port dipublikasikan tanpa alamat host.
- **Dampak:** Token dan password melintas tanpa enkripsi di jaringan yang dapat mencapai host.
- **Mitigasi yang ada:** Anjuran HTTPS di `SECURITY.md`.

### SEC-026 — Railway CLI dipasang tanpa verifikasi integritas

- **Confidence:** MEDIUM. **Sumber:** A08-7. **Komponen:** CI/CD
- **Lokasi:** `.github/workflows/ci.yml:97-102`
- **Akar masalah:** `npm install --global` memasang paket yang mengunduh binary, tanpa checksum di repositori.
- **Dampak:** Paket yang disusupi berjalan di job yang memegang `RAILWAY_TOKEN`.
- **Mitigasi yang ada:** Versi dipatok; token hanya diberikan pada langkah tertentu.

### SEC-027 — Peristiwa keamanan tidak mencatat pelaku dan target

- **Confidence:** HIGH. **Sumber:** A10-1 (duplikat: A02-03 (bagian profile)). **Komponen:** Logging
- **Lokasi:** `src/api/request_log.rs:7-8`, `src/api/routes.rs:50-52`, `src/api/routes.rs:64-67`, `src/api/routes.rs:126-130`, `src/api/security.rs:29-35`
- **Akar masalah:** Log hanya memuat request ID, method, dan template path.
- **Dampak:** Login gagal, penolakan hak, dan perubahan role tidak dapat dikaitkan dengan seseorang.
- **Mitigasi yang ada:** Tabel `users` dan `userrole` menyimpan pengubah terakhir.

### SEC-028 — Reset password tercatat atas nama administrator yang salah

- **Confidence:** HIGH. **Sumber:** A10-2 (duplikat: A02-03). **Komponen:** Jejak audit
- **Lokasi:** `src/db/postgres_impl.rs:1083-1108`, `src/api/routes.rs:221-226`
- **Akar masalah:** `change_password` tidak menerima pelaku dan mempertahankan nilai lama.
- **Dampak:** Database menunjuk admin sebelumnya sebagai pelaku reset.
- **Mitigasi yang ada:** Revisi dan waktu perubahan tersimpan.

## INFORMATIONAL

### SEC-029 — Pemberian hak admin melaporkan sukses walau tidak berpengaruh

- **Confidence:** HIGH. **Sumber:** A02-02. **Komponen:** Bootstrap
- **Lokasi:** `src/db/postgres_security.rs:340-350`, `src/db/postgres_impl.rs:109-112`
- **Akar masalah:** Grant tidak memeriksa hasil akhirnya.
- **Dampak:** Operator mengira pemulihan admin berhasil.
- **Mitigasi yang ada:** Sistem gagal ke arah aman.

### SEC-030 — Status respons membedakan akun milik orang lain dari akun yang tidak ada

- **Confidence:** HIGH. **Sumber:** A02-04. **Komponen:** Otorisasi
- **Lokasi:** `src/db/postgres_impl.rs:668-671`
- **Akar masalah:** Validasi lifecycle berjalan sebelum pemeriksaan pemilik.
- **Dampak:** Pengguna dapat mengetahui bahwa suatu ID akun ada.
- **Mitigasi yang ada:** ID berurutan; tidak ada data yang dikembalikan.

### SEC-031 — Backend selain PostgreSQL tidak memeriksa hak

- **Confidence:** HIGH. **Sumber:** A02-07. **Komponen:** Arsitektur
- **Lokasi:** `src/db/mod.rs:42-44`, `src/db/mod.rs:85-89`
- **Akar masalah:** Implementasi default pada trait mengizinkan semua pemanggil.
- **Dampak:** Bila backend Oracle diekspos, setiap pengguna dapat memakai endpoint admin.
- **Mitigasi yang ada:** Oracle dan memory dinyatakan di luar cakupan produksi.

### SEC-032 — Karakter NUL dan nilai di luar rentang menghasilkan 500

- **Confidence:** HIGH. **Sumber:** A03-5. **Komponen:** Penanganan error
- **Lokasi:** `src/api/routes.rs:42`, `src/api/routes.rs:109`, `src/api/security.rs:37-41`, `src/api/routes.rs:535`
- **Akar masalah:** Kesalahan data PostgreSQL (SQLSTATE kelas 22) tidak dipetakan.
- **Dampak:** Kesalahan klien tampak sebagai gangguan server dan mengotori pemantauan.
- **Mitigasi yang ada:** Respons tidak membocorkan detail.

### SEC-033 — Keunikan email master tidak ditegakkan database

- **Confidence:** HIGH. **Sumber:** A05-4. **Komponen:** Database
- **Lokasi:** `migrations/postgres/0001_initial.sql:51`, `src/db/postgres_impl.rs:595-600`
- **Akar masalah:** Indeks email tidak unik; keunikan hanya dijaga aplikasi.
- **Dampak:** Penulisan di luar aplikasi dapat membuat duplikat, dan login kedua akun itu gagal.
- **Mitigasi yang ada:** Advisory lock per email pada jalur aplikasi.

### SEC-034 — Empat dependency langsung tidak dipakai

- **Confidence:** HIGH. **Sumber:** A07-4. **Komponen:** Dependency
- **Lokasi:** `Cargo.toml:35`, `Cargo.toml:42`, `Cargo.toml:61-62`, `src/auth.rs:11`
- **Akar masalah:** Sisa kode lama.
- **Dampak:** Permukaan supply chain lebih besar daripada yang dibutuhkan.
- **Mitigasi yang ada:** RustSec memeriksa lockfile.

### SEC-035 — Beberapa image dirujuk dengan tag yang dapat berubah

- **Confidence:** HIGH. **Sumber:** A08-4. **Komponen:** Container
- **Lokasi:** `Dockerfile:3`, `.gitlab-ci.yml:27`, `.gitlab-ci.yml:44`, `compose.yaml:4`, `.github/workflows/ci.yml:24`
- **Akar masalah:** Tag dipakai tanpa digest.
- **Dampak:** Build yang sama dapat memakai isi image yang berbeda.
- **Mitigasi yang ada:** Image runtime utama sudah dipatok digest.

### SEC-036 — Upload gagal pada Compose yang read-only

- **Confidence:** HIGH. **Sumber:** A08-8. **Komponen:** Container
- **Lokasi:** `compose.yaml:40-42`, `Dockerfile:41-42`, `src/api/upload.rs:157`
- **Akar masalah:** Filesystem read-only tanpa volume untuk `/app/uploads`.
- **Dampak:** Upload selalu gagal pada deployment Compose.
- **Mitigasi yang ada:** Gagal ke arah aman.

### SEC-037 — `SHA256SUMS` tidak sesuai dengan isi repositori

- **Confidence:** HIGH. **Sumber:** A08-9 (duplikat: A06-08). **Komponen:** Rilis
- **Lokasi:** `SHA256SUMS:1`, `docs/OPEN-SOURCE-RELEASE.md:21`
- **Akar masalah:** Manifest dibuat untuk snapshot 1.0.0 dan tidak diperbarui.
- **Dampak:** Pemeriksaan integritas gagal pada checkout yang sah, sehingga peringatannya diabaikan.
- **Mitigasi yang ada:** Git menyimpan integritas source.

### SEC-038 — Penyebab error 500 tidak dicatat

- **Confidence:** HIGH. **Sumber:** A10-3. **Komponen:** Logging
- **Lokasi:** `src/api/routes.rs:163`, `src/api/routes.rs:185`, `src/api/security.rs:42`, `src/api/auth_middleware.rs:48`
- **Akar masalah:** `Err(_)` membuang error.
- **Dampak:** Gangguan database dan serangan sulit dibedakan saat insiden.
- **Mitigasi yang ada:** Request ID dan status tercatat.

### SEC-039 — Pengguna biasa menerima identitas administrator pengubah terakhir

- **Confidence:** MEDIUM. **Sumber:** A10-4. **Komponen:** Privasi
- **Lokasi:** `src/api/routes.rs:176-183`, `src/db/postgres_security_graph.rs:193-207`
- **Akar masalah:** DTO lama menyertakan objek `lastUpdateUser`.
- **Dampak:** Nama dan email admin terlihat oleh pengguna yang datanya ia ubah.
- **Mitigasi yang ada:** Field kredensial selalu `null`.

### SEC-040 — File log dibuat dengan izin default

- **Confidence:** HIGH. **Sumber:** A10-5. **Komponen:** Logging
- **Lokasi:** `src/util/logging.rs:29-33`
- **Akar masalah:** `OpenOptions` memakai umask proses.
- **Dampak:** Pengguna lokal lain dapat membaca log.
- **Mitigasi yang ada:** Log produksi memakai stdout.
