# AGENT 02 — Authorization

Target: commit `562307e`, backend PostgreSQL. Seluruh temuan di bawah berasal dari kode yang dibaca langsung; A02-01 s.d. A02-05
juga dijalankan pada PostgreSQL lokal sekali pakai (lihat bagian 5).

**Hasil ringkas:** tidak ditemukan akses lintas pengguna ke data keuangan maupun eskalasi dari pengguna biasa ke administrator.
Temuan: 3 LOW, 4 INFORMATIONAL.

## 1. Ruang lingkup & file yang direview

`src/lib.rs`, `src/api/{auth_middleware,routes,security,upload,http_contract}.rs`,
`src/db/{mod,finance,postgres_finance,postgres_impl,postgres_lifecycle,postgres_security,postgres_security_graph}.rs`,
`src/security.rs`, `src/lifecycle.rs`, `src/models.rs`, `src/auth.rs`, `src/main.rs`, `migrations/postgres/*.sql`,
`SECURITY.md`, dan pengujian terkait di `tests/postgres_repository.rs`.

### Matriks endpoint x hak yang dibutuhkan

"Sesi" = JWT sah + `session_version` cocok + user Active/Ready (`src/api/auth_middleware.rs:43-50`). L2/L4 = `UserAccount` level minimum.

| Method & path | Hak | Pemeriksaan objek / lokasi |
| --- | --- | --- |
| POST `/api/v1/user/login`, `/loginv2` | Publik | Allowlist persis, `auth_middleware.rs:17-19` |
| GET `/health/ready` | Publik | Dipasang terpisah, `src/lib.rs:126` |
| GET `/api/v2/user` | L2 | `routes.rs:158` |
| GET `/api/v2/user/:id` | Diri sendiri, selain itu L2 | `routes.rs:176-177`; revisi dan user terhapus dikosongkan, `:182` |
| POST `/api/v2/user` | L4 | `routes.rs:198` |
| PUT `/api/v2/user` | L4 (termasuk untuk data diri sendiri) | `routes.rs:246` |
| DELETE `/api/v2/user/:id` | L4, bukan diri sendiri | Dalam transaksi, `postgres_impl.rs:952-966` |
| POST `/api/v2/user/change-password` | Diri sendiri, selain itu L4 | `routes.rs:221-222` |
| GET `/api/v2/user/getUserRoles/:shortName`, `/fetchUserRoles`, `/fetchPoAUserRoles`, `/getAllPermissionFunctions`, `/getAuthLevels`, `/getAccessLevels` | L2 | `api/security.rs:46-47` |
| GET `/api/v2/user/fetchAuthorizedPermissionProfiles` | Sesi | Hanya profile milik pemanggil, `postgres_security.rs:277-280` |
| POST `/api/v2/user/create-user-role` | L4 | Dalam transaksi, `postgres_security.rs:290` |
| PUT `/api/v2/user/update-user-role` | L4 | idem; role internal ditolak, `:86-94` |
| DELETE `/api/v2/user/update-user-role`, `/delete-user-role` | L4 | idem; role yang dipakai ditolak, `:302-305` |
| POST `/create-permission-profile`, PUT `/update-permission-profile`, POST `/deactivate-permission-profile` (di bawah `/api/v2/user`) | L4 | `postgres_security.rs:290` |
| GET `/api/v1/akunkeuangan` | Sesi | Filter email pemilik, `postgres_impl.rs:1131-1132` |
| GET `/api/v1/akunkeuangan/:id` | Sesi | `idUser == owner` dan bukan revisi, `routes.rs:299` |
| GET `/api/v1/akunkeuangan/test` | Sesi | Hanya mengembalikan email pemanggil |
| POST `/api/v1/akunkeuangan` | Sesi | Pemilik dari sesi, `idUser` pada body diabaikan, `postgres_impl.rs:683-700` |
| PUT `/api/v1/akunkeuangan` | Sesi | `lock_account`, `postgres_impl.rs:670` |
| DELETE `/api/v1/akunkeuangan/:id` | Sesi | `postgres_finance.rs:76-78`, `104-119` |
| POST/PUT `/api/v1/category` | Sesi | Akun lama dan baru dikunci dengan syarat pemilik, `postgres_finance.rs:53-87` |
| GET `/api/v1/category/lists`, `/detail` | Sesi | `EXISTS` pemilik, `postgres_impl.rs:1162-1163`, `1183-1184` |
| DELETE `/api/v1/category/:id` | Sesi | `postgres_finance.rs:57`, `76-78`, `120-131` |
| POST/PUT `/api/v1/transaksikeuangan` | Sesi | Akun lama, akun baru, dan akun kategori, `postgres_finance.rs:62-103` |
| GET `/api/v1/transaksikeuangan/lists`, `/detail` | Sesi | `postgres_impl.rs:430-441`, `1236-1248` |
| DELETE `/api/v1/transaksikeuangan/:id` | Sesi | `postgres_finance.rs:58`, `132-138` |
| GET `/api/v1/integration` | L4 | `routes.rs:497` |
| GET `/event/evententries` | L4 | `routes.rs:538` |
| GET `/admin` | L4 | `routes.rs:614` |
| OPTIONS `/admin` | Sesi | Hanya header `Allow` |
| POST `/fileupload`, `/fileupload/`, `/fileupload/*tail` | L4 + header `roles` | `upload.rs:108` |
| Path tidak dikenal / method salah | Sesi | Fallback di dalam middleware, `lib.rs:113-119` |

Level 3 (Initiate) tidak menjadi syarat endpoint mana pun; pemegangnya setara Level 2. Fungsi `UserAccount` terdaftar dengan
auth level `Single` (`202610200001_security.sql:18-19`), sehingga tidak ada persetujuan ganda yang dilewati.

## 2. Kontrol yang sudah ada

- Autentikasi default-deny untuk seluruh router, termasuk fallback (`src/lib.rs:116-119`).
- Hak akses dibaca dari database pada setiap request, tidak dari klaim JWT. User harus master, Active, Ready; role harus Active; profile belum
  kedaluwarsa (`src/db/postgres_security.rs:15-23`).
- Penulisan keuangan berada dalam satu transaksi: akun dikunci berurutan dengan syarat pemilik, lalu relasi anak diperiksa ulang di bawah lock
  (`src/db/postgres_finance.rs:62-103`).
- Mutasi role/profile dan penghapusan user memeriksa hak di transaksi yang sama dengan penulisan (`postgres_security.rs:289-290`, `postgres_impl.rs:951-952`).
- Role internal tidak dapat diubah/dihapus, dan klien tidak dapat membuat role `internal=true` (`postgres_security.rs:51`, `86-94`).
- `actor_ident` memakai `#[serde(skip)]`, jadi tidak dapat diisi lewat body (`src/models.rs:214-216`, `261-263`).

## 3. Temuan

### A02-01 — Administrator terakhir dapat mencabut haknya sendiri atau hilang karena penghapusan bersamaan

- **Severity usulan:** LOW — **Confidence:** tinggi (direproduksi)
- **Lokasi:** `src/api/routes.rs:240-253`; `src/db/postgres_impl.rs:630-633`, `952-969`; `src/db/postgres_security.rs:130`, `159-167`, `312-325`
- **Bukti:**
  ```rust
  for item in req.permission_profiles.as_deref().unwrap_or(&[]) {            // postgres_security.rs:130
  ...
  super::postgres_security::replace_assignments(conn,input.ident_entity,&assignments.ids).await?;  // postgres_impl.rs:632
  ```
  Hasil uji lokal dengan satu-satunya admin:
  - PUT data diri tanpa `permissionProfiles` → 200, lalu `/admin` → 406 (semua profile terhapus diam-diam).
  - PUT data diri dengan `identActivationType: 4` → 200, lalu `/admin` → 401.
  - `deactivate-permission-profile` atas profile sendiri → 200, lalu `/admin` → 406.
  - Dua admin saling menghapus secara bersamaan → keduanya berhasil pada 4 dari 15 percobaan.
- **Akar masalah:** larangan terhadap diri sendiri hanya ada pada DELETE user. Jalur update user, profile, dan role tidak memeriksa apakah masih
  tersisa admin efektif. Pada DELETE, `require_function` tidak mengunci baris pelaku, sehingga dua transaksi `READ COMMITTED` sama-sama lolos.
- **Dampak & pemicu:** hanya pemegang level 4, umumnya karena salah kirim payload. Tidak ada kenaikan hak; dampaknya hilangnya administrasi
  sampai operator turun tangan.
- **Mitigasi yang ada:** operator dapat memulihkan lewat `POSTGRES_BOOTSTRAP_ADMIN_EMAIL` dan restart (kecuali kondisi A02-02). DELETE diri sendiri ditolak 409.
- **Standar:** OWASP ASVS 4.0.3 V11.1.6 (race condition pada operasi sensitif), V4.1.5 (gagal secara aman).
- **Rekomendasi:** pada akhir transaksi `security_mutate`, `update_user_model`, dan `remove_user`, ambil satu advisory lock transaksi bersama
  lalu tolak dengan `Rejected::Conflict` (409, sudah dipakai API) bila tidak ada lagi user efektif dengan `UserAccount` level 4. Lock harus diambil
  sebelum `require_function`. Semantik `permissionProfiles` yang tidak dikirim sebaiknya tetap, karena bagian dari kontrak lama.

### A02-02 — Pemulihan admin oleh operator melaporkan sukses padahal hak tidak aktif

- **Severity usulan:** LOW — **Confidence:** tinggi (direproduksi)
- **Lokasi:** `src/db/postgres_security.rs:340-350`, `204-214`; `src/db/postgres_impl.rs:109-112`
- **Bukti:**
  ```rust
  let profile_id=match sqlx::query_scalar::<_,i64>("SELECT pp.id FROM permissionprofile pp JOIN permissionprofile_userrole pr
      ON pr.profile_id=pp.id WHERE pp.user_id=$1 AND pr.role_id=$2 ORDER BY pp.id LIMIT 1")
  ```
  Query tidak memeriksa `deactivation_date`, sedangkan `require_function` menolak profile kedaluwarsa (`:18`). Uji lokal: profile admin
  dinonaktifkan, `grant_security_admin` mengembalikan `Ok`, `/admin` tetap 406. Untuk akun yang Suspended, hasilnya juga `Ok`, tetapi
  user tetap tidak memiliki sesi.
- **Akar masalah:** `grant_admin` memakai ulang profile nonaktif, dan status akun target tidak diperiksa.
- **Dampak & pemicu:** operator yang memulihkan akses setelah A02-01. Log menyatakan "assignment ready" sementara administrasi tetap terkunci.
- **Mitigasi yang ada:** operator dapat memberi hak kepada email lain atau membuat user bootstrap baru.
- **Standar:** ASVS 4.0.3 V4.1.5.
- **Rekomendasi:** tambahkan `AND (pp.deactivation_date IS NULL OR pp.deactivation_date > (now() AT TIME ZONE 'Asia/Jakarta')::date)` agar profile
  baru dibuat, dan akhiri `grant_security_admin` dengan `require_function(..., "UserAccount", 4)` sebelum commit supaya startup gagal
  secara jelas bila hak belum efektif. Tidak menyentuh API publik.

### A02-03 — Reset password dan perubahan profile tidak mencatat pelaku; reset password menunjuk pelaku yang salah

- **Severity usulan:** LOW — **Confidence:** tinggi (direproduksi untuk password)
- **Lokasi:** `src/api/routes.rs:226`; `src/db/postgres_impl.rs:1083-1104`; `src/db/postgres_security.rs:95-116`, `319-322`
- **Bukti:**
  ```rust
  fn change_password<'a>(&'a self, id: i64, new_password: &'a str) -> BoxFut<'a, Value> {
      ...
      let lc = load_lifecycle(&mut tx, "USERS", id).await?;   // last_update_user lama ikut disalin ke revisi baru
  ```
  Uji lokal: admin A (id 1) membuat user, admin B (id 3) mereset password; `ident_lastupdateuser` = 1 sementara `lastupdatetime` diperbarui.
  `save_profile` dan penonaktifan profile tidak menyimpan pelaku sama sekali, sedangkan `save_role` menyimpannya (`:59-65`).
- **Akar masalah:** identitas pelaku tidak diteruskan ke `change_password` dan `save_profile`; tabel `permissionprofile` tidak memiliki kolom pelaku.
- **Dampak & pemicu:** admin level 4 dapat mengambil alih akun lewat reset password, dan jejak revisi menunjuk admin lain. Pemberian hak lewat profile
  tidak dapat ditelusuri. Dampaknya pada akuntabilitas, bukan akses.
- **Mitigasi yang ada:** log request memuat request ID, route, dan status, tetapi bukan identitas.
- **Standar:** ASVS 4.0.3 V7.1.3, V7.1.4, V7.2.2.
- **Rekomendasi:** teruskan pelaku ke `change_password` dan set `lc.last_update_user_ident`. Tulis satu log terstruktur (id pelaku, jenis operasi,
  id target, tanpa email atau nilai) di `security_mutate`, `save_user`, `change_password`, dan `remove_user`. Beririsan dengan AGENT 10.

### A02-04 — PUT akun memeriksa keberadaan dan mengunci baris sebelum memeriksa pemilik

- **Severity usulan:** INFORMATIONAL — **Confidence:** tinggi (direproduksi)
- **Lokasi:** `src/db/postgres_impl.rs:668-671`, `512-524`
- **Bukti:** `converted_lifecycle` (lock `FOR UPDATE`, cek terhapus, validasi activation type) berjalan sebelum `finance::lock_account`.
  Pengguna biasa dengan `identActivationType: 99` menerima 400 untuk id akun/revisi milik orang lain yang ada, dan 404 untuk id yang tidak ada.
- **Dampak & pemicu:** setiap pengguna terautentikasi dapat mengetahui id numerik mana yang terpakai, dan mengunci baris orang lain sesaat
  sampai rollback. Tidak ada data akun yang terbaca atau berubah.
- **Mitigasi yang ada:** id berasal dari sequence, sehingga informasinya bernilai rendah.
- **Standar:** ASVS 4.0.3 V4.2.1.
- **Rekomendasi:** pada `save_account`, panggil `finance::lock_account` sebelum `converted_lifecycle` bila `!create && input.ident_entity > 0`.

### A02-05 — Update user yang dialamatkan ke id revisi mengembalikan 200 tanpa mengubah akun aktif

- **Severity usulan:** INFORMATIONAL — **Confidence:** tinggi untuk perilaku, rendah untuk kemungkinan terjadi
- **Lokasi:** `src/db/postgres_lifecycle.rs:191-192`, `216-228`; `src/db/postgres_impl.rs:589-633`
- **Bukti:** PUT `/api/v2/user` dengan `identEntity` = `identRevision` dan `identActivationType: 4` → 200, respons menunjukkan status 4,
  tetapi baris master tetap `1` dan sesi user tetap berlaku.
- **Dampak & pemicu:** hanya admin level 4. Admin dapat mengira akun sudah disuspensi, dan baris riwayat yang sudah efektif dapat ditimpa.
- **Mitigasi yang ada:** perilaku ini **disengaja dan diuji** (`tests/postgres_repository.rs:443-452`); DTO normal memakai id master. Jalur akun keuangan
  sudah menolak id revisi (`postgres_finance.rs:7-8`).
- **Standar:** ASVS 4.0.3 V11.1.1.
- **Rekomendasi:** keputusan pemilik produk. Bila kompatibilitas mengizinkan, tolak revisi yang sudah memiliki `revision_effective_from` dengan 409.

### A02-06 — Pemeriksaan hak level 4 untuk create/update user dan reset password berada di luar transaksi tulis

- **Severity usulan:** INFORMATIONAL — **Confidence:** tinggi (pembacaan kode; tidak direproduksi)
- **Lokasi:** `src/api/routes.rs:198-202`, `222-226`, `246-249`; bandingkan `postgres_impl.rs:951-952`
- **Bukti:** `require_function` memakai koneksi pool sendiri, kemudian penulisan membuka transaksi lain tanpa pemeriksaan ulang. Di antaranya
  request dapat menunggu koneksi pool (maksimum 30 detik, `postgres_impl.rs:129`) dan slot Argon2.
- **Dampak & pemicu:** request admin yang sudah lolos sebelum haknya dicabut tetap dapat selesai. Tidak ada hak baru, karena request itu sah ketika dikirim.
- **Mitigasi yang ada:** `SECURITY.md` mendokumentasikan "Already running requests may finish".
- **Standar:** ASVS 4.0.3 V11.1.6.
- **Rekomendasi:** untuk konsistensi, ulangi `require_function` di dalam transaksi pada jalur tersebut (kecuali ganti password sendiri).

### A02-07 — Default trait `Repository` mengizinkan akses (fail-open) untuk backend tanpa override

- **Severity usulan:** INFORMATIONAL — **Confidence:** tinggi — **di luar lingkup produksi menurut `SECURITY.md`**
- **Lokasi:** `src/db/mod.rs:87-89`, `52-66`
- **Bukti:** `require_function` default mengembalikan `Ok(())`; `finance_change` dan `remove_user` default mengabaikan `_email`. Oracle dan memory
  tidak meng-override ketiganya.
- **Dampak:** pada backend selain PostgreSQL, setiap user dapat memanggil fungsi admin dan mengubah kategori/transaksi orang lain. PostgreSQL tidak terpengaruh.
- **Standar:** ASVS 4.0.3 V4.1.5.
- **Rekomendasi:** hapus implementasi default ketiga method agar compiler mewajibkan keputusan eksplisit, lalu tempatkan perilaku permisif hanya di `memory.rs`.

## 4. Diperiksa dan dinyatakan memadai

- **Transfer antar akun:** kategori/transaksi hanya berpindah bila akun asal, akun tujuan, dan akun kategori dimiliki pelaku; `parent()` dibaca sebelum lock,
  tetapi `lock_child` memeriksa ulang relasinya di bawah lock.
- **Relasi bertingkat:** data lama dengan kategori milik pengguna lain dirender `category: null` (`postgres_impl.rs:439-441`, `1241-1247`).
  Echo pada respons tulis hanya berisi input pemanggil.
- **Baris revisi:** GET dan penulisan akun mensyaratkan `ident_master IS NULL`. `fetch_categories`/`fetch_category_detail` tidak memuat syarat itu,
  tetapi tetap memfilter pemilik, sehingga bukan kebocoran.
- **Arsip:** baris terarsip tidak dapat dibaca, diubah, atau dihidupkan kembali.
- **Mass assignment:** `idUser`, `saldo`, `accountNumber`, `internalreference`, dan pelaku tidak diambil dari body saat menulis.
- **Hapus user bersamaan dengan pembuatan akun:** `FOR SHARE` (`postgres_impl.rs:695`) dan `FOR UPDATE` (`:955`) menyerialkan keduanya.
- **Hapus role bersamaan dengan pemberian role:** foreign key menolak sisa race.
- **Ganti email:** advisory lock per email mencegah dua master memakai email sama (`postgres_impl.rs:595-600`); `session_version` ikut dirotasi.
- **Eskalasi level 2/3 ke 4:** semua mutasi role/profile/user mensyaratkan level 4; tidak ditemukan jalur lain.
- **Keputusan desain terdokumentasi (bukan temuan):** level 4 mencakup administrasi, audit, integrasi, dan upload; admin dapat mereset password user lain;
  header `roles` pada upload berasal dari klien dan hanya pelengkap level 4; variabel bootstrap harus dihapus setelah provisioning, karena bila
  dibiarkan hak admin diberikan kembali pada setiap restart.

## 5. Cakupan & keterbatasan

- Uji dinamis: 5 probe pada salinan kode terpisah dan schema acak di PostgreSQL 16 lokal; schema dihapus oleh harness. Produksi memakai PostgreSQL 17.
  Kode probe: `/tmp/claude-0/s/566667756093/scratchpad/a02/src/tests/a02_probe.rs` (di luar repositori).
- Angka 4/15 pada A02-01 bergantung pada waktu eksekusi dan hanya menunjukkan bahwa race dapat terjadi.
- Oracle dan memory hanya diperiksa untuk override otorisasi (A02-07).
- Pemberian hak yang sebenarnya di database produksi tidak diperiksa.
- Verifikasi password lama saat ganti password dibahas oleh AGENT 01.
