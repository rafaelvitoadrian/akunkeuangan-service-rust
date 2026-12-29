# AGENT 10 — Logging & Privacy

## 1. Ruang lingkup & file yang direview

Dibaca penuh: `src/util/logging.rs`, `src/api/request_log.rs`, `src/api/errors.rs`, `src/api/routes.rs`,
`src/api/security.rs`, `src/api/auth_middleware.rs`, `src/api/login_limit.rs`, `src/api/upload.rs`,
`src/api/health.rs`, `src/api/http_contract.rs`, `src/main.rs`, `src/lib.rs`, `src/config/local_env.rs`,
`src/db/postgres_security.rs`, `src/db/postgres_security_graph.rs`, `src/db/postgres_lifecycle.rs`,
`src/db/audit_gson.rs`, dan `SECURITY.md`. Dibaca sebagian: `src/db/postgres_impl.rs` (koneksi, login, user,
password, audit), `src/db/json_shape.rs`, `src/security.rs`, `src/config.rs`, `src/config/cors.rs`, migrasi
`0001` dan `202610200001`, compose, Dockerfile, serta `docs/RAILWAY.md`. Semua pemanggilan `tracing::` diperiksa
melalui grep.

Sebagian perilaku juga diamati dengan menjalankan binary debug secara lokal terhadap PostgreSQL disposable,
di schema sendiri yang sudah dihapus kembali. Semua data uji sintetis.

## 2. Kontrol yang sudah ada

- Setiap request di router utama mempunyai `request_id` UUID buatan server, dikembalikan di `x-request-id`
  (`src/api/request_log.rs:6-8,23`). Nilai `x-request-id` dari klien tidak dipakai.
- Path yang dicatat adalah template route (`MatchedPath`), bukan URI mentah, sehingga query string, ID, dan email
  tidak masuk log (`src/api/request_log.rs:8`).
- Log login hanya mencatat keberadaan parameter, bukan nilainya (`src/api/routes.rs:38-40,105-107`).
- `disable_statement_logging()` pada koneksi SQLx (`src/db/postgres_impl.rs:140`).
- Respons error ke klien generik, tanpa pesan database (`src/api/errors.rs:27-40`, `src/api/security.rs:42-43`,
  `src/api/health.rs`).
- `pwdHash`, `password`, `salt` selalu `null` pada model pengguna (`src/security.rs:187-189`) dan pada respons
  ganti password (`src/api/routes.rs:230-232`).
- Parser konfigurasi tidak mengulang nilai pada pesan error (`src/config/local_env.rs:27-38`) dan punya test untuk itu.

## 3. Temuan

### A10-1 — Peristiwa keamanan tidak dapat dikaitkan dengan pelaku dan target

- **Severity usulan:** MEDIUM
- **Confidence:** Tinggi (kode dan pengamatan lokal)
- **Lokasi:** `src/api/request_log.rs:7-8`; `src/api/routes.rs:50-52,64-67,116-118,126-130`;
  `src/api/security.rs:29-35`; `src/api/auth_middleware.rs:45-55`; `migrations/postgres/202610200001_security.sql:39-44`

**Bukti.** Satu-satunya field konteks pada log adalah request ID, method, dan template path:

```rust
let span = tracing::info_span!("http", request_id = %request_id,
    method = %req.method(), path = ...MatchedPath...);
```

| Peristiwa | Yang tercatat di log | Yang hilang |
| --- | --- | --- |
| Login gagal | `login rejected: invalid credentials` | akun yang dituju, sumber |
| Login berhasil | hanya `request completed status=200` | akun, sumber |
| Login dibatasi | hanya `request completed status=429` | akun, alasan (per email atau kuota global) |
| Hak admin ditolak | hanya `request completed status=406` | pelaku, fungsi, level yang diminta |
| Token ditolak | hanya `status=401` | alasan: tidak valid, atau `session_version` sudah dirotasi |
| Ganti/reset password, buat/ubah/hapus user | hanya status 200 | pelaku dan target |
| Role/profile dibuat, diubah, dihapus | hanya status 200 | pelaku dan target |

Database hanya menutup sebagian celah ini. `users` dan `userrole` menyimpan pengubah terakhir, tetapi
`permissionprofile`, `permissionprofile_userrole`, `useraccountpermissionprofile`, dan `userrolefunction` tidak
mempunyai kolom pelaku atau waktu. `DELETE FROM userrole` (`src/db/postgres_security.rs:306`) tidak
meninggalkan jejak. Pemberian `UserAccount` level 4 lewat perubahan profile karena itu tidak dapat ditelusuri dari
log maupun database.

**Akar masalah.** Identitas (`AuthUser`) baru tersedia di middleware `authenticate`, yang berada di dalam
`log_request`, dan tidak pernah dicatat ke span. Tidak ada titik log untuk hasil operasi keamanan.

**Dampak & pemicu.** Tidak memberi akses baru. Administrator, atau pemegang token administrator yang dicuri, dapat
mengubah hak akses tanpa jejak pelaku. Operator tidak dapat membedakan serangan pada satu akun dari serangan
menyebar, atau mengetahui akun yang terdampak.

**Mitigasi yang ada.** Request ID, status, dan waktu; log edge Railway mungkin memuat IP (tidak diverifikasi).
`README.md:20` menyatakan penulisan tabel audit **ditunda**, jadi tidak adanya tulisan ke `auditevententry` adalah
keputusan yang terdokumentasi. Ketiadaan identitas pada log aplikasi tidak didokumentasikan. `SECURITY.md:69`
justru menyebut "denial logs", padahal penolakan hanya tampak sebagai status 406 tanpa pelaku.

**Standar.** ASVS 4.0.3 V7.1.3, V7.1.4, V7.2.1, V7.2.2.

**Rekomendasi.** Kontrak API tidak berubah.

1. Tambahkan field kosong `actor_id` pada span, lalu isi di `authenticate` setelah sesi valid.
2. Tulis event terstruktur (`target: "security"`, field `event`, `actor_id`, `target_id`, `outcome`) untuk
   login berhasil/gagal/dibatasi, `AccessDenied`, ganti password, tulis/hapus user, serta tulis role/profile.
   Tulis event sukses setelah commit.
3. Gunakan ID numerik, bukan email, bila pengguna dikenal. Untuk login gagal, pakai HMAC email dengan kunci yang
   stabil. Bila email terpaksa dicatat, pakai format Debug (`?email`) dan batasi panjangnya, karena nilainya
   dikendalikan pengirim dan sekarang belum ada input pengguna di log (lihat bagian 4).
4. Catat IP klien hanya dari proxy tepercaya; jangan percaya `X-Forwarded-For` mentah.
5. Sesuaikan kalimat A09 di `SECURITY.md`.

### A10-2 — Reset password dicatat atas nama administrator yang salah

- **Severity usulan:** MEDIUM
- **Confidence:** Tinggi (direproduksi lokal)
- **Lokasi:** `src/db/postgres_impl.rs:1083-1104`; `src/api/routes.rs:221-226`; `src/db/mod.rs:131`;
  `src/db/postgres_lifecycle.rs:207-212,240-249`

**Bukti.** `change_password` tidak menerima identitas pelaku dan memakai ulang lifecycle lama:

```rust
fn change_password<'a>(&'a self, id: i64, new_password: &'a str) -> BoxFut<'a, Value> {
    ...
    let lc = load_lifecycle(&mut tx, "USERS", id).await?;   // last_update_user_ident lama
    ...
    lc_sql::persist(&mut tx, "USERS", "users_sequence", id, lc, fields, false).await?;
```

`persist` memperbarui `last_update_time` tetapi tidak `last_update_user_ident`. Pembanding: `converted_lifecycle`
mengisinya dengan benar (`src/db/postgres_impl.rs:539`), begitu juga `remove_user` (`:967-969`).

Pengamatan lokal: admin A (id 1) membuat user U. Admin B (id 3) mereset password U dan mendapat 200. Baris master
dan revisi baru berisi `ident_lastupdateuser = 1` dengan `lastupdatetime` saat reset. Respons API juga menyebut
`lastUpdateUserIdent: 1`.

**Akar masalah.** Parameter pelaku tidak diteruskan ke repository.

**Dampak & pemicu.** Setiap reset oleh pemegang `UserAccount` level 4, dan setiap pengguna yang mengganti password
sendiri, membuat catatan yang menunjuk orang lain. Karena log juga tidak memuat pelaku (A10-1), satu-satunya bukti
yang ada bersifat menyesatkan: B dapat mengambil alih akun U dan database menunjuk A.

**Masalah terkait.** `actor_ident` menelan error database (`src/api/routes.rs:583-585`, `.ok().flatten()`). Pada
`user_create` (`:201`) dan `user_update` (`:245`), kegagalan sesaat membuat perubahan tersimpan dengan
pelaku `NULL`, bukan ditolak.

**Mitigasi yang ada.** Revisi lama dan waktu perubahan tersimpan; sesi target dirotasi.

**Standar.** ASVS 4.0.3 V7.1.4, V7.2.2.

**Rekomendasi.** Tambahkan parameter pelaku pada `Repository::change_password`, isi
`lc.last_update_user_ident = Some(actor)` sebelum `persist`, dan tolak bila pelaku tidak dapat ditentukan. Bentuk
JSON tetap; hanya nilai `lastUpdateUserIdent` yang menjadi benar. Tambahkan test dua administrator. Ubah
`actor_ident` agar mengembalikan `Result`.

### A10-3 — Penyebab error dibuang, sehingga kegagalan tidak dapat didiagnosis

- **Severity usulan:** LOW
- **Confidence:** Tinggi (kode dan pengamatan lokal)
- **Lokasi:** `src/api/routes.rs:58-59,85-86,121-122,145-146,163-164,185-186,302-303,373-374,396-397,440-441,463-464,515-516,552-553`;
  `src/api/security.rs:42`; `src/api/auth_middleware.rs:48`; `src/api/health.rs:8-11`; `src/api/upload.rs:108,157-164`

**Bukti.**

```rust
Err(_) => {
    tracing::error!("request operation failed");
```

Dengan tabel yang sengaja diganti nama di schema uji:

- `/api/v1/category/lists` memberi 500 dan log hanya `request operation failed`, tanpa SQLSTATE atau nama relasi.
- `/admin` memberi 500 dan log hanya `security operation failed`.
- Kegagalan database saat pemeriksaan sesi memberi 503 tanpa pesan penyebab.
- `/health/ready` memberi 503 dan **tidak ada baris log sama sekali**, karena route itu berada di luar
  `log_request` (`src/lib.rs:124`).
- Upload mengubah error database pada `require_function` menjadi 401, sehingga gangguan tampak sebagai penolakan hak.
  Kegagalan tulis file memberi 500 tanpa penyebab.

**Akar masalah.** Kehati-hatian agar data tidak bocor diterapkan dengan membuang seluruh error, bukan menyaringnya.

**Dampak & pemicu.** Operasional: pool habis, timeout, schema tidak cocok, dan disk penuh tidak dapat dibedakan.
Pengguna tidak mendapat keuntungan langsung. Kegagalan otorisasi tetap fail-closed.

**Mitigasi yang ada.** Status, request ID, dan route tercatat; SQLx mencatat sendiri beberapa peringatan pool.

**Standar.** ASVS 4.0.3 V7.1.3, V7.4.1, V7.4.2.

**Rekomendasi.** Buat satu helper yang mencatat jenis error dan, untuk `sqlx::Error::Database`, hanya `code()`,
`table()`, dan `constraint()`. Jangan memakai Debug (`{:?}`) untuk error database: field `detail` PostgreSQL dapat
memuat nilai baris. Pesan `message()` pun dapat mengulang input, misalnya pada `invalid input syntax`. Pada upload,
bedakan `AccessDenied` dari error lain hanya di log. Pada readiness, catat perubahan status saja agar tidak
membanjiri log.

### A10-4 — Pengguna biasa menerima nama, email, dan username administrator

- **Severity usulan:** LOW
- **Confidence:** Tinggi untuk perilaku; sedang untuk penilaian, karena mengikuti kontrak lama
- **Lokasi:** `src/db/postgres_security_graph.rs:195-207`; `src/api/routes.rs:176-183`; `src/security.rs:190-193`

**Bukti.** `GET /api/v2/user/{id}` untuk ID sendiri tidak memerlukan hak, lalu `assemble_user` menyematkan pengubah
terakhir melalui `user_model`, yang menyalin `name`, `email`, dan `username`:

```rust
let actor = match raw["lastUpdateUserIdent"].as_i64() {
    Some(id) => { let mut v = user_model(self.user(id)?, Value::Null, None); ...
```

Pengamatan lokal: user tanpa hak apa pun menerima `lifecycleEntity.lastUpdateUser` berisi `ident`, `name`, `email`,
dan `username` milik admin yang membuat akunnya.

**Akar masalah.** Model yang sama dipakai untuk pembaca administratif dan pemilik akun.

**Dampak & pemicu.** Setiap pengguna yang akunnya dibuat atau diubah admin. Email itu adalah identifier login
administrator, sehingga mempermudah phishing, tebakan password, dan penghabisan kuota 10 percobaan per email per
menit (`src/api/login_limit.rs:21`). Hash dan salt tidak ikut.

**Mitigasi yang ada.** Hanya satu identitas per respons; akun lain memerlukan level 2.

**Standar.** ASVS 4.0.3 V4.1.3 (least privilege); OWASP API3:2023.

**Rekomendasi.** Saat pemohon tidak memiliki level 2, pertahankan objek `lastUpdateUser` dan semua kuncinya, tetapi
isi `name`, `email`, dan `username` dengan `null`. Respons administratif tidak berubah. Periksa dulu apakah klien
lama menampilkan nilai ini.

### A10-5 — File log dibuat dengan izin default dan tanpa rotasi

- **Severity usulan:** INFORMATIONAL
- **Confidence:** Tinggi
- **Lokasi:** `src/util/logging.rs:29-33`; `.env.postgres.example:15`

**Bukti.** `OpenOptions::new().create(true).append(true).open(path)` tanpa `mode`. Dengan umask 022, file yang
dihasilkan adalah `-rw-r--r--` dan direktorinya `drwxr-xr-x`. File bertambah tanpa batas.

**Dampak & pemicu.** Hanya bila `APP_LOG_FILE` diisi, yaitu menjalankan binary langsung dengan contoh env. Pengguna
OS lain di host yang sama dapat membacanya. Isinya saat ini bukan data pribadi, jadi dampaknya kecil. Dampak naik
bila A10-1 menambahkan identitas.

**Mitigasi yang ada.** Semua file compose dan kedua Dockerfile mengosongkan `APP_LOG_FILE`; log masuk stdout.

**Standar.** ASVS 4.0.3 V7.3.3.

**Rekomendasi.** Pada Unix pakai `OpenOptionsExt::mode(0o600)`; dokumentasikan rotasi eksternal. Kerjakan bersama A10-1.

## 4. Diperiksa dan dinyatakan memadai

- **Log injection:** tidak ada jalur. Tidak ada string bebas dari klien yang masuk log; path memakai template dan
  request ID dibuat server.
- **`RUST_LOG=trace`:** pada pengujian lokal (login, buat user, reset password, login gagal), log tidak memuat
  password uji maupun email. Statement logging SQLx dimatikan, dan logger statement SQLx 0.8.6 mencatat teks SQL, bukan nilai bind.
- **`RUST_LOG` kosong:** nilai yang ada tetapi kosong membuat filter turun ke `ERROR`, sehingga login gagal tidak
  tercatat (diamati lokal). Compose melindungi melalui `${RUST_LOG:-info}` dan `docs/RAILWAY.md:30` meminta `info`.
  Catatan operasional, bukan temuan.
- **Rahasia pada error startup:** `src/main.rs:27` mencatat rantai error lengkap. Pesan yang ditemukan pada parser URL,
  CORS, port, bootstrap, dan env tidak memuat nilai password.
- **Hash password dalam respons:** jalur PostgreSQL yang dirutekan selalu mengembalikan `null`. Komentar "bocor di
  sistem lama" di `src/models.rs` tidak menggambarkan respons saat ini.
- **`/event/evententries`:** memerlukan `UserAccount` level 4 (`src/api/routes.rs:538`) dan memakai bind. Tidak ada kode yang menulis
  ke tabel ini, sehingga instalasi baru selalu mengembalikan `[]`; ini terdokumentasi di `README.md:20`.
- **Cache respons:** `no-store` pada seluruh router utama (`src/api/http_contract.rs:30`).
- **Kredensial login di query string:** risiko URL tercatat di proxy sudah didokumentasikan di `SECURITY.md`; aplikasi
  sendiri tidak mencatatnya.
- **Arsip akun/kategori/transaksi:** hanya pemilik yang dapat melakukannya, sehingga pelaku dapat disimpulkan dari
  kepemilikan.

## 5. Cakupan & keterbatasan

- Tidak diperiksa: log edge Railway, retensi log, peringatan, dan log server PostgreSQL. Semuanya di luar repositori.
- Binary uji adalah build debug yang sudah tersedia di lingkungan asesmen, bukan image rilis.
- Backend Oracle dan memory tidak dinilai (di luar target produksi). Perubahan signature pada A10-2 tetap akan
  menyentuh keduanya.
- Pengujian `RUST_LOG=trace` mencakup alur utama, bukan setiap endpoint.
