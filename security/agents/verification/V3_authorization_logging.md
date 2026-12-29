# Verifikasi V3 — Authorization, Logging & Privacy, Frontend

Verifier independen; tidak menulis temuan yang diperiksa. Sumber dibaca langsung, lalu perilaku diuji ulang dengan probe sendiri
(router in-process, backend PostgreSQL, PostgreSQL 16 lokal sekali pakai) pada salinan `scratchpad/v3`. Repositori tidak diubah.

## Ringkasan

| ID | Verdict | Severity akhir | Confidence | Patchable |
| --- | --- | --- | --- | --- |
| A02-01 | VERIFIED | LOW | HIGH | yes |
| A02-03 | DUPLICATE (of A10-2; bagian profile: A10-1) | LOW | HIGH | lihat A10-2 |
| A02-04 | VERIFIED | INFORMATIONAL | HIGH | yes |
| A02-05 | FALSE POSITIVE (perilaku disengaja dan diuji) | INFORMATIONAL | MEDIUM | no |
| A02-06 | FALSE POSITIVE (tanpa konsekuensi baru) | INFORMATIONAL | MEDIUM | partial, opsional |
| A02-07 | VERIFIED (hanya Oracle/memory) | INFORMATIONAL | HIGH | partial |
| A10-1 | VERIFIED | LOW (turun dari MEDIUM) | HIGH | partial |
| A10-2 | VERIFIED | LOW (turun dari MEDIUM) | HIGH | yes |
| A10-3 | VERIFIED | INFORMATIONAL (turun dari LOW) | HIGH | yes |
| A10-4 | VERIFIED | INFORMATIONAL (turun dari LOW) | MEDIUM | partial |
| A10-5 | VERIFIED | INFORMATIONAL | HIGH | yes |
| A09-1 | ALREADY MITIGATED (keputusan terdokumentasi) | INFORMATIONAL | HIGH | partial, opsional |
| A09-2 | FALSE POSITIVE | INFORMATIONAL | MEDIUM | yes, opsional |

## Per temuan

### A02-01 — Administrator terakhir dapat kehilangan hak

- **Verdict:** VERIFIED — **Confidence:** HIGH — **Severity akhir:** LOW
- **Lokasi terverifikasi:** `src/api/routes.rs:240-253`; `src/db/postgres_impl.rs:630-633`, `949-972`, `989-995`; `src/db/postgres_security.rs:130`,
  `159-178`, `284-329`
- **Kontrol kompensasi:** hanya level 4 yang dapat memicunya. DELETE diri sendiri ditolak 409 (`postgres_impl.rs:962-965`), dan `SECURITY.md`
  menjanjikan larangan itu, tetapi PUT dengan status 4 melewatinya. Operator dapat memulihkan lewat `POSTGRES_BOOTSTRAP_ADMIN_EMAIL`,
  dengan batasan A02-02.
- **Alasan:** ketiga jalur mandiri direproduksi dengan satu admin: PUT tanpa `permissionProfiles`, PUT dengan status 4, dan penonaktifan
  profile sendiri. Semuanya 200 dan tidak menyisakan admin efektif. Dua admin yang saling menghapus bersamaan sama-sama berhasil pada 8 dari 15
  percobaan; angka ini bergantung pada waktu eksekusi. Dampaknya hilangnya administrasi, bukan kenaikan hak.
- **Standar:** V11.1.6 tepat untuk race. V4.1.5 (gagal secara aman) tidak tepat untuk lockout; sebaiknya dihapus.
- **Penilaian remediasi:** benar dan sudah diuji. Dengan advisory lock sebelum `require_function` serta pemeriksaan "masih ada admin efektif" sebelum
  commit, ketiga jalur menjadi 409, race menjadi 0 dari 15, dan seluruh suite lulus. Letakkan pemeriksaan di `update_user_model` dan
  `security_mutate`, **bukan** di `save_user`, karena test memanggil `create_user`/`update_user` tanpa admin. Pada `remove_user`, lock saja cukup:
  pelaku harus admin dan tidak dapat menghapus dirinya. Status 409 baru hanya muncul pada operasi yang mengunci sistem.
- **Patchable:** yes.

### A02-03 — Reset password dan perubahan profile tidak mencatat pelaku

- **Verdict:** DUPLICATE of A10-2 — **Confidence:** HIGH — **Severity akhir:** LOW
- **Lokasi terverifikasi:** `src/api/routes.rs:226`; `src/db/postgres_impl.rs:1083-1108`; `src/db/postgres_security.rs:95-116`, `319-323`
- **Kontrol kompensasi:** sama dengan A10-2.
- **Alasan:** faktanya benar, tetapi bagian password identik dengan A10-2 (baris dan akar masalah sama). Bagian "profile tanpa pelaku" sudah
  tercakup dalam A10-1. Tidak ada sisa yang berdiri sendiri.
- **Penilaian remediasi:** gabungkan ke A10-2 dan A10-1.
- **Patchable:** lihat A10-2.

### A02-04 — PUT akun memeriksa keberadaan sebelum pemilik

- **Verdict:** VERIFIED — **Confidence:** HIGH — **Severity akhir:** INFORMATIONAL
- **Lokasi terverifikasi:** `src/db/postgres_impl.rs:668-671`, `512-524`; `src/db/postgres_lifecycle.rs:130-142`
- **Kontrol kompensasi:** id berasal dari sequence; transaksi di-rollback; tidak ada data yang dikembalikan.
- **Alasan:** direproduksi. Dengan `identActivationType: 99`, akun milik orang lain memberi 400 dan id yang tidak ada memberi 404. Dengan nilai yang
  sah, keduanya 404, jadi API memang bermaksud menyamakannya. Informasi yang diperoleh hampir tidak bernilai.
- **Standar:** V4.2.1 dapat diterima.
- **Penilaian remediasi:** benar. Setelah `lock_account` dipindahkan ke atas, keempat kombinasi memberi 404 dan suite lulus. Pertahankan syarat
  `input.ident_entity > 0` agar id yang hilang tetap 400.
- **Patchable:** yes, dengan memindahkan satu blok.

### A02-05 — Update user ke id revisi mengembalikan 200

- **Verdict:** FALSE POSITIVE sebagai kekurangan keamanan — **Confidence:** MEDIUM — **Severity akhir:** INFORMATIONAL
- **Lokasi terverifikasi:** `src/db/postgres_lifecycle.rs:191-192`, `216-228`; `tests/postgres_repository.rs:443-452`
- **Kontrol kompensasi:** hanya level 4. DTO daftar user memberi id master pada `identEntity`; id revisi berada di field lain (`identRevision`).
- **Alasan:** perilakunya benar terjadi: respons 200 dengan status 4, master tetap 1, dan `session_version` tidak berubah. Namun test secara eksplisit
  menetapkannya ("An update addressed to a revision retains that revision's ID") pada revisi yang sudah efektif, sebagai kontrak lama. Tidak ada
  pihak yang memperoleh akses, dan pemicunya harus admin yang mengirim id tidak lazim.
- **Catatan untuk pemilik:** penulisan ini mengubah baris riwayat dan pelakunya tanpa memperbarui `lastupdatetime` (teramati). Layak
  dipertimbangkan bila riwayat revisi dipakai sebagai bukti audit.
- **Standar:** V11.1.1 mengatur urutan langkah proses bisnis; tidak cocok.
- **Penilaian remediasi:** penolakan 409 yang diusulkan akan menggagalkan test yang ada dan mengubah kontrak. Jangan ditambal tanpa keputusan pemilik.
- **Patchable:** no.

### A02-06 — Pemeriksaan hak di luar transaksi tulis

- **Verdict:** FALSE POSITIVE sebagai kekurangan — **Confidence:** MEDIUM — **Severity akhir:** INFORMATIONAL
- **Lokasi terverifikasi:** `src/api/routes.rs:198-202`, `221-226`, `245-249`; `src/db/postgres_impl.rs:981-1002`
- **Kontrol kompensasi:** `SECURITY.md` menyatakan "Already running requests may finish"; sesi diperiksa ulang pada setiap request.
- **Alasan:** strukturnya memang demikian, tetapi request yang lolos adalah request yang sah ketika diperiksa. Admin yang akan dicabut dapat melakukan hal yang
  sama sesaat sebelumnya, sehingga tidak ada kemampuan baru. Kalimat `SECURITY.md` ditulis dalam konteks rotasi sesi, bukan pencabutan role, tetapi
  konsekuensinya sama. Race tidak direproduksi oleh pelapor maupun oleh saya.
- **Standar:** V11.1.6 relevan secara umum.
- **Penilaian remediasi:** aman sebagai penyeragaman, tetapi memerlukan email pelaku di method repository. Bila A02-01 ditambal, jalur update user
  sudah menyentuh transaksi yang sama.
- **Patchable:** partial, opsional.

### A02-07 — Default trait `Repository` fail-open

- **Verdict:** VERIFIED, terbatas pada Oracle dan memory — **Confidence:** HIGH — **Severity akhir:** INFORMATIONAL
- **Lokasi terverifikasi:** `src/db/mod.rs:42-44`, `52-66`, `85-89`. Hanya `src/db/postgres_impl.rs:930`, `941`, `949`, `1000` yang meng-override.
- **Kontrol kompensasi:** build default hanya memuat PostgreSQL; memory harus dipilih eksplisit; `SECURITY.md` menempatkan Oracle dan memory di luar
  lingkup; komentar pada baris 85-86 menjelaskan perilaku `require_function`.
- **Alasan:** PostgreSQL tidak terpengaruh. Temuan tetap dipertahankan karena README menyebut Oracle sebagai fitur opsional tanpa memberi tahu
  bahwa backend itu tidak menegakkan hak admin dan kepemilikan kategori/transaksi. Tambahan: default `session_version` (baris 42-44) selalu sama,
  sehingga pencabutan sesi juga tidak berlaku di sana.
- **Standar:** V4.1.5 dapat diterima.
- **Penilaian remediasi:** menghapus default menambah implementasi wajib di `memory.rs` dan `oracle_impl.rs`; `tests/contract.rs` bergantung pada perilaku
  permisif memory. Jalur Oracle tidak dapat dikompilasi atau diuji di sini. Langkah terkecil yang aman adalah satu kalimat peringatan di README.
- **Patchable:** partial.

### A10-1 — Peristiwa keamanan tanpa pelaku dan target

- **Verdict:** VERIFIED — **Confidence:** HIGH — **Severity akhir:** LOW
- **Lokasi terverifikasi:** `src/api/request_log.rs:7-8`; `src/api/routes.rs:50-52`, `64-67`, `116-118`, `126-130`; `src/api/security.rs:29-35`;
  `src/api/auth_middleware.rs:43-54`; `src/db/postgres_security.rs:95-116`, `306`; `migrations/postgres/202610200001_security.sql:39-54`
- **Kontrol kompensasi:** request ID, template path, dan status. `users` dan `userrole` menyimpan pengubah terakhir. `README.md:20` menyatakan
  penulisan tabel audit ditunda.
- **Alasan:** log diamati untuk login gagal, login berhasil, penolakan 406, reset password, dan pembuatan profile. Tidak satu pun memuat pelaku atau target.
  Penundaan tabel audit didokumentasikan, tetapi ketiadaan identitas di log tidak. Klaim "denial logs" di `SECURITY.md` hanya terpenuhi sebagai
  status 406. Severity diturunkan karena ini kelemahan deteksi dan akuntabilitas: tidak memberi akses dan bergantung pada pelanggaran lain.
- **Standar:** V7.1.3, V7.1.4, V7.2.1, dan V7.2.2 tepat.
- **Penilaian remediasi:** arahnya benar. Dua hal perlu diperhatikan. `AuthUser` hanya memuat email, jadi `actor_id` membutuhkan id dari query
  `session_version` atau query tambahan. HMAC email dengan "kunci stabil" berarti secret baru; versi awal cukup mencatat id bila user dikenal, dan
  penanda "tidak dikenal" bila tidak. Hindari email mentah di log.
- **Patchable:** partial. Event log dapat dibuat dalam patch kecil; kolom pelaku pada tabel profile membutuhkan migrasi terpisah.

### A10-2 — Reset password dicatat atas nama administrator yang salah

- **Verdict:** VERIFIED (temuan utama untuk A02-03) — **Confidence:** HIGH — **Severity akhir:** LOW
- **Lokasi terverifikasi:** `src/db/postgres_impl.rs:1083-1108`; `src/api/routes.rs:221-226`, `583-585`; `src/db/postgres_lifecycle.rs:207-213`,
  `240-249`; pembanding `src/db/postgres_impl.rs:539`, `967-969`
- **Kontrol kompensasi:** waktu perubahan dan revisi lama tersimpan; sesi target dirotasi. Tidak ada yang menunjukkan pelaku sebenarnya.
- **Alasan:** direproduksi. Admin 1 membuat user, admin 5 mereset password; baris master dan revisi baru tetap menunjuk 1 dengan waktu baru, dan respons
  juga menyebut 1. Bagian kedua, `actor_ident` yang menelan error, terbukti dari kode (`.ok().flatten()`), tetapi tidak diuji. Severity diturunkan
  karena pemicunya sudah level 4 atau pemilik akun, dan dampaknya hanya integritas catatan.
- **Standar:** V7.1.4 tepat; V7.2.2 lebih lemah karena mengatur pencatatan keputusan akses.
- **Penilaian remediasi:** benar, dengan satu koreksi. Mengubah signature `change_password` membuat `tests/postgres_repository.rs:454` gagal
  dikompilasi. Alternatif yang diuji: method trait baru `change_password_as(id, password, actor)` dengan default yang memanggil `change_password`;
  PostgreSQL meng-override dan mengisi `lc.last_update_user_ident`. Hasilnya pelaku = 5 di master, revisi, dan respons; suite lulus tanpa
  mengubah test. Kunci JSON tetap; hanya nilai `lastUpdateUserIdent` yang menjadi benar.
- **Patchable:** yes.

### A10-3 — Penyebab error dibuang

- **Verdict:** VERIFIED — **Confidence:** HIGH — **Severity akhir:** INFORMATIONAL
- **Lokasi terverifikasi:** `src/api/security.rs:42`; `src/api/routes.rs:58-59`, `163-164`, `302-303`, `515-516`, `552-553`;
  `src/api/auth_middleware.rs:48`; `src/api/health.rs:8-16`; `src/lib.rs:126`; `src/api/upload.rs:108`, `157-164`
- **Kontrol kompensasi:** status, request ID, dan route tercatat. Semua jalur otorisasi tetap fail-closed.
- **Alasan:** direproduksi dengan mengganti nama tabel. `/category/lists` memberi 500 dan log hanya `request operation failed`; `/health/ready` memberi 503
  tanpa baris log. Jalur upload dan sesi dibaca dari kode. Dampaknya operasional, dan tidak ada pihak yang diuntungkan, sehingga severity diturunkan.
- **Standar:** V7.1.4 lebih tepat daripada V7.1.3. V7.4.1 sebagian sudah dipenuhi oleh pesan generik dan request ID.
- **Penilaian remediasi:** benar, termasuk larangan memakai Debug atau `message()` untuk error database. Catat hanya kode SQLSTATE, `table()`, dan
  `constraint()`. Error di repository dibungkus `anyhow`, jadi gunakan `downcast_ref::<sqlx::Error>()`.
- **Patchable:** yes, melalui helper bersama; tanpa perubahan respons.

### A10-4 — Pengguna biasa menerima identitas administrator

- **Verdict:** VERIFIED — **Confidence:** MEDIUM (perilaku HIGH, penilaian MEDIUM) — **Severity akhir:** INFORMATIONAL
- **Lokasi terverifikasi:** `src/api/routes.rs:176-183`; `src/db/postgres_security_graph.rs:193-207`; `src/security.rs:187-193`
- **Kontrol kompensasi:** hanya satu identitas per respons, yaitu admin yang terakhir mengubah akun itu; `pwdHash`, `password`, dan `salt` null;
  akun lain memerlukan level 2.
- **Alasan:** direproduksi: user tanpa hak menerima `name`, `email`, dan `username` admin pada `lifecycleEntity.lastUpdateUser`. Bentuk ini berasal
  dari DTO lama. Identitas pengelola akun umumnya diketahui penggunanya, dan email saja tidak membuka akses, sehingga severity diturunkan.
- **Standar:** V4.1.3 dan API3:2023 dapat diterima.
- **Penilaian remediasi:** mengosongkan nilai hanya bagi pemohon tanpa level 2 menjaga semua kunci dan tidak menyentuh
  `tests/postgres_repository.rs:653-656`, yang memeriksa respons kepada admin. Nilai yang diterima klien tetap berubah.
- **Patchable:** partial; pemilik perlu memastikan klien tidak menampilkan nilai ini.

### A10-5 — Izin file log

- **Verdict:** VERIFIED — **Confidence:** HIGH — **Severity akhir:** INFORMATIONAL
- **Lokasi terverifikasi:** `src/util/logging.rs:29-33`; `.env.postgres.example:15`
- **Kontrol kompensasi:** compose dan Dockerfile mengosongkan `APP_LOG_FILE`; log saat ini tidak memuat data pribadi.
- **Alasan:** dijalankan dengan umask 022: file `-rw-r--r--`, direktori `drwxr-xr-x`. Hanya berlaku untuk binary yang dijalankan langsung di host bersama.
- **Standar:** V7.3.3 tepat.
- **Penilaian remediasi:** benar. `mode(0o600)` perlu `#[cfg(unix)]` dan hanya berlaku saat file dibuat; file lama harus di-`chmod` operator.
- **Patchable:** yes.

### A09-1 — Kredensial login lewat query string

- **Verdict:** ALREADY MITIGATED (keputusan desain terdokumentasi) — **Confidence:** HIGH — **Severity akhir:** INFORMATIONAL
- **Lokasi terverifikasi:** `src/api/routes.rs:28`, `34-36`, `95`, `101-103`; `src/api/request_log.rs:7-8`
- **Kontrol kompensasi:** `SECURITY.md` meminta form body dan meminta query string tidak masuk log proxy; README menyebut form/query sebagai kontrak klien lama;
  log aplikasi hanya memakai template path.
- **Alasan:** penerimaan query adalah kontrak lama yang diterima secara sadar. Pelapor juga menyatakannya sebagai keputusan desain dan tidak menunjukkan konsekuensi
  baru. Query mengalahkan form, tetapi ini tidak menambah risiko karena pengirimnya sama.
- **Standar:** V8.3.1 tepat; kontrak ini memang menyimpang darinya, dan risikonya diterima.
- **Penilaian remediasi:** peringatan log tanpa nilai aman dan berguna untuk mendata klien lama, tetapi opsional. Isi log edge produksi perlu dicek operator.
- **Patchable:** partial, hanya untuk peringatan.

### A09-2 — CORS menerima origin `http://` non-loopback

- **Verdict:** FALSE POSITIVE sebagai kekurangan — **Confidence:** MEDIUM — **Severity akhir:** INFORMATIONAL
- **Lokasi terverifikasi:** `src/config/cors.rs:16-27`; `src/main.rs:44-47`
- **Kontrol kompensasi:** CORS nonaktif secara default; allowlist persis tanpa wildcard; contoh memakai HTTPS untuk origin publik; `SECURITY.md` meminta hanya
  origin tepercaya dan verifikasi di gateway.
- **Alasan:** `http://frontend.example.com` memang diterima tanpa peringatan (dijalankan). Namun nilainya ditulis operator, dan pesan validasi menyebut
  "http(s) origins" sebagai aturan yang disengaja. Frontend HTTP yang dapat diubah di jaringan sudah kehilangan tokennya tanpa bergantung pada
  validator ini. Tidak ada jalur serangan yang diciptakan oleh kode.
- **Standar:** V14.5.3 meminta allowlist ketat dan penolakan `null`; keduanya sudah dipenuhi. V9.1.1 berlaku untuk TLS deployment.
- **Penilaian remediasi:** peringatan startup tidak merusak apa pun, tetapi hanya hardening. Operator perlu memeriksa nilai `CORS_ALLOWED_ORIGINS` produksi.
- **Patchable:** yes, opsional.

## Pengujian dan keterbatasan

- Patch percobaan gabungan (A02-01, A02-04, A10-2) lulus `postgres_repository` 9/9, `contract` 39/39, dan `request_compatibility` 6/6. Suite PostgreSQL
  memerlukan `APP_UTC_OFFSET_MINUTES=420` seperti di CI. Tanpa itu, satu test gagal, juga pada kode asli.
- Patch lain hanya dinilai dari kode, tidak diimplementasikan. Clippy dan fmt tidak dijalankan pada patch percobaan.
- Tiga kali kegagalan test di atas meninggalkan tiga schema `akun_test_*` di database sekali pakai. Schema itu tidak dihapus karena tidak dapat dibedakan
  dengan pasti dari milik agen lain yang berjalan bersamaan.
- Railway, log proxy, klien lama, backend Oracle, dan pemberian hak di produksi tidak diperiksa.
