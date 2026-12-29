# AGENT 04 — API Security

Acuan: OWASP API Security Top 10 (2023), OWASP ASVS 4.0.3. Target: backend PostgreSQL, commit `562307e`.

## 1. Ruang lingkup & file yang direview

Dibaca penuh: `src/lib.rs`, `src/main.rs`, `src/config/cors.rs`, `src/db/password.rs`, `src/db/postgres_security_graph.rs`,
`src/db/postgres_security.rs`, `src/db/postgres_finance.rs`, `src/db/postgres_lifecycle.rs`, `src/db/postgres_impl.rs`,
dan `src/api/{auth_middleware,errors,health,http_contract,login_limit,request_log,routes,security,upload}.rs`.
Dibaca sebagian: `src/auth.rs` (`validate_session`), `src/db/json_shape.rs` (`category_json`), `src/util/jackson_serde.rs` (`parse_request`),
migrasi 0001 dan 003, `railway.toml`, `compose*.yaml`, serta sumber `axum` 0.7.9 dan `hyper` 1.12.0 (default timeout dan body limit).

Sebagian klaim diukur dengan test in-process pada salinan kode di luar repositori, memakai schema PostgreSQL lokal yang dibuat dan
dihapus oleh test itu sendiri (build release, 4 CPU). Tidak ada trafik ke layanan mana pun.

## 2. Kontrol yang sudah ada

| Kontrol | Lokasi |
| --- | --- |
| Urutan middleware: log → header keamanan → autentikasi → cek media type; fallback 404/405 juga diperiksa autentikasinya | `src/lib.rs:113-122` |
| Autentikasi berjalan sebelum body dibaca; endpoint publik hanya dua path login dan readiness | `src/api/auth_middleware.rs:17-55`, `src/lib.rs:126` |
| Batas body bawaan axum 2 MiB (berlaku juga untuk multipart) | `axum-core` 0.4.5, `ext_traits/request.rs:325` |
| Pembatas login 10 per email dan 300 total per 60 detik | `src/api/login_limit.rs:12-26` |
| Argon2 di luar worker Tokio, maksimum 2 bersamaan | `src/db/password.rs:6-27` |
| Verifikasi password saat login tidak memegang koneksi database | `src/db/postgres_impl.rs:27-34`, `46-47` |
| Encoding daftar transaksi dilakukan setelah koneksi dilepas | `src/db/postgres_impl.rs:1224` |
| CORS allowlist persis, wildcard ditolak saat startup | `src/config/cors.rs:14-28` |
| `Cache-Control: no-store` pada semua route API dan readiness | `src/api/http_contract.rs:23-37`, `src/api/health.rs:18` |
| Error generik ke klien; detail SQL tidak dikirim | `src/api/security.rs:15-44` |

## 3. Temuan

### A04-1 — Satu respons daftar dapat membesar tanpa batas karena teks panjang diulang pada setiap baris

- **Severity usulan:** HIGH
- **Confidence:** Tinggi untuk amplifikasi (diukur). Sedang untuk kehabisan memori: tidak diuji, dan bergantung pada batas memori container.
- **Lokasi:** `src/db/postgres_impl.rs:470-500` (terutama `:489`), `:429-432`, `:1170-1172`; input tanpa batas panjang di `:661-723` (`save_account`), `:796-852` (`save_category`), `:853-927` (`save_transaksi`); kolom `TEXT` di `migrations/postgres/0001_initial.sql`.
- **Bukti:**
  ```rust
  for (index, row) in self.rows.into_iter().enumerate() {
      ...
      if key == "category" {
          output.extend_from_slice(category.map(Vec::as_slice).unwrap_or(b"null"));
  ```
  Kategori yang disalin memuat objek akun lengkap, termasuk `description`. Pengukuran dengan `description` akun 100 KB:

  | Transaksi | Total body request transaksi | Ukuran respons `lists` |
  | --- | --- | --- |
  | 10 | 730 byte | 1.014.983 byte |
  | 40 | 2.920 byte | 4.059.923 byte |

- **Akar masalah:** Tidak ada batas panjang field teks, tidak ada batas jumlah baris, dan relasi yang sama ditulis ulang di setiap baris ke satu buffer memori.
- **Dampak & pemicu:** Pengguna terautentikasi biasa, hanya dengan datanya sendiri. Batas body mengizinkan `description` mendekati 2 MiB, sehingga sekitar 1.000 transaksi kecil menghasilkan respons sekitar 2 GB untuk satu `GET` (ekstrapolasi linear dari pengukuran). Bila proses terhenti, seluruh sesi berakhir karena kunci JWT dibuat per proses. Datanya persisten, sehingga dapat dipicu lagi setelah restart; `railway.toml:9-10` membatasi restart otomatis 3 kali dan hanya ada satu replica. `category/lists` mengalami pola yang sama melalui `account.clone()`.
- **Mitigasi yang ada:** Akun hanya dibuat administrator (tidak ada registrasi mandiri). Kompresi gzip berjalan setelah buffer penuh terbentuk, jadi tidak mengurangi memori.
- **Standar:** API4:2023 Unrestricted Resource Consumption; ASVS V5.1.4, V11.1.4.
- **Rekomendasi:** Batasi panjang `name`, `description`, `category_name`, dan `externalreference` saat tulis (misalnya 255 dan 4.000 karakter; di atas itu 400 dengan bentuk error yang ada). Tambahkan batas ukuran keluaran pada `into_json_bytes` agar data lama yang terlanjur besar ditolak dengan error, bukan menghabiskan memori. Bentuk JSON tidak berubah.

### A04-2 — `change-password` memegang koneksi pool dan row lock selama menunggu slot Argon2, tanpa pembatas laju

- **Severity usulan:** MEDIUM
- **Confidence:** Tinggi (dibaca dan diukur)
- **Lokasi:** `src/db/postgres_impl.rs:1083-1109` (`begin` `:1085`, `lock_master` `:1086`, `encode` `:1095`); `src/api/routes.rs:209-226`; pool 15 koneksi `:128`; slot `src/db/password.rs:6`. Pola yang sama di jalur admin: `save_user` `:607` dan `:610` di dalam transaksi `:983`/`:991`.
- **Bukti:**
  ```rust
  let mut tx = self.pool.begin().await?;
  lc_sql::lock_master(&mut tx, "USERS", id).await?;
  ...
  let encoded = super::password::encode(new_password).await?;
  ```
  Pengukuran: 60 permintaan bersamaan dari satu token semuanya berstatus 200 dan menambah 60 baris `users`. Selama itu, `GET /api/v1/akunkeuangan` milik pengguna lain memerlukan 792 ms, dibanding 0–1 ms saat normal.
- **Akar masalah:** Hashing dijalankan di dalam transaksi. Permintaan untuk pengguna yang sama antre pada row lock sambil masing-masing memegang koneksi. Versi sesi hanya diperiksa di middleware, tidak diperiksa ulang setelah lock diperoleh, sehingga permintaan yang sudah lolos middleware tetap diproses walaupun token sudah dicabut.
- **Dampak & pemicu:** Pengguna biasa terhadap akunnya sendiri. Antrean yang cukup panjang memenuhi 15 koneksi; endpoint lain menunggu sampai 30 detik (`:129`) lalu gagal 503. Login ikut tertahan karena berbagi 2 slot Argon2. Setiap permintaan juga menambah satu revisi permanen, yang memperbesar biaya A04-3.
- **Mitigasi yang ada:** Token dicabut setelah perubahan pertama, dan login ulang dibatasi 10 per menit. Ini membatasi jumlah gelombang, bukan ukuran tiap gelombang. `SECURITY.md` mencatat "Already running requests may finish", tetapi tidak mencatat dampak pada pool.
- **Standar:** API4:2023; ASVS V11.1.4, V2.2.1.
- **Rekomendasi:** Hitung hash sebelum `pool.begin()` pada `change_password` dan `save_user`. Setelah lock diperoleh, bandingkan `session_version` pelaku dengan yang diverifikasi middleware dan tolak bila berbeda. Tambahkan pembatas per pengguna untuk endpoint ini (429, seperti login). Kontrak sukses tidak berubah.

### A04-3 — Pengguna biasa dapat memicu pembacaan seluruh tabel `users` dan tabel hak akses pada setiap permintaan

- **Severity usulan:** MEDIUM
- **Confidence:** Tinggi (dibaca dan diukur)
- **Lokasi:** `src/db/postgres_security_graph.rs:22-149`; `raw_users` di `src/db/postgres_impl.rs:327-330`; dipicu dari `src/api/security.rs:46` (`AuthorizedProfiles` tanpa `require_function`) → `src/db/postgres_security.rs:219-220`, dan dari `GET /api/v2/user/{id sendiri}` di `src/api/routes.rs:183` → `src/db/postgres_impl.rs:997-999`.
- **Bukti:** `SELECT {USER_COLS},{LC_COLS} FROM USERS ORDER BY ID` tanpa `WHERE`. `USER_COLS` memuat `PWD,PASSWORD,SALT`. Hasil untuk pengguna tanpa hak apa pun (respons 2 byte, `[]`):

  | Baris `users` | `fetchAuthorizedPermissionProfiles` | `GET /api/v1/akunkeuangan` |
  | --- | --- | --- |
  | 6 | 5 ms | 0 ms |
  | 5.006 | 144 ms | 1 ms |
  | 25.006 | 388 ms | 1 ms |

- **Akar masalah:** Graph lengkap dibangun untuk setiap permintaan walaupun hanya profile satu pengguna yang dibutuhkan. Koneksi dipegang selama pembentukan JSON, yang berjalan sinkron di worker Tokio.
- **Dampak & pemicu:** Pengguna terautentikasi biasa. Biaya tumbuh dengan jumlah semua pengguna dan semua revisi. Puluhan permintaan paralel menahan pool dan CPU. Hash password semua pengguna juga ikut dimuat ke memori tanpa diperlukan; hash tersebut **tidak** ditemukan bocor ke respons.
- **Mitigasi yang ada:** Setiap tabel dibaca sekali per permintaan. Dengan puluhan pengguna biayanya kecil, sehingga dampak nyata bergantung pada jumlah baris.
- **Standar:** API4:2023; ASVS V11.1.4, V8.3.4.
- **Rekomendasi:** Untuk `AuthorizedProfiles` dan `user_model`, muat hanya profile, role, dan pengguna yang dirujuk (`WHERE id = ANY($1)`). Pertahankan graph penuh untuk daftar admin. Hilangkan kolom kredensial dari query graph; respons sudah mengisi field itu dengan `null`.

### A04-4 — Kuota login global dapat dihabiskan satu sumber anonim

- **Severity usulan:** MEDIUM
- **Confidence:** Tinggi
- **Lokasi:** `src/api/login_limit.rs:18`, `:21-23`; pemakaian di `src/api/routes.rs:50` dan `:116`.
- **Bukti:** `if self.total >= 300 { return false; }`. Penghitung berlaku untuk seluruh proses dan bertambah untuk email apa pun, termasuk yang tidak terdaftar.
- **Akar masalah:** Satu anggaran bersama tanpa dimensi sumber permintaan. Email yang tidak terdaftar tidak pernah mencapai Argon2 (`src/db/postgres_impl.rs:30`), tetapi tetap mengurangi kuota.
- **Dampak & pemicu:** Siapa pun di internet, dengan 300 permintaan per menit, membuat semua login menerima 429. Sepuluh permintaan per menit cukup untuk satu email tertentu. Sesi yang sudah ada tetap berjalan, tetapi setiap deploy atau restart mengakhiri semua sesi sehingga pengguna tidak dapat masuk kembali.
- **Mitigasi yang ada:** Batas ini **keputusan desain terdokumentasi** di `SECURITY.md:19` dan `:66`, yang meminta pembatas tambahan di gateway. Tidak ada konfigurasi gateway di repositori, jadi keberadaannya tidak dapat diverifikasi.
- **Standar:** API4:2023; ASVS V2.2.1, V11.1.4.
- **Rekomendasi:** Tambahkan bucket per alamat sumber sebelum kuota global. Alamat dari header proxy hanya boleh dipercaya bila diaktifkan operator lewat konfigurasi. Sampai itu ada, jadikan rate limit di edge sebagai syarat rilis.

### A04-5 — Tidak ada batas waktu request, header, maupun statement

- **Severity usulan:** LOW
- **Confidence:** Tinggi
- **Lokasi:** `src/main.rs:51`; `src/db/postgres_impl.rs:126-141`; tidak ada timeout pada router `src/lib.rs:34-127`.
- **Bukti:** `axum::serve(listener, app).await?;`. `axum` 0.7.9 membuat `Builder::new(TokioExecutor::new())` tanpa timer (`serve.rs:254`). `hyper` 1.12.0 mengabaikan default `header_read_timeout` 30 detik bila timer tidak ada (`common/time.rs:75-79`). Koneksi database tidak menyetel `statement_timeout` atau `lock_timeout`.
- **Akar masalah:** Server memakai default bawaan yang tidak membatasi koneksi lambat atau query lama.
- **Dampak & pemicu:** Klien anonim dapat membuka koneksi tanpa menyelesaikan header, dan setiap koneksi memegang satu file descriptor tanpa batas waktu. Body login juga dapat dikirim sangat lambat. Di sisi database, tidak ada batas untuk A04-2 dan A04-3.
- **Mitigasi yang ada:** `acquire_timeout` 30 detik dan timeout readiness 3 detik. Edge Railway atau reverse proxy mungkin memutus koneksi lambat, tetapi berkas compose mempublikasikan port 9091 langsung.
- **Standar:** API4:2023; ASVS V11.1.4.
- **Rekomendasi:** Tambahkan `TimeoutLayer` (perlu feature `timeout` pada `tower-http`), misalnya 30 detik, dan `statement_timeout`/`lock_timeout` di `after_connect` setelah migrasi. Untuk header lambat, jalankan `hyper-util` dengan timer atau wajibkan reverse proxy di dokumentasi compose.

### A04-6 — Endpoint daftar tidak memiliki pagination atau batas baris

- **Severity usulan:** LOW
- **Confidence:** Tinggi
- **Lokasi:** `src/db/postgres_impl.rs:430-432`, `:1131-1133`, `:1162-1164`, `:1268-1273`, `:1277-1278`; `src/api/routes.rs:502`.
- **Bukti:** Semua query memakai `fetch_all` tanpa `LIMIT`. `integration_check` memuat semua ID transaksi hanya untuk `list.len()`.
- **Akar masalah:** Kontrak lama memang mengembalikan daftar penuh.
- **Dampak & pemicu:** Pengguna biasa untuk data miliknya; administrator level 4 untuk `integration` dan `evententries`. Memori dan durasi tumbuh linear dengan data. Risiko terbesarnya sudah dicatat di A04-1.
- **Mitigasi yang ada:** Index pemilik dan akun tersedia, encoding dilakukan di luar koneksi, dan endpoint global hanya untuk admin.
- **Standar:** API4:2023; ASVS V11.1.4.
- **Rekomendasi:** Tambahkan parameter opsional `limit`/`offset` dengan perilaku default yang tetap sama. Ganti query `integration` dengan `SELECT count(*)`; respons `{"size":"N"}` tidak berubah.

### A04-7 — Readiness publik menjalankan query database tanpa pembatas dan tanpa log

- **Severity usulan:** INFORMATIONAL
- **Confidence:** Tinggi
- **Lokasi:** `src/lib.rs:126`; `src/api/health.rs:7-11`.
- **Bukti:** Route digabung setelah middleware, sehingga `log_request` tidak berlaku. Setiap panggilan mengambil koneksi pool untuk satu query.
- **Akar masalah:** Probe dipasang di luar filter lama agar perilaku 403 tetap sama.
- **Dampak & pemicu:** Selain login yang dibatasi, ini satu-satunya jalur anonim yang mencapai database. Query-nya satu lookup berdasarkan nama properti, jadi biayanya kecil, tetapi lonjakan tidak terlihat di log aplikasi.
- **Mitigasi yang ada:** Timeout 3 detik; respons hanya `UP`/`DOWN`.
- **Standar:** API4:2023, API8:2023.
- **Rekomendasi:** Simpan hasil probe selama 1–2 detik, atau batasi path ini di edge.

## 4. Diperiksa dan dinyatakan memadai

- **Urutan middleware:** 404 dan 405 tanpa token menghasilkan 403, jadi route tidak dapat dipetakan secara anonim.
- **HTTP method:** setiap route mendaftarkan method secara eksplisit, dan sisanya menuju `fallback_405`. `security::write` memilih operasi dari path yang sudah cocok dengan route, sehingga cabang `unreachable!()` tidak dapat dicapai.
- **CORS:** origin harus persis; origin lain tidak menerima `Access-Control-Allow-Origin`. `allow_credentials(true)` tidak menambah risiko karena autentikasi memakai header `Authorization`, bukan cookie.
- **Caching:** `no-store` berlaku untuk respons login, data keuangan, dan error.
- **Error:** pesan dan status mengikuti kontrak lama tanpa detail SQL. Status 406 untuk akses ditolak adalah perilaku kontrak lama.
- **Kegagalan database di middleware:** ditolak dengan 503 (fail closed).
- **Kedalaman JSON:** dibatasi `serde_json` (128 tingkat).
- **Header `Host` pada klaim `iss`/`aud`:** nilainya dari klien, tetapi tidak dipakai dalam keputusan validasi.

## 5. Cakupan & keterbatasan

- Kehabisan memori pada A04-1 tidak dijalankan. Angka 2 GB adalah ekstrapolasi dari hasil 100 KB × 40 transaksi.
- Pengukuran A04-2 dan A04-3 berlaku untuk mesin review; nilai absolut di produksi akan berbeda.
- Konfigurasi edge Railway, reverse proxy, batas memori container, dan jumlah pengguna produksi tidak tersedia di repositori. Nilai tersebut dapat menaikkan atau menurunkan severity A04-1, A04-3, A04-4, dan A04-5.
- Kegagalan 503 setelah 30 detik pada A04-2 disimpulkan dari konfigurasi pool; yang diukur hanya kenaikan latensi.
- A04-5 disimpulkan dari kode `axum`/`hyper`; koneksi lambat tidak diuji.
- Backend Oracle dan memory tidak dinilai karena di luar target produksi.
