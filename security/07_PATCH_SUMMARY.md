# 07 — Ringkasan Patch

33 patch individual dan satu patch gabungan, semuanya terhadap commit `562307e`. Source asli tidak diubah.
Setiap patch lolos `git apply --check`, dapat dipasang, dan dapat dibalik hingga pohon kerja kembali bersih.

## Pilih salah satu

- **Patch gabungan** (`ALL_SECURITY_FIXES.patch`, 38 file) memuat semua perbaikan **kecuali SEC-033**. Ini pilihan yang disarankan.
- **Patch individual** cocok bila Anda hanya ingin beberapa perbaikan. Beberapa patch mengubah baris yang sama, sehingga memasang
  semuanya berurutan akan bentrok pada SEC-003, 004, 021, 028, 029, 030, dan 038. `git apply --3way` menyelesaikan sebagian,
  tetapi 021, 027, dan 034 tetap perlu diselesaikan manual.
- SEC-007 dan SEC-008 saling melengkapi: pasang keduanya.

## Periksa sebelum memasang

1. **SEC-007:** pastikan tidak ada teks lama di atas 4.000 karakter. Bila ada, PUT pada baris itu akan ditolak.

```sql
SELECT 'akun' AS tabel, max(greatest(length(name), length(description))) FROM akunkeuangan
UNION ALL SELECT 'kategori', max(length(category_name)) FROM category
UNION ALL SELECT 'transaksi', max(greatest(length(name), length(description), length(externalreference))) FROM transaksikeuangan;
```

2. **SEC-033:** pastikan query ini tidak mengembalikan baris. Bila ada, bereskan dahulu; jika tidak, service tidak akan start.

```sql
SELECT email, count(*) FROM users WHERE ident_master IS NULL AND email IS NOT NULL GROUP BY email HAVING count(*) > 1;
```

3. **SEC-003:** pastikan frontend menampilkan syarat 12 karakter.
4. **SEC-019:** kosongkan `POSTGRES_BOOTSTRAP_USER` dan `POSTGRES_BOOTSTRAP_ADMIN_EMAIL` sebelum upgrade.
5. **SEC-025:** isi `HOST_BIND` bila ada klien LAN atau reverse proxy di host lain.

## Daftar patch

| Patch | Temuan | Cakupan | File | Perubahan | Kompatibilitas |
| --- | --- | --- | --- | --- | --- |
| `SEC-001.patch` | SEC-001 | sebagian | `.github/workflows/ci.yml`, `CHANGELOG.md`, `Cargo.lock`, `Cargo.toml`, `Dockerfile`, `Dockerfile.postgres`, `README.md`, `SECURITY.md`, `compose.1.0.0.yaml`, `docs/OPEN-SOURCE-RELEASE.md` | Menaikkan versi ke 1.0.1 dan memperingatkan pengguna agar tidak memakai 1.0.0 | Tidak mengubah API |
| `SEC-002.patch` | SEC-002 | sebagian | `SECURITY.md`, `compose.latest.yaml`, `compose.postgres.yaml`, `compose.yaml`, `src/api/routes.rs`, `src/config.rs`, `src/models.rs`, `tests/contract.rs` | Memverifikasi `currentPassword` bila dikirim; `REQUIRE_CURRENT_PASSWORD=true` mewajibkannya | Default tidak mengubah klien lama |
| `SEC-003.patch` | SEC-003 | lengkap | `SECURITY.md`, `src/api/routes.rs`, `src/auth.rs`, `src/db/postgres_impl.rs`, `tests/contract.rs`, `tests/postgres_repository.rs` | Password baru minimal 12 karakter | **Mengubah perilaku:** password baru yang pendek mendapat 400. Dua fixture tes diperpanjang |
| `SEC-004.patch` | SEC-004 | sebagian | `SECURITY.md`, `compose.latest.yaml`, `compose.postgres.yaml`, `compose.yaml`, `src/api/login_limit.rs`, `src/api/routes.rs` | Batas login 30 per menit per klien dari `LOGIN_CLIENT_IP_HEADER` | Tidak aktif sampai variabelnya diisi |
| `SEC-005.patch` | SEC-005 | sebagian | `.env.postgres.example`, `docs/RAILWAY.md`, `src/db/postgres_impl.rs` | Peringatan bila TLS tidak diwajibkan; `DATABASE_REQUIRE_TLS=true` menolak start | Default hanya menambah peringatan |
| `SEC-006.patch` | SEC-006 | sebagian | `src/db/postgres_impl.rs`, `tests/postgres_repository.rs` | Hash password dihitung sebelum mengambil koneksi | Tidak ada perubahan perilaku |
| `SEC-007.patch` | SEC-007 | lengkap | `src/db/postgres_impl.rs`, `tests/postgres_repository.rs` | Teks akun, kategori, dan transaksi dibatasi 4.000 karakter | **Mengubah perilaku:** teks lebih panjang mendapat 400. Periksa data lama dahulu |
| `SEC-008.patch` | SEC-008 | lengkap | `src/util/jackson_serde.rs` | Angka desimal dibatasi 38 digit bulat dan skala 38 | **Mengubah perilaku** hanya untuk angka di luar batas |
| `SEC-009.patch` | SEC-009 | lengkap | `src/security.rs` | Binding form dibatasi 65.536 elemen per permintaan | Form rapat yang sah tetap diterima |
| `SEC-010.patch` | SEC-010 | lengkap | `src/util/jackson_serde.rs` | Identitas JSON bertingkat dipindahkan, bukan disalin | Hasil normalisasi sama |
| `SEC-011.patch` | SEC-011 | lengkap | `src/db/password.rs`, `src/db/postgres_impl.rs`, `tests/postgres_repository.rs` | Jalur login gagal menjalankan Argon2 tiruan | Login gagal menjadi sedikit lebih lambat |
| `SEC-013.patch` | SEC-013 | sebagian | `src/db/postgres_impl.rs`, `src/db/postgres_security.rs`, `tests/postgres_repository.rs` | Menolak perubahan yang menyisakan nol administrator | **Mengubah perilaku:** kasus itu mendapat 409 |
| `SEC-014.patch` | SEC-014 | lengkap | `src/db/postgres_impl.rs`, `tests/postgres_repository.rs` | Hanya memuat baris pengguna yang diperlukan | Respons sama |
| `SEC-015.patch` | SEC-015 | sebagian | `src/db/postgres_impl.rs`, `tests/postgres_repository.rs` | `statement_timeout` 30 detik, kecuali untuk migrasi | Query di atas 30 detik kini gagal |
| `SEC-018.patch` | SEC-018 | sebagian | `src/db/postgres_impl.rs`, `tests/postgres_repository.rs` | Kredensial diambil dari master saat revisi lama disunting | Revisi pending tetap memakai kredensialnya |
| `SEC-019.patch` | SEC-019 | lengkap | `src/db/postgres_impl.rs`, `tests/postgres_repository.rs` | Bootstrap mengenali email yang pernah dipakai | Service menolak start bila kedua variabel bootstrap masih berisi email lama yang sudah diganti |
| `SEC-020.patch` | SEC-020 | sebagian | `src/db/postgres_impl.rs` | Peringatan bila hak admin diberikan ulang saat startup | Hanya log |
| `SEC-021.patch` | SEC-021 | lengkap | `.env.postgres.example` | Mengosongkan password contoh | Compose menolak start sampai password diisi |
| `SEC-022.patch` | SEC-022 | lengkap | `scripts/record-golden.sh` | Password tidak lagi masuk URL atau argumen proses; keluaran ke `.runtime/golden` | Lokasi keluaran skrip berubah |
| `SEC-023.patch` | SEC-023 | lengkap | `.gitlab-ci.yml` | Menambahkan RustSec dan Trivy di GitLab | Pipeline lebih lama dan gagal bila ada advisory |
| `SEC-024.patch` | SEC-024 | lengkap | `compose.postgres.external.yaml`, `compose.postgres.yaml` | Compose PostgreSQL memakai `Dockerfile` utama | Image dasar build lokal berubah |
| `SEC-025.patch` | SEC-025 | lengkap | `.env.opensource.example`, `.env.postgres.example`, `README.md`, `compose.1.0.0.yaml`, `compose.gitlab-postgres.yaml`, `compose.latest.yaml`, `compose.postgres.external.yaml`, `compose.postgres.yaml`, `compose.yaml` | API Compose hanya mendengarkan di 127.0.0.1 | **Mengubah default:** akses LAN perlu `HOST_BIND` |
| `SEC-027.patch` | SEC-027 | sebagian | `src/api/auth_middleware.rs`, `src/api/request_log.rs`, `src/api/routes.rs`, `src/api/security.rs`, `tests/contract.rs` | ID pelaku dan target pada log | Field log bertambah; tanpa email |
| `SEC-028.patch` | SEC-028 | lengkap | `src/api/routes.rs`, `src/db/mod.rs`, `src/db/postgres_impl.rs`, `tests/postgres_repository.rs` | Reset password mencatat pelaku yang benar | Isi `lastUpdateUser` kini benar |
| `SEC-029.patch` | SEC-029 | lengkap | `src/db/postgres_impl.rs` | Peringatan bila pemberian hak admin tidak berpengaruh | Hanya log |
| `SEC-030.patch` | SEC-030 | lengkap | `src/db/postgres_impl.rs`, `tests/postgres_repository.rs` | Akun milik orang lain selalu 404 | Status tertentu berubah dari 400/409 ke 404 |
| `SEC-031.patch` | SEC-031 | sebagian | `SECURITY.md`, `src/db/mod.rs` | Peringatan bahwa Oracle dan memory tidak memeriksa hak | Dokumentasi saja |
| `SEC-032.patch` | SEC-032 | lengkap | `src/api/routes.rs`, `src/api/security.rs`, `tests/postgres_repository.rs` | Teks yang tidak dapat disimpan menghasilkan 400 | Status berubah dari 500 ke 400 |
| `SEC-033.patch` | SEC-033 | lengkap | `migrations/postgres/202612290001_unique_master_email.sql`, `tests/postgres_repository.rs` | Indeks unik untuk email master | **Tidak ada di patch gabungan.** Migrasi gagal bila ada email ganda |
| `SEC-034.patch` | SEC-034 | lengkap | `Cargo.lock`, `Cargo.toml`, `src/auth.rs` | Menghapus empat dependency yang tidak dipakai | Tidak ada perubahan perilaku |
| `SEC-037.patch` | SEC-037 | sebagian | `docs/OPEN-SOURCE-RELEASE.md` | Menjelaskan cakupan `SHA256SUMS` | Dokumentasi saja |
| `SEC-038.patch` | SEC-038 | lengkap | `src/api/auth_middleware.rs`, `src/api/errors.rs`, `src/api/routes.rs`, `src/api/security.rs`, `tests/postgres_repository.rs` | Mencatat SQLSTATE, tabel, dan constraint pada error 500 | Log bertambah; tanpa nilai baris |
| `SEC-040.patch` | SEC-040 | lengkap | `src/util/logging.rs` | File log baru dibuat dengan mode 0600 | File lama tidak berubah |
| `ALL_SECURITY_FIXES.patch` | Semua kecuali SEC-033 | - | 38 file | Gabungan, ditambah catatan perubahan perilaku di `CHANGELOG.md` | Lihat baris masing-masing |

## Temuan tanpa patch

| Temuan | Alasan |
| --- | --- |
| SEC-012 — Tidak ada logout di server | Menambah endpoint publik memerlukan persetujuan pemilik, dan hanya berguna bila frontend memanggilnya. |
| SEC-016 — Daftar tanpa pagination | Tes yang ada menegaskan daftar penuh sebagai kontrak, jadi perubahan ini keputusan pemilik. |
| SEC-017 — API memakai superuser PostgreSQL di Compose | Kumpulan GRANT belum diuji, init script tidak berjalan pada volume lama, dan role Railway tidak diketahui. |
| SEC-026 — Railway CLI dipasang tanpa verifikasi integritas | Checksum harus diperoleh dan diperiksa pemilik; nilainya tidak boleh dikarang. |
| SEC-035 — Beberapa image dirujuk dengan tag yang dapat berubah | Digest harus diambil dari registry, yang tidak diakses. Tanpa pembaruan otomatis, digest membekukan patch keamanan. |
| SEC-036 — Upload gagal pada Compose yang read-only | Bukan masalah keamanan, dan perbaikannya perlu smoke test Docker yang tidak tersedia di sini. |
| SEC-039 — Pengguna biasa menerima identitas administrator pengubah terakhir | Mengubah isi respons lama; pemilik perlu memastikan frontend tidak menampilkannya. |

## Cara memasang

Jalankan dari akar repositori, pada branch baru dengan pohon kerja bersih.

```bash
sh security/tests/validate_patches.sh
```

```bash
git switch -c security-fixes 562307e
```

```bash
git apply --check security/patches/ALL_SECURITY_FIXES.patch
```

```bash
git apply security/patches/ALL_SECURITY_FIXES.patch
```

SEC-033 dapat dipasang sesudahnya, setelah pemeriksaan email ganda:

```bash
git apply security/patches/SEC-033.patch
```

## Cara membalik

Bila SEC-033 terpasang, balik lebih dahulu.

```bash
git apply -R security/patches/SEC-033.patch
```

```bash
git apply -R security/patches/ALL_SECURITY_FIXES.patch
```

Membalik source SEC-033 tidak membatalkan migrasi yang sudah berjalan. Dengan migrasi otomatis (default), service lama menolak start karena menemukan migrasi yang
tidak dikenalnya. Bila migrasi itu sudah berjalan di suatu database, buat migrasi baru untuk menghapus indeksnya, dan jangan
menghapus file migrasinya. Patch lain tidak mengubah skema database.
