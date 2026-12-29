# R2 — Tinjauan independen patch: input, operasional, dan rilis

Basis: commit `562307e`. Peninjau tidak menulis temuan maupun patch ini. Source repositori tidak diubah; semua uji dijalankan di salinan
kerja dengan database lokal sekali pakai.

**Hasil:** 18 patch ditinjau: 10 APPROVED, 8 APPROVED WITH NOTES, 0 REJECTED. `ALL_SECURITY_FIXES.patch`: APPROVED WITH NOTES.

## Ringkasan

| Patch | Verdict | Alasan singkat |
| --- | --- | --- |
| SEC-001 | APPROVED WITH NOTES | Versi konsisten dan tag 1.0.0 ditolak, tetapi satu dokumen masih menyuruh menjalankan 1.0.0 |
| SEC-004 | APPROVED WITH NOTES | Batas per klien benar; variabelnya tidak diteruskan oleh Compose, dan ada kode mati |
| SEC-007 | APPROVED WITH NOTES | Batas berlaku saat create dan update; komentar benchmark berpindah ke tes yang salah |
| SEC-008 | APPROVED | Batas benar untuk angka dan string, tanpa mengekspansi eksponen |
| SEC-009 | APPROVED WITH NOTES | Pengisian array renggang tertutup; form dengan objek bertingkat masih memakai sekitar 109 kali ukuran body |
| SEC-010 | APPROVED | Hasil sama; 16,4 detik menjadi 0,68 detik untuk body 1,7 MB (build debug) |
| SEC-021 | APPROVED | Compose menolak start saat password kosong |
| SEC-022 | APPROVED | Password tidak muncul di URL maupun argumen; keluaran diabaikan Git |
| SEC-023 | APPROVED WITH NOTES | Kedua pemeriksaan berjalan sebelum push; disarankan membuat kegagalan checksum lebih eksplisit |
| SEC-024 | APPROVED | Kedua file Compose memakai Dockerfile yang dipindai |
| SEC-025 | APPROVED | Keenam file Compose bind ke 127.0.0.1; `HOST_BIND` berfungsi |
| SEC-027 | APPROVED WITH NOTES | ID pelaku dan target tercatat tanpa data pribadi; `target_id` tercetak dua kali pada update |
| SEC-031 | APPROVED | Peringatan sesuai dengan perilaku default trait |
| SEC-032 | APPROVED WITH NOTES | Jalur utama benar, tetapi `/event/evententries` masih 500 untuk NUL; klaim "lengkap" belum tepat |
| SEC-034 | APPROVED | Tidak ada pemakaian tersisa; semua target dapat dikompilasi |
| SEC-037 | APPROVED | Pernyataannya benar: 35 file berbeda di checkout, 0 di tag |
| SEC-038 | APPROVED WITH NOTES | SQLSTATE tercatat tanpa nilai baris; 503 di middleware autentikasi masih tanpa sebab |
| SEC-040 | APPROVED | File baru bermode 0600 dan tetap append |
| ALL_SECURITY_FIXES | APPROVED WITH NOTES | Sama dengan gabungan patch tanpa SEC-033; mewarisi catatan di atas |

## Rincian catatan

Tidak ada catatan yang membuka celah baru. Empat catatan pertama layak diperbaiki sebelum rilis.

### SEC-032 — satu jalur NUL tertinggal
`GET /event/evententries?eventId=a%00b` oleh admin tetap menghasilkan 500 (SQLSTATE 22021), karena handler ini tidak memakai `failure()`.
Jalur lain yang dicoba (`getUserRoles`, role, nama dan email pengguna, nama akun, tanggal di luar rentang) sudah 400.
- **Perbaikan:** di `src/api/routes.rs`, fungsi `event_entries`, ubah `params.get("eventId")` menjadi
  `params.get("eventId").filter(|v| !v.contains('\0'))`. Cara ini sama dengan jalur login dan tidak bertabrakan dengan SEC-038.
- Tambahkan kasus itu ke tes `unusable_text_is_a_client_error`. Bila tidak diperbaiki, ubah status di 06 menjadi "sebagian".

### SEC-038 — gangguan database paling sering muncul sebagai 503 tanpa sebab
Middleware autentikasi membaca database lebih dulu. Saat tabel `users` dibuat tidak tersedia, respons 503 tercatat tanpa SQLSTATE.
Padahal dampak di 06 menyebut gangguan database.
- **Perbaikan:** `src/api/auth_middleware.rs:48`, ganti `Err(_)` dengan `Err(error)` dan panggil
  `crate::api::errors::log_failure(&error)` sebelum mengembalikan 503. Sudah dicoba: SQLSTATE `42P01` tercatat dan respons tidak berubah.
- Baris ini menjadi konteks hunk SEC-027, jadi buat ulang patch SEC-027 atau catat urutannya, lalu buat ulang ALL.
- `src/api/upload.rs` juga mengubah kegagalan database menjadi 401 tanpa log. Cukup dicatat sebagai sisa.

### SEC-004 — variabel tidak sampai ke container
`LOGIN_CLIENT_IP_HEADER` di file env tidak berpengaruh pada `compose.yaml`, `compose.latest.yaml`, `compose.1.0.0.yaml`, dan
`compose.postgres.yaml`, karena file itu mendaftar variabel satu per satu. Operator dapat mengira batas per klien aktif.
- **Perbaikan:** tambahkan `LOGIN_CLIENT_IP_HEADER: ${LOGIN_CLIENT_IP_HEADER:-}` pada `environment` API di `compose.yaml`,
  `compose.latest.yaml`, dan `compose.postgres.yaml`. Nilai kosong sudah diperlakukan sebagai tidak aktif.
  Hal yang sama berlaku untuk `REQUIRE_CURRENT_PASSWORD` (SEC-002, di luar lingkup R2).
- **Kode mati:** `pub fn allow` tidak lagi dipanggil dan `Window::allow` hanya dipakai tes, sehingga muncul dua peringatan compiler baru.
  Hapus `pub fn allow` (baris 37 setelah patch) dan beri `#[cfg(test)]` pada `Window::allow` (baris 16).
- Alamat dengan port (`192.0.2.1:443`) tidak dikenali dan diam-diam kembali ke batas global. Sebutkan di `SECURITY.md` bahwa header harus
  berisi alamat tanpa port.

### SEC-001 — dokumen rilis masih menganjurkan 1.0.0
`docs/OPEN-SOURCE-RELEASE.md:75-76` masih berisi "Or pin 1.0.0" beserta perintah `up -d` dengan `compose.1.0.0.yaml`.
Ini berlawanan dengan README dan SECURITY.md yang baru. Hapus kedua baris itu atau ganti dengan larangan. Status "sebagian" jujur.

### SEC-007 — komentar dokumentasi salah tempat
Tes baru disisipkan di antara komentar `/// The benchmark owns a disposable schema...` dan fungsi benchmark-nya. Pindahkan tes baru ke atas
komentar itu di `tests/postgres_repository.rs:178` agar komentar tetap menempel pada
`large_transaction_list_preserves_complete_legacy_response`. Berlaku juga pada `tests/SEC-007_tests.patch` dan ALL.

### SEC-009 — sisa pemakaian memori
| Body | Sebelum | Sesudah |
| --- | --- | --- |
| Form renggang bertingkat, 400 KiB | 337 MiB | 4 MiB |
| Form array bertingkat, 2 MiB | 178 MiB | 19 MiB |
| Form objek bertingkat, 2 MiB | 218 MiB | 218 MiB |
| JSON biasa bertingkat, 2 MiB (pembanding) | 141 MiB | 141 MiB |

Akar masalah yang ditulis (batas per array) memang selesai. Sisanya setara dengan JSON biasa dan dibatasi oleh ukuran body, tetapi perlu
disebut di 06. Binding juga masih mendahului pemeriksaan hak.

### SEC-023 — kegagalan checksum
Dalam simulasi lokal (`errexit`, `pipefail`, dan `eval` seperti runner bash), perintah yang gagal menghentikan blok.
Perilaku pada GitLab runner sebenarnya tidak diuji. Agar tidak bergantung pada runner, tulis `set -eu` sebagai baris pertama blok multi-baris
itu, atau pecah menjadi beberapa item `script`. Urutan build, scan, smoke test, lalu push sudah benar.

### SEC-027 — nilai ganda
Update role dan profile mencetak `target_id=2 target_id=2`, karena `write` mencatat sebelum dan sesudah operasi. Tidak salah, tetapi dapat
mengganggu parser log. Di `src/api/security.rs`, catat hasil hanya bila `target` bernilai `None`. Login yang ditolak karena kuota juga tidak
memuat target.

## ALL_SECURITY_FIXES.patch

Perbandingan baris yang ditambah dan dihapus per file terhadap gabungan semua patch selain SEC-033 hanya menemukan dua perbedaan:
tiga baris tambahan di `CHANGELOG.md` (satu butir perubahan perilaku, isinya benar) dan satu baris kosong di `src/auth.rs` tempat SEC-003
bertemu SEC-034. Tidak ada perubahan yang tidak berkaitan, dan migrasi SEC-033 tidak ikut.

## Yang dijalankan

| Pemeriksaan | Hasil |
| --- | --- |
| `validate_patches.sh` | Semua patch OK, termasuk SEC-033 di atas ALL |
| ALL: `--lib`, `--test contract`, `--test request_compatibility` | 39, 42, dan 6 lulus |
| ALL: tes PostgreSQL | 21 lulus |
| Tes saja pada kode asli: SEC-007, 008, 009, 010, 027, 032 | Semuanya gagal, sesuai harapan |
| Kompilasi SEC-004, 027, 032, 034, 038, 040 secara terpisah | Berhasil; peringatan baru hanya pada SEC-004 |
| `docker compose config` pada enam file | `host_ip` 127.0.0.1 secara default; `HOST_BIND` mengubahnya; password kosong ditolak |
| `record-golden.sh` terhadap server tiruan | Password khusus terkirim utuh lewat body; tidak ada di URL |
| `publish-postgres-image.sh --check` dengan SEC-001 | Tag v1.0.1 diterima, v1.0.0 ditolak |
| Probe HTTP, log, dan memori buatan sendiri | Lihat rincian di atas |

## Ketidakpastian yang tersisa

- Build image, Trivy, RustSec, dan pipeline GitLab tidak dijalankan: tidak ada daemon Docker, runner, atau akses jaringan.
- Feature `oracle` tidak dikompilasi; untuk SEC-034 hanya dilakukan pencarian teks dan pemeriksaan lockfile.
- Data produksi tidak diperiksa. Baris lama dengan teks di atas 4.000 karakter atau angka di atas 38 digit akan ditolak saat PUT.
- Tes SEC-004, 038, dan 040 memanggil fungsi baru, sehingga tidak dijalankan pada kode asli; kegagalannya di sana belum dibuktikan.
- Tes waktu SEC-010 membandingkan rasio sehingga cukup stabil, tetapi secara teori dapat gagal pada runner yang sangat sibuk.
- Dua tes yang sengaja digagalkan pada kode asli meninggalkan schema `akun_test_*` di database uji lokal. Schema itu tidak dihapus karena
  tidak dapat dibedakan dari milik proses lain.

## Putaran kedua

Tujuh patch yang direvisi dan `ALL_SECURITY_FIXES.patch` dibaca ulang dan diuji pada clone baru dari `562307e`.
**Hasil:** semuanya APPROVED. Tidak ada perubahan wajib yang tersisa.

| Patch | Verdict | Bukti |
| --- | --- | --- |
| SEC-001 | APPROVED | Perintah menjalankan 1.0.0 di `docs/OPEN-SOURCE-RELEASE.md` diganti larangan |
| SEC-004 | APPROVED | Tidak ada peringatan compiler baru; variabel sampai ke container pada ketiga file Compose; syarat "tanpa port" tertulis |
| SEC-007 | APPROVED | Komentar benchmark kembali menempel pada fungsinya; tes lulus |
| SEC-023 | APPROVED | `set -eu` menjadi baris pertama blok; YAML valid. Runner GitLab tetap tidak diuji |
| SEC-027 | APPROVED | `target_id` tercetak satu kali pada create dan update, untuk role maupun profile |
| SEC-032 | APPROVED | `eventId` berisi NUL kini 400 dan nilai biasa tetap 200; klaim "lengkap" sesuai untuk jalur yang diuji |
| SEC-038 | APPROVED | 503 dari middleware mencatat SQLSTATE `42P01`; respons tidak berubah |
| ALL_SECURITY_FIXES | APPROVED | Sama dengan gabungan patch tanpa SEC-033, ditambah satu butir CHANGELOG |

### Yang dijalankan ulang

- `validate_patches.sh`: semua OK, kode keluar 0.
- Perbandingan baris ALL dengan gabungan patch: perbedaannya hanya tiga baris CHANGELOG (satu butir) dan satu baris kosong di `src/auth.rs`.
- ALL: `--lib` 39, `contract` 42, `request_compatibility` 6, dan PostgreSQL 21 tes lulus.
- SEC-004, 007, 027, 032, dan 038 masing-masing diterapkan sendiri: tes terkaitnya lulus.
- Tes SEC-032 gagal (500, bukan 400) bila filter `eventId` dihapus, jadi kasus baru itu benar-benar dijaga.
- Baris tes pada patch tes SEC-004, 007, 027, 032, dan 038 di folder `tests/` sama dengan yang ada di patch utamanya.
- `docker compose config` berhasil untuk keenam file.

### Sisa yang tidak menghalangi

- Tidak ada tes otomatis yang menjaga log 503 di middleware (SEC-038) atau `target_id` tunggal (SEC-027). Keduanya hanya dibuktikan dengan
  probe sementara.
- Catatan putaran pertama tentang `REQUIRE_CURRENT_PASSWORD` (SEC-002) juga sudah ditangani: tiga file Compose kini meneruskannya.
- Sisa pemakaian memori SEC-009 sudah dicatat di 06 dengan angka yang sama seperti hasil pengukuran R2.
