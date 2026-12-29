# Agent 01 — Authentication & Session Security

Commit `562307e`. Target: PostgreSQL. Review statis penuh atas kode dalam lingkup, ditambah satu tes lokal di luar repo (salinan kode di scratchpad, schema sementara pada PostgreSQL 16 lokal, sudah dihapus). Tidak ada akses ke produksi.

## 1. Ruang lingkup & file yang direview

- `src/auth.rs`, `src/main.rs`, `src/lib.rs`
- `src/api/auth_middleware.rs`, `src/api/login_limit.rs`, `src/api/errors.rs`, `src/api/http_contract.rs`, `src/api/request_log.rs`
- `src/api/routes.rs`: `login`, `loginv2`, `user_create`, `user_update`, `user_change_password`
- `src/db/password.rs`, `src/db/postgres_lifecycle.rs`
- `src/db/postgres_impl.rs`: `check_password`, `from_env`, `bootstrap_user`, `converted_lifecycle`, `save_user`, `session_version`, `change_password`, `remove_user`
- `migrations/postgres/0001_initial.sql` (tabel `users`), `202610200003_session_version.sql`
- `SECURITY.md`, `docs/RAILWAY.md`, dan tes terkait di `tests/postgres_repository.rs`

## 2. Kontrol yang sudah ada

| Kontrol | Lokasi |
| --- | --- |
| Argon2id dengan salt acak per hash, 2 slot, dijalankan di luar worker Tokio | `src/db/password.rs:6-27` |
| Hash lama hanya diterima bila `pwd` belum Argon2id. Upgrade master dan revisi efektif dalam satu transaksi, dijaga `session_version` | `src/db/postgres_impl.rs:33-58` |
| JWT: hanya HS512, `sub` dan `exp` wajib, leeway 0, umur 120 menit | `src/auth.rs:78,94-105` |
| Kunci JWT acak 64 byte per proses. Kunci statis `Test` tidak terjangkau dari server (`SecurityKey::new(false)`) | `src/auth.rs:34-36`, `src/main.rs:40` |
| `kid` hanya dibandingkan dengan `session_version`, tidak memilih kunci | `src/api/auth_middleware.rs:45-46` |
| Sesi dicek ke DB pada tiap request terproteksi. Error DB menghasilkan 503 (fail closed) | `src/api/auth_middleware.rs:45-49` |
| Trigger merotasi sesi saat email, kredensial, aktivasi, atau status revisi berubah | `202610200003_session_version.sql:5-19` |
| Pembatas login bersama untuk kedua versi login, memori terbatas 300 kunci | `src/api/login_limit.rs:12-25` |
| Pesan gagal login sama untuk akun dikenal dan tidak dikenal | `src/api/errors.rs:40-62` |

## 3. Temuan

### A01-1 — Ganti password tidak meminta password lama

- **Severity usulan:** MEDIUM. **Confidence:** Tinggi (dikonfirmasi tes lokal)
- **Lokasi:** `src/api/routes.rs:209-226`, `src/models.rs:221-228`, `src/db/postgres_impl.rs:1083-1108`
- **Bukti:** DTO hanya memuat `identUser` dan `newPassword`. Untuk akun sendiri handler langsung menulis:
  ```rust
  if actor_ident(&state, &actor.0).await != Some(id) { /* require_function level 4 */ }
  match state.repo.change_password(id, &password)
  ```
- **Akar masalah:** token sesi saja dianggap cukup untuk mengganti kredensial. `session_version` juga tidak dicek ulang di dalam transaksi: 60 permintaan bersamaan dengan satu token semuanya mendapat 200.
- **Dampak & pemicu:** pemegang token curian atau sesi yang ditinggal terbuka dapat mengubah akses maksimal 120 menit menjadi pengambilalihan akun yang menetap. Rotasi sesi lalu mengeluarkan pemilik sah.
- **Mitigasi yang ada:** `exp` 120 menit, `Cache-Control: no-store`, admin dapat mereset password.
- **Standar:** ASVS 4.0.3 V2.1.6, V3.7.1
- **Rekomendasi:** tambahkan field request opsional `currentPassword` dan verifikasi bila pengguna mengubah passwordnya sendiri. Karena penyerang cukup tidak mengirim field itu, perlindungan baru berlaku setelah field **diwajibkan**. Pakai masa transisi lewat konfigurasi, dan pemilik proyek perlu menyetujui perubahan perilaku untuk klien lama. Reset oleh admin tidak berubah. Batasi percobaan `currentPassword`, dan cek ulang `session_version` setelah `lock_master`.

### A01-2 — Tidak ada panjang minimum password

- **Severity usulan:** MEDIUM. **Confidence:** Tinggi (dikonfirmasi tes lokal)
- **Lokasi:** `src/api/routes.rs:218`, `src/db/postgres_impl.rs:606`, `src/db/postgres_impl.rs:609`, `src/db/postgres_impl.rs:100-103` dan `180-183`
- **Bukti:** satu-satunya syarat adalah tidak kosong: `if id <= 0 || password.trim().is_empty()`. Password satu karakter diterima oleh `change-password` (200) dan `bootstrap_user`.
- **Akar masalah:** tidak ada kebijakan terpusat; tiap jalur hanya memeriksa string kosong.
- **Dampak & pemicu:** pengguna, admin, atau operator dapat memasang password yang mudah ditebak, termasuk untuk admin pertama. Pembatas login mengizinkan 10 tebakan per menit per email (sekitar 14.400 per hari) tanpa backoff, sehingga password sangat lemah dapat ditebak dari internet.
- **Mitigasi yang ada:** Argon2id dan pembatas 10 per 60 detik per email.
- **Standar:** ASVS 4.0.3 V2.1.1 (minimal 12 karakter), V2.1.2, V2.1.7
- **Rekomendasi:** satu fungsi validasi, minimal 12 karakter Unicode dan maksimal 128, dipakai di `save_user`, `change_password`, dan `bootstrap_user` (setelah pengecekan akun sudah ada, supaya restart tidak gagal). Kembalikan `Rejected::Invalid` (400 yang sudah ada). Jangan terapkan pada login agar akun lama tetap bisa masuk. Beberapa tes memakai password pendek (`initial`, `changed`) dan perlu disesuaikan.

### A01-3 — Kuota login dapat dihabiskan pihak anonim

- **Severity usulan:** MEDIUM. **Confidence:** Tinggi (dikonfirmasi tes lokal)
- **Lokasi:** `src/api/login_limit.rs:18-23`, `src/api/routes.rs:50`, `src/api/routes.rs:116`
- **Bukti:** `if self.total >= 300 { return false; }` dan `if *count >= 10 { return false; }` dihitung sebelum kredensial diperiksa, tanpa membedakan sumber. Pada tes, setelah kuota habis oleh email acak, login admin dengan password benar mendapat 429.
- **Akar masalah:** kuota global dan per email dipakai bersama oleh semua sumber, dan percobaan sah ikut menghitung.
- **Dampak & pemicu:** siapa pun tanpa akun. Sekitar 5 request per detik menutup login semua pengguna; 10 request per menit menutup login satu email yang diketahui. Tidak ada data yang bocor dan sesi yang sudah aktif tetap jalan, tetapi restart (kunci JWT baru) membuat semua orang harus login ulang.
- **Mitigasi yang ada:** jendela pulih tiap 60 detik. **Batas ini didokumentasikan** di `SECURITY.md`, yang menyarankan pembatas tambahan di gateway. Efek penguncian pengguna sah tidak disebutkan, dan repo tidak memuat konfigurasi gateway.
- **Standar:** ASVS 4.0.3 V2.2.1, V11.1.4; OWASP API4:2023
- **Rekomendasi:** pasang batas per IP di edge. Di aplikasi, kunci bucket pada pasangan (sumber, email) dengan sumber dari header proxy yang tepercaya secara eksplisit, dan jadikan batas global pelindung CPU dengan ambang lebih tinggi. Jangan percaya `X-Forwarded-For` tanpa konfigurasi. Menghapus batas global saja tidak disarankan karena batas itu melindungi 2 slot Argon2.

### A01-4 — Waktu respons login membedakan akun

- **Severity usulan:** LOW. **Confidence:** Tinggi (diukur)
- **Lokasi:** `src/db/postgres_impl.rs:30`, `src/db/postgres_impl.rs:36-44`
- **Bukti:** `let [row] = rows.as_slice() else { return Ok(None); };` kembali tanpa kerja Argon2. Median 15 percobaan password salah pada tingkat repository: akun aktif **15,33 ms**, akun tidak ada **0,28 ms**.
- **Akar masalah:** verifikasi mahal hanya berjalan bila akun ada dan sudah memakai Argon2id. Akun nonaktif dan akun dengan hash lama juga kembali cepat.
- **Dampak & pemicu:** pihak anonim dapat memastikan email mana yang terdaftar, aktif, dan sudah dimigrasikan. Informasi ini membantu tebakan password dan A01-3. Selisih jaringan nyata tidak diukur.
- **Mitigasi yang ada:** pesan dan status seragam; maksimal 300 percobaan per menit.
- **Standar:** CWE-208; OWASP WSTG-IDNT-04
- **Rekomendasi:** pada semua jalur gagal yang belum menjalankan Argon2, panggil `password::verify` terhadap hash dummy tetap berparameter sama, abaikan hasilnya, lalu kembalikan `None`. Kontrak respons tidak berubah.

### A01-5 — Argon2 berjalan sambil menahan transaksi dan row lock

- **Severity usulan:** LOW. **Confidence:** Tinggi untuk antrean; Sedang untuk gangguan penuh
- **Lokasi:** `src/db/postgres_impl.rs:1085-1095`; pola sama di `src/db/postgres_impl.rs:607,610` (khusus admin)
- **Bukti:** `begin()`, lalu `lock_master(...)`, baru kemudian `super::password::encode(new_password).await?`. Pada tes, 60 ganti password bersamaan selesai dalam 1.341 ms, dan query lain yang biasanya 0,16 ms menunggu **783 ms**.
- **Akar masalah:** permintaan yang menunggu slot atau lock tetap memegang koneksi dari pool berisi 15, dan endpoint ini tidak punya pembatas laju.
- **Dampak & pemicu:** pengguna biasa yang sudah login dapat memperlambat API untuk semua pengguna dengan banyak permintaan paralel pada akunnya sendiri. Dengan sekitar 22 ms per permintaan, lonjakan lebih dari seribu berpotensi mencapai `acquire_timeout` 30 detik (perhitungan, tidak diuji). Tiap permintaan juga menambah satu baris revisi.
- **Mitigasi yang ada:** token gugur setelah commit pertama sehingga beban tidak berkelanjutan tanpa login ulang; akun hanya dibuat admin.
- **Standar:** ASVS 4.0.3 V11.1.4; OWASP API4:2023
- **Rekomendasi:** panggil `encode` sebelum `pool.begin()` di `change_password`. Cek ulang sesi pada A01-1 juga membuat sisa antrean gagal cepat.

### A01-6 — Tidak ada logout di server

- **Severity usulan:** LOW. **Confidence:** Tinggi
- **Lokasi:** `src/lib.rs:35-113` (tidak ada route logout), `src/auth.rs:78`
- **Bukti:** pencarian `logout` pada `src/` tidak menghasilkan apa pun. Sesi hanya berakhir lewat `exp`, rotasi `session_version`, atau restart.
- **Akar masalah:** kontrak lama memang tidak memiliki logout, dan satu `session_version` dipakai semua sesi akun.
- **Dampak & pemicu:** token yang tersalin tetap berlaku hingga 120 menit setelah pengguna "keluar" di frontend. Pengguna harus mengganti password untuk mencabutnya.
- **Mitigasi yang ada:** umur token pendek; ganti password mencabut semua token.
- **Standar:** ASVS 4.0.3 V3.3.1
- **Rekomendasi:** endpoint tambahan terautentikasi yang merotasi `session_version` akun sendiri. Ini aditif, tetapi mengakhiri semua perangkat sekaligus dan perlu didokumentasikan.

### A01-7 — Variabel bootstrap yang tertinggal dapat membuat admin baru

- **Severity usulan:** INFORMATIONAL. **Confidence:** Tinggi (dari kode, tidak diuji)
- **Lokasi:** `src/db/postgres_impl.rs:95-114`, `src/db/postgres_impl.rs:188-211`
- **Bukti:** keberadaan akun dicek hanya dengan `EMAIL=$1 AND IDENT_MASTER IS NULL`. Bila email admin pertama diubah dan `POSTGRES_BOOTSTRAP_USER` masih terpasang, restart berikutnya membuat admin kedua dengan email dan password awal. `POSTGRES_BOOTSTRAP_ADMIN_EMAIL` juga dijalankan pada setiap startup.
- **Akar masalah:** bootstrap terikat pada email, bukan pada keadaan "belum ada admin".
- **Dampak & pemicu:** bukan jalur penyerang langsung; perlu kelalaian operator ditambah perubahan email.
- **Mitigasi yang ada:** README, `docs/RAILWAY.md:46-48`, dan `SECURITY.md` meminta variabel dihapus setelah provisioning.
- **Standar:** ASVS 4.0.3 V2.5.4 (terkait akun bawaan)
- **Rekomendasi:** lewati bootstrap bila admin aktif level 4 sudah ada, dan log peringatan bila variabel masih terpasang.

### A01-8 — Hash lama tetap tersimpan pada akun dorman dan revisi historis

- **Severity usulan:** INFORMATIONAL (**keputusan desain terdokumentasi** di `SECURITY.md`). **Confidence:** Tinggi
- **Lokasi:** `src/db/postgres_impl.rs:41-43`, `src/db/postgres_impl.rs:53-55`, `src/auth.rs:112-116`
- **Bukti:** upgrade hanya terjadi saat login berhasil, dan hanya pada master serta revisi efektif.
- **Akar masalah:** migrasi bergantung pada login; revisi lama tidak dibersihkan.
- **Dampak & pemicu:** hanya relevan bila isi database atau backup bocor. SHA-1 tanpa salt dan SHA-256 satu putaran cepat dipecahkan. Jumlah baris terdampak di produksi tidak diketahui.
- **Mitigasi yang ada:** field kredensial di respons selalu null; upgrade otomatis saat login.
- **Standar:** ASVS 4.0.3 V2.4.1
- **Rekomendasi:** kosongkan `pwd`, `password`, `salt` pada revisi non-efektif setelah backup dan persetujuan pemilik, lalu tetapkan tenggat reset untuk akun dorman.

## 4. Diperiksa dan dinyatakan memadai

- **Kebingungan algoritma JWT:** tidak ada; algoritma ditetapkan server. `iss`/`aud` tidak divalidasi, tetapi kunci per proses hanya dipakai layanan ini, jadi header `Host` yang masuk ke `iss` tidak memberi hak apa pun.
- **Balapan login dan ganti password:** hash dan `session_version` dibaca dalam satu query; token yang terbit dari generasi lama langsung ditolak.
- **Pencabutan sesi:** token lama mendapat 401 setelah ganti password (tes lokal dan tes repo). Mengalihkan email ke akun lain tidak menghidupkan token lama karena `session_version` berbeda.
- **Otorisasi reset password:** mengubah akun lain memerlukan `UserAccount` level 4; kegagalan `actor_ident` tetap jatuh ke pemeriksaan itu.
- **Akun ganda, nonaktif, atau terhapus:** login dan sesi memerlukan tepat satu master aktif.
- **Dua versi login:** berbagi kuota dan penyimpanan; hash lama dikosongkan setelah upgrade, sehingga tidak ada jalur bypass.
- **Memori pembatas login:** kunci berupa digest tetap, maksimal 300 entri.
- **Kredensial di query string:** diterima oleh desain (`SECURITY.md`); log aplikasi memakai template route tanpa query.

## 5. Cakupan & keterbatasan

- Tes lokal memakai build release dan PostgreSQL 16 (produksi 17) pada mesin 4 CPU. Angka waktu hanya menunjukkan perbandingan.
- Konfigurasi gateway, pembatas edge, data akun nyata, dan nilai environment produksi tidak dapat diperiksa.
- Oracle dan memory hanya dilihat sepintas karena di luar target produksi. Pencatatan peristiwa keamanan dan otorisasi umum diserahkan ke agent lain.
