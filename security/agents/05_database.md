# AGENT 05 — Keamanan Database

Review statis atas commit `562307e`, ditambah pemeriksaan SQL di schema sekali pakai (`a05_review`, sudah dihapus)
pada PostgreSQL 16 lokal. PostgreSQL adalah target produksi. Oracle dan memory tidak dinilai (di luar cakupan
produksi menurut `SECURITY.md:49`).

## 1. Ruang lingkup & file yang direview

- `src/db/postgres_impl.rs`, `postgres_lifecycle.rs`, `postgres_finance.rs`, `postgres_security.rs`,
  `postgres_security_graph.rs`, `password.rs` (penuh); `json_shape.rs` (sebagian, bentuk user)
- `migrations/postgres/*.sql` (4 file), `examples/migrate_postgres.rs`
- `compose*.yaml` (6 file), `Dockerfile`, `Dockerfile.postgres`, `railway.toml`, `docs/RAILWAY.md`, `.env.postgres.example`
- Pendukung: `src/main.rs`, `src/auth.rs`, `src/util/mod.rs`, `src/api/{auth_middleware,security,health}.rs`, bagian user pada `routes.rs`
- Dependency: `sqlx-postgres-0.8.6` (`ssl_mode.rs`, `tls.rs`, `options/mod.rs`, `establish.rs`) dan `sqlx-core-0.8.6` (`tls_rustls.rs`)

## 2. Kontrol yang sudah ada

| Kontrol | Lokasi |
| --- | --- |
| Semua nilai SQL memakai bind; nama kolom bertipe `&'static str` | `src/db/postgres_lifecycle.rs:7`, `:70-74` |
| Logging statement SQLx dimatikan | `src/db/postgres_impl.rs:140` |
| Migrasi ber-checksum, gagal migrasi menghentikan startup, kolom divalidasi | `src/db/postgres_impl.rs:144-174` |
| Kunci induk sebelum anak, urutan kunci akun stabil, relasi diperiksa ulang di bawah kunci | `src/db/postgres_finance.rs:60-102` |
| Pemilik dikunci `FOR SHARE` sehingga suspend/hapus tidak dapat menyelip | `src/db/postgres_finance.rs:45-52`, `src/db/postgres_impl.rs:695` |
| Advisory lock transaksional untuk keunikan email | `src/db/postgres_impl.rs:595-600` |
| Rotasi `session_version` oleh trigger | `migrations/postgres/202610200003_session_version.sql:5-17` |
| Password DB wajib diisi; port DB hanya diikat ke loopback | `compose.postgres.yaml:7`, `:9` |

## 3. Temuan

### A05-1 — Koneksi database memakai TLS oportunistik tanpa verifikasi server

- **Severity usulan:** MEDIUM · **Confidence:** tinggi untuk perilaku kode; konfigurasi produksi tidak diperiksa
- **Lokasi:** `src/db/postgres_impl.rs:76`, `:118-140`; `examples/migrate_postgres.rs:9-16`; `docs/RAILWAY.md:34-36`; `.env.postgres.example:3`
- **Bukti:**
  ```rust
  let mut options = PgConnectOptions::from_str(url).context("invalid PostgreSQL URL")?;   // tidak ada ssl_mode
  // sqlx-postgres-0.8.6/src/connection/tls.rs:27-35 (Prefer = default, ssl_mode.rs:18-19)
  if !request_upgrade(&mut socket, options).await? { return Ok(Box::new(socket)); }        // server menjawab 'N' -> plaintext
  let accept_invalid_certs = !matches!(options.ssl_mode, PgSslMode::VerifyCa | PgSslMode::VerifyFull); // :48
  ```
  - `Prefer` turun ke plaintext bila server (atau pihak di tengah) menjawab `N`. `Allow` selalu plaintext (`tls.rs:24-25`).
  - `Require` mengenkripsi tetapi **tidak** memverifikasi sertifikat, walaupun komentar dokumentasi SQLx menyebut verifikasi bila root CA ada.
  - Nilai `PGSSLMODE` yang salah ketik diabaikan tanpa pesan dan kembali ke `Prefer` (`options/mod.rs:84-87`).
  - SQLx mengirim password apa adanya bila server meminta `CleartextPassword` (`establish.rs:74-82`). SCRAM karena itu tidak melindungi dari server palsu.
- **Akar masalah:** project tidak menetapkan, memperingatkan, atau mendokumentasikan `sslmode`. Untuk database lintas project,
  `docs/RAILWAY.md:34-36` mengarahkan ke `DATABASE_PUBLIC_URL` dan hanya menulis "Gunakan TLS", tanpa nilai konkret.
- **Dampak & pemicu:** pihak yang menguasai jalur jaringan API → PostgreSQL dapat memperoleh password database, hash, dan
  data keuangan, atau mengubah query. Klien HTTP biasa tidak dapat memicunya.
- **Mitigasi yang ada:** URL private Railway dan jaringan internal Compose memperkecil paparan. `SECURITY.md:64` meminta operator
  memverifikasi kebijakan sertifikat, jadi celah ini diketahui tetapi tidak ditegakkan. `sslmode` pada URL dan `PGSSLROOTCERT` sudah didukung SQLx.
- **Standar:** ASVS 4.0.3 V9.2.1, V9.2.2
- **Rekomendasi:** (1) dokumentasikan `sslmode=verify-full` beserta `PGSSLROOTCERT` (menerima path atau PEM inline) untuk jalur
  publik; periksa dulu penerbit sertifikat, karena tanpa CA tambahan SQLx hanya mempercayai root `webpki`. (2) Catat peringatan startup bila mode bukan
  `VerifyCa`/`VerifyFull`. (3) Sediakan opsi untuk menolak start pada kondisi itu; jangan jadikan default karena akan
  memutus Compose yang database-nya tanpa TLS.

### A05-2 — Runtime API memakai superuser/pemilik schema

- **Severity usulan:** LOW · **Confidence:** tinggi untuk Compose; role Railway tidak diperiksa
- **Lokasi:** `compose.yaml:7` & `:26` (sama di `compose.latest.yaml:7,26`, `compose.1.0.0.yaml:7,26`, `compose.postgres.yaml:6,31`); `src/db/postgres_impl.rs:89-94`, `:144-149`; `docs/RAILWAY.md:25`
- **Bukti:**
  ```yaml
  POSTGRES_USER: ${POSTGRES_USER:-akunkeuangan}   # image resmi membuat user ini sebagai superuser
  PGUSER: ${POSTGRES_USER:-akunkeuangan}          # user yang sama dipakai API
  ```
- **Akar masalah:** satu kredensial dipakai untuk inisialisasi cluster, DDL migrasi, dan DML harian. Tidak ada role atau GRANT terpisah
  di migrasi maupun dokumentasi.
- **Dampak & pemicu:** tidak dapat dipicu langsung; tidak ditemukan SQL injection. Bila proses API atau kredensialnya dikompromikan,
  penyerang memperoleh hak superuser (mematikan trigger sesi, mengubah tabel audit, menjalankan program di container database), bukan sekadar DML.
- **Mitigasi yang ada:** bind penuh, container non-root, dan `POSTGRES_AUTO_MIGRATE=false` serta `examples/migrate_postgres.rs`
  yang sudah memungkinkan pemisahan. Contoh itu tidak ikut di image runtime.
- **Standar:** ASVS 4.0.3 V1.2.2, V4.1.3
- **Rekomendasi:** dokumentasikan role `migrator` (pemilik schema) dan `runtime` (tanpa DDL dan tanpa superuser; DML pada tabel yang ditulis,
  `USAGE` pada sequence, `SELECT` saja pada `auditevententry` dan tabel referensi), lalu jalankan API dengan `POSTGRES_AUTO_MIGRATE=false`.
  Kontrak API tidak berubah.

### A05-3 — Hash password lama tersimpan tanpa batas pada baris revisi dan user terhapus

- **Severity usulan:** LOW · **Confidence:** tinggi · **Status:** bagian revisi adalah keputusan yang didokumentasikan (`SECURITY.md:17`, `:64`)
- **Lokasi:** `src/db/postgres_impl.rs:53-54`, `:612-614`, `:967-969`, `:1096-1104`; `src/db/postgres_lifecycle.rs:228-239`
- **Bukti:** upgrade saat login hanya menyentuh master dan revisi efektif:
  ```sql
  UPDATE users SET pwd=$1,password=NULL,salt=NULL WHERE ident_master=$2 AND id=(SELECT ident_revision ...)
  ```
  `change_password` membuat revisi baru; revisi sebelumnya hanya diberi `REVISION_EFFECTIVE_TO`, sedangkan `pwd/password/salt` tetap.
  Update admin tanpa password menyalin hash lama (termasuk SHA-1/SHA-256) ke revisi baru. `remove_user` tidak mengosongkan hash.
- **Akar masalah:** kredensial ikut diversikan bersama data profil, padahal riwayatnya tidak diperlukan untuk login.
- **Dampak & pemicu:** hanya berarti bila database atau backup bocor. Kolom `password` berisi SHA-1 tanpa salt
  (`src/auth.rs:112-116`) sehingga murah ditebak, dan password lama sering dipakai ulang. Efek samping fungsional: bila admin mengedit
  revisi lama milik master yang `Inactive` tanpa mengisi password, hash revisi lama itu disalin kembali ke master
  (`postgres_impl.rs:612-614`, lalu `postgres_lifecycle.rs:251-256`).
- **Mitigasi yang ada:** hash tidak dikirim ke klien (`src/security.rs:187-188`); login hanya membaca baris master aktif.
- **Standar:** ASVS 4.0.3 V2.4.1, V8.3.8
- **Rekomendasi:** saat password diganti, di-upgrade, atau user dihapus, set `pwd/password/salt` menjadi `NULL` pada semua revisi non-efektif
  dalam transaksi yang sama, dan bersihkan data lama lewat migrasi baru. Kosongkan juga hash master saat `remove_user`. Pastikan dulu
  tidak ada kebutuhan audit atas hash. Tambahkan pengujian agar penyuntingan revisi tanpa hash tidak menimpa hash master dengan `NULL`.

### A05-4 — Keunikan email user master tidak ditegakkan oleh database

- **Severity usulan:** LOW · **Confidence:** tinggi
- **Lokasi:** `migrations/postgres/0001_initial.sql:51`; pemakai: `src/db/postgres_impl.rs:1131-1132`, `:968`, `src/db/postgres_security.rs:278`, `:292`
- **Bukti:** `CREATE INDEX ... users_email_master_idx ON users(email) WHERE ident_master IS NULL;` bukan `UNIQUE`. Pada schema uji,
  dua master aktif dengan email yang sama berhasil disisipkan.
- **Akar masalah:** invarian yang menjadi kunci identitas (`sub` JWT = email) hanya dijaga kode aplikasi.
- **Dampak & pemicu:** **tidak dapat dipicu lewat API**, karena `save_user` memakai advisory lock dan pemeriksaan konflik. Hanya impor data atau
  SQL manual yang dapat membuat duplikat. Dua master aktif membuat keduanya gagal login (fail closed). Bila hanya satu yang aktif, login
  berhasil dan daftar akun keuangan, kategori, serta transaksi memuat data **kedua** user karena filternya `u.EMAIL=$1` tanpa syarat aktif.
- **Mitigasi yang ada:** `src/db/postgres_impl.rs:595-600`; pemeriksaan tepat satu baris pada `:30` dan `:935`.
- **Standar:** ASVS 4.0.3 V1.2.2, V4.2.1
- **Rekomendasi:** migrasi baru berisi pemeriksaan duplikat yang gagal dengan pesan jelas, lalu
  `CREATE UNIQUE INDEX ... ON users(email) WHERE ident_master IS NULL`. Email user terhapus memang tetap dipesan
  (`SECURITY.md:36-37`), jadi indeks ini konsisten dengan perilaku sekarang. Pelanggaran unik sudah dipetakan ke 409 (`src/api/security.rs:37-41`).

### A05-5 — Argon2id berjalan di dalam transaksi yang memegang koneksi dan row lock, tanpa timeout database

- **Severity usulan:** LOW · **Confidence:** sedang (alur terbukti dari kode; dampak beban tidak diukur)
- **Lokasi:** `src/db/postgres_impl.rs:1085-1095`, `:595-610`, `:126-129`; `src/db/password.rs:6`
- **Bukti:**
  ```rust
  let mut tx = self.pool.begin().await?;                       // 1 dari 15 koneksi
  lc_sql::lock_master(&mut tx, "USERS", id).await?;            // FOR UPDATE
  let encoded = super::password::encode(new_password).await?;  // antre di 2 slot Argon2
  ```
  Tidak ada `statement_timeout`, `lock_timeout`, atau `idle_in_transaction_session_timeout` di repositori.
- **Akar masalah:** pekerjaan CPU mahal dilakukan setelah koneksi dan lock diambil.
- **Dampak & pemicu:** user terautentikasi dapat mengirim banyak `change-password` paralel untuk dirinya sendiri. Semuanya antre pada lock
  yang sama sambil memegang koneksi, sehingga request user lain dapat menunggu pool (`acquire_timeout` 30 detik). Efeknya ketersediaan, sementara.
- **Mitigasi yang ada:** perubahan pertama yang commit merotasi `session_version`, sehingga request berikutnya dengan token lama ditolak;
  penyerang harus login lagi dan login dibatasi. Jalur `save_user` memerlukan level 4. Login sendiri melakukan hash di luar transaksi (`:46-47`).
- **Standar:** ASVS 4.0.3 V11.1.4; API4:2023
- **Rekomendasi:** hitung hash sebelum `pool.begin()` pada `change_password` dan `save_user`. Tetapkan `lock_timeout` dan
  `idle_in_transaction_session_timeout` di `after_connect` setelah migrasi, agar migrasi tidak ikut terbatasi.

### A05-6 — Backup dan enkripsi data-at-rest hanya disebut secara umum

- **Severity usulan:** INFORMATIONAL · **Confidence:** tinggi untuk isi repositori; praktik operasional tidak diketahui
- **Lokasi:** `SECURITY.md:50`, `README.md:45-46`, `docs/RAILWAY.md:103-104`, `compose.yaml:10`
- **Bukti:** dokumentasi meminta backup dan uji restore. Tidak ada keterangan tentang enkripsi backup atau volume, siapa yang boleh mengaksesnya,
  atau masa simpan. `users` dan tabel keuangan disimpan tanpa enkripsi tingkat aplikasi.
- **Dampak:** salinan backup memuat hash (lihat A05-3) dan seluruh data keuangan; perlindungannya bergantung pada operator.
- **Standar:** ASVS 4.0.3 V8.1.5, V8.1.6
- **Rekomendasi:** tambahkan ke `docs/RAILWAY.md` dan README: jadwal, enkripsi, hak akses, retensi, dan uji restore berkala.

## 4. Diperiksa dan dinyatakan memadai

**SQL yang dibentuk dengan `format!`.** Semua pemakaian `format!` untuk SQL ditelusuri sampai pemanggilnya. Tidak ada nilai HTTP yang masuk ke teks SQL.

| Lokasi | Bagian dinamis | Asal |
| --- | --- | --- |
| `postgres_impl.rs:154-168` | `cols`, `table` | array literal dan `const *_COLS` |
| `postgres_impl.rs:328, 383, 394, 430, 439, 449, 836, 905, 1044, 1056, 1131, 1162, 1183, 1236` | daftar kolom | `const *_COLS` (`:220-262`) |
| `postgres_impl.rs:376, 514, 553` | `table` (dan `cols`) | literal `"USERS"` / `"AKUNKEUANGAN"` pada `:589, 654, 668, 719, 1087, 1105, 1114` |
| `postgres_lifecycle.rs:31, 43, 59, 64` | tipe cast, nomor bind, kolom, tabel | `match` atas literal; `Fields` bertipe `&'static str`; tabel dari `:634, 709, 835, 904, 1104` |
| `postgres_lifecycle.rs:125, 131, 137, 232` | `table` | literal yang sama |
| `postgres_finance.rs:19, 32` | `table` | literal `"category"` / `"transaksikeuangan"` |
| `postgres_security_graph.rs:38` | `table` | array literal `:37` |

Nama sequence dikirim sebagai bind (`postgres_lifecycle.rs:118-119`). `format!` di `postgres_security.rs:142` membentuk nama profile yang kemudian di-bind.
Saran penguatan tanpa status temuan: ubah parameter `table: &str` menjadi `&'static str` agar jaminan ini diperiksa compiler, seperti pada nama kolom.

- **Wildcard LIKE** (`postgres_security.rs:223-235`): `%`, `_`, dan `\` dari input tidak di-escape. Nilainya tetap di-bind, endpoint memerlukan level 2,
  dan pemanggil yang sama dapat mengambil semua role tanpa pola. Tidak ada data tambahan yang diperoleh, jadi bukan temuan.
- **Trigger sesi**: diuji pada PostgreSQL 16. Rotasi terjadi pada perubahan hash, email, suspend, dan hapus; tidak terjadi pada perubahan nama/username.
  Perubahan role tidak perlu merotasi sesi karena hak dibaca dari database pada tiap request. Catatan: dengan `POSTGRES_AUTO_MIGRATE=false`, startup memeriksa kolom
  `session_version` tetapi tidak memeriksa keberadaan trigger.
- **Race upgrade login**: UPDATE bersyarat `session_version` dan email (`postgres_impl.rs:48-51`) mencegah hash baru tertimpa.
- **Race pembuatan akun dan penghapusan user**: `FOR SHARE` dan `FOR UPDATE` pada baris user saling mengunci.
- **Transaksi**: setiap penulisan memakai satu transaksi; error menyebabkan rollback saat `tx` di-drop.
- **Nominal**: `NUMERIC` ditulis dan dibaca sebagai teks, tanpa floating point.
- **Constraint keuangan**: `id_user`, `id_akuntransaksi`, dan `nominal` boleh `NULL`, dan `account_number` tidak unik. Jalur API mewajibkan akun induk;
  tidak ditemukan dampak keamanan, hanya saran integritas.
- **Bootstrap**: advisory lock dan pemeriksaan keberadaan email; startup berulang tidak mengubah kredensial.
- **Kebocoran error**: detail error database tidak dikirim ke klien (`src/api/security.rs:42-43`, `src/api/health.rs:17`).

## 5. Cakupan & keterbatasan

- Database, variabel, sertifikat, role, dan backup produksi tidak diperiksa.
- Perilaku TLS disimpulkan dari source SQLx 0.8.6; tidak ada uji intersepsi.
- A05-5 tidak diuji beban. Uji SQL memakai PostgreSQL 16, sedangkan target produksi adalah 17; fitur yang diuji tidak khusus versi.
- Integration test tidak dijalankan ulang oleh agent ini.
- Nilai placeholder pada `.env.postgres.example` dan otorisasi endpoint diserahkan ke agent terkait.
