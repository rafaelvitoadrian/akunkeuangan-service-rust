# Verifikasi V1 — Autentikasi, sesi, dan bootstrap

Verifier independen; tidak menulis temuan yang diperiksa. Commit `562307e`. Sumber dibaca langsung, lalu perilaku diuji pada salinan repo di luar repositori dengan schema sementara di PostgreSQL 16 lokal. Tidak ada akses ke produksi dan tidak ada perubahan source.

## 1. Ringkasan

| ID | Verdict | Severity usulan → akhir | Confidence | Patchable |
| --- | --- | --- | --- | --- |
| A01-1 | VERIFIED | MEDIUM → MEDIUM | HIGH | partial |
| A01-2 | VERIFIED | MEDIUM → MEDIUM | HIGH | partial |
| A01-3 | VERIFIED | MEDIUM → MEDIUM | HIGH | partial |
| A01-4 | VERIFIED | LOW → LOW | HIGH | yes |
| A01-5 | VERIFIED | LOW → LOW | HIGH | yes |
| A01-6 | VERIFIED | LOW → LOW | HIGH | yes (endpoint aditif) |
| A01-7 | DUPLICATE (of A06-01) | INFORMATIONAL → ikut A06-01 | HIGH | lihat A06-01 |
| A01-8 | DUPLICATE (of A05-3) | INFORMATIONAL → ikut A05-3 | HIGH | lihat A05-3 |
| A04-4 | DUPLICATE (of A01-3) | MEDIUM → ikut A01-3 | HIGH | lihat A01-3 |
| A05-3 | VERIFIED | LOW → LOW | HIGH | partial |
| A06-01 | VERIFIED | MEDIUM → LOW | HIGH | yes |
| A06-02 | VERIFIED | LOW → LOW | HIGH | partial |
| A02-02 | VERIFIED | LOW → INFORMATIONAL | HIGH | partial |

Sepuluh temuan unik terverifikasi (3 MEDIUM, 6 LOW, 1 INFORMATIONAL) dan tiga duplikat. Tidak ada FALSE POSITIVE.

**Metode uji.** Build debug dengan `argon2` dan `blake2` dioptimalkan. Angka waktu hanya untuk perbandingan, bukan perkiraan produksi. Patch percobaan hanya ada di salinan uji.

## 2. Detail

### A01-1 — Ganti password tidak meminta password lama

- **Verdict:** VERIFIED. **Confidence:** HIGH. **Severity akhir:** MEDIUM
- **Lokasi terverifikasi:** `src/api/routes.rs:209-226`, `src/models.rs:221-228`, `src/db/postgres_impl.rs:1083-1108`
- **Kontrol kompensasi:** `exp` 120 menit; sesi lama dirotasi; reset oleh admin tersedia. `SECURITY.md:43` hanya menyatakan pengguna dapat mengganti password sendiri, tidak menyebut bahwa password lama tidak diminta.
- **Alasan:** direproduksi lewat HTTP. Token saja menghasilkan 200, password baru langsung berlaku, dan token lama mendapat 401. Dari 60 permintaan bersamaan dengan satu token, 60 berhasil dan menambah 60 baris. Penyerang tetap harus memegang token yang sah.
- **Standar:** V2.1.6 tepat. V3.7.1 kurang tepat, karena teksnya menerima sesi login yang valid sebagai salah satu pemenuhan.
- **Penilaian remediasi:** arah benar. Field `currentPassword` yang opsional tidak memberi perlindungan karena penyerang cukup tidak mengirimnya, dan mewajibkannya mengubah kontrak. `PUT /api/v2/user` juga menerima `password` tanpa password lama, tetapi hanya untuk pemegang level 4; jalur itu perlu dicakup atau dicatat.
- **Patchable:** partial. Flag konfigurasi yang default-nya mati, ditambah pengecekan ulang `session_version` setelah `lock_master`. Mengaktifkannya adalah keputusan pemilik.

### A01-2 — Tidak ada panjang minimum password

- **Verdict:** VERIFIED. **Confidence:** HIGH. **Severity akhir:** MEDIUM
- **Lokasi terverifikasi:** `src/api/routes.rs:218`; `src/db/postgres_impl.rs:606`, `:609`, `:100-103`, `:180-183`
- **Kontrol kompensasi:** Argon2id; 10 percobaan per menit per email.
- **Alasan:** password satu karakter diterima oleh `change-password` (200) dan `bootstrap_user`. Pembatas mengizinkan 600 percobaan per jam per akun, melebihi batas 100 per jam di ASVS V2.2.1, sehingga tidak cukup mengimbangi password sangat lemah.
- **Standar:** V2.1.1 dan V2.1.2 tepat. V2.1.7 (password bocor) tidak dipenuhi oleh rekomendasi ini.
- **Penilaian remediasi:** benar. Validasi di `save_user` otomatis berjalan setelah cek akun ada pada bootstrap, sehingga restart tidak gagal. Dampak ke tes lebih besar daripada yang ditulis: dengan minimum 12 karakter, **7 dari 9** tes di `tests/postgres_repository.rs` gagal, kebanyakan sejak bootstrap karena memakai password 7-8 karakter. Tes `contract` dan `request_compatibility` tetap lulus.
- **Patchable:** partial. Kode kecil dan bentuk respons tetap (400 yang sudah ada), tetapi request yang dulu diterima menjadi ditolak dan fixture tes harus diubah.

### A01-3 — Kuota login dapat dihabiskan pihak anonim

- **Verdict:** VERIFIED. **Confidence:** HIGH. **Severity akhir:** MEDIUM
- **Lokasi terverifikasi:** `src/api/login_limit.rs:18`, `:21`; `src/api/routes.rs:50`, `:116`
- **Kontrol kompensasi:** jendela pulih tiap 60 detik; sesi aktif tetap berjalan. Angka batas dan anjuran gateway didokumentasikan (`SECURITY.md:19`, `:66`).
- **Alasan:** direproduksi. Setelah 299 permintaan anonim (0,3 detik), login dengan password benar mendapat 429 di `/login` dan `/loginv2`. Batasnya memang terdokumentasi, tetapi konsekuensi penguncian semua pengguna sah oleh pihak anonim tidak. Batas per IP di gateway dapat meredam penguncian global, tetapi tidak menghentikan 10 permintaan per menit ke satu email dari banyak alamat. Keberadaan gateway tidak dapat diperiksa.
- **Standar:** V11.1.4 dan API4:2023 tepat. V2.2.1 relevan sebagian.
- **Penilaian remediasi:** perlu koreksi. Mengganti kunci menjadi hanya (sumber, email) menghapus batas per email terhadap tebakan terdistribusi; pertahankan juga bucket per email dengan ambang lebih tinggi. Aplikasi belum membaca alamat peer atau header proxy sama sekali.
- **Patchable:** partial. Pembatas per sumber hanya aman setelah header proxy tepercaya ditetapkan. Sisanya konfigurasi edge dan dokumentasi.

### A01-4 — Waktu respons login membedakan akun

- **Verdict:** VERIFIED. **Confidence:** HIGH pada tingkat repository; selisih lewat jaringan tidak diukur. **Severity akhir:** LOW
- **Lokasi terverifikasi:** `src/db/postgres_impl.rs:30`, `:33-45`
- **Kontrol kompensasi:** pesan dan status seragam; 300 percobaan per menit.
- **Alasan:** median 15 percobaan password salah: aktif 20,6 ms; tidak ada 0,20 ms; nonaktif 0,15 ms; hash lama 0,18 ms.
- **Standar:** CWE-208 dan WSTG-IDNT-04 tepat.
- **Penilaian remediasi:** benar dan diuji. Dengan verifikasi dummy pada kedua jalur gagal, keempat median menjadi 22,8-28,7 ms. Konsekuensinya, email tidak dikenal kini memakai slot Argon2, sehingga batas global 300 **harus tetap ada**. Hitung hash dummy saat startup agar permintaan pertama tidak lebih lambat.
- **Patchable:** yes. Kontrak tidak berubah dan 9/9 tes integrasi PostgreSQL lulus.

### A01-5 — Argon2 berjalan sambil menahan transaksi dan row lock

- **Verdict:** VERIFIED. **Confidence:** HIGH untuk antrean; kehabisan pool sampai 30 detik tidak diuji. **Severity akhir:** LOW
- **Lokasi terverifikasi:** `src/db/postgres_impl.rs:1085-1095`, `:607`, `:610`, `:128-129`
- **Kontrol kompensasi:** token gugur setelah commit pertama; akun hanya dibuat admin; login dibatasi.
- **Alasan:** saat 60 ganti password bersamaan, GET pengguna lain menunggu 1,6 detik. Penyerang harus sudah punya akun, dan gangguannya sementara.
- **Standar:** V11.1.4 dan API4:2023 tepat.
- **Penilaian remediasi:** benar dan diuji. Dengan `encode` sebelum `pool.begin()`, GET yang sama selesai dalam 15-32 ms. Ke-60 perubahan tetap berhasil dan menambah 60 baris, jadi pertumbuhan revisi dan antrean slot Argon2 (yang juga dipakai login) baru teratasi dengan cek ulang sesi atau pembatas laju.
- **Catatan duplikat:** akar masalah yang sama dengan A04-2 dan A05-5 (di luar daftar V1). Sebaiknya digabung.
- **Patchable:** yes, untuk `change_password`. `save_user` khusus admin dan perubahannya lebih luas.

### A01-6 — Tidak ada logout di server

- **Verdict:** VERIFIED. **Confidence:** HIGH. **Severity akhir:** LOW
- **Lokasi terverifikasi:** `src/lib.rs:35-113`, `src/auth.rs:78`
- **Kontrol kompensasi:** umur token 120 menit; ganti password mencabut semua token.
- **Alasan:** tidak ada route logout atau cara lain bagi pengguna untuk mencabut token selain mengganti password. Tidak disebut sebagai keputusan di `SECURITY.md`.
- **Standar:** V3.3.1 tepat.
- **Penilaian remediasi:** layak. `UPDATE users SET session_version=gen_random_uuid()` tidak ditimpa trigger, karena trigger hanya bereaksi pada kolom lain. Efeknya mengakhiri semua perangkat, dan baru berguna bila frontend memanggilnya. Tidak diuji.
- **Patchable:** yes, sebagai endpoint tambahan. Perlu persetujuan karena menambah permukaan API.

### A01-7 — Variabel bootstrap yang tertinggal

- **Verdict:** DUPLICATE (of A06-01). **Confidence:** HIGH. **Severity akhir:** mengikuti A06-01 (LOW)
- **Lokasi terverifikasi:** `src/db/postgres_impl.rs:95-114`, `:188-211`
- **Kontrol kompensasi, penilaian remediasi:** lihat A06-01.
- **Alasan:** kode, pemicu, dan dampak sama. Bagian tentang `POSTGRES_BOOTSTRAP_ADMIN_EMAIL` tercakup oleh A06-02.
- **Patchable:** lihat A06-01.

### A01-8 — Hash lama pada akun dorman dan revisi historis

- **Verdict:** DUPLICATE (of A05-3). **Confidence:** HIGH. **Severity akhir:** mengikuti A05-3 (LOW)
- **Lokasi terverifikasi:** `src/db/postgres_impl.rs:41-43`, `:53-55`
- **Kontrol kompensasi:** upgrade saat login.
- **Alasan:** sama dengan A05-3. Bagian akun dorman dan revisi historis sendiri adalah keputusan terdokumentasi (`SECURITY.md:15-17`) dan tidak akan menjadi temuan tanpa konsekuensi baru di A05-3.
- **Penilaian remediasi, Patchable:** lihat A05-3.

### A04-4 — Kuota login global

- **Verdict:** DUPLICATE (of A01-3). **Confidence:** HIGH. **Severity akhir:** mengikuti A01-3 (MEDIUM)
- **Lokasi terverifikasi:** `src/api/login_limit.rs:18`, `:21`
- **Kontrol kompensasi, Patchable:** lihat A01-3.
- **Alasan:** kode dan dampak sama.
- **Penilaian remediasi:** rekomendasinya lebih aman karena mempertahankan kuota yang ada, tetapi menambah bucket per sumber sebelum kuota global tidak mencegah penguncian satu email dari banyak alamat.

### A05-3 — Hash password lama pada revisi dan user terhapus

- **Verdict:** VERIFIED, terbatas pada konsekuensi yang tidak terdokumentasi. **Confidence:** HIGH. **Severity akhir:** LOW
- **Lokasi terverifikasi:** `src/db/postgres_impl.rs:53-55`, `:612-614`, `:967-969`, `:1096-1104`; `src/db/postgres_lifecycle.rs:251-256`
- **Kontrol kompensasi:** hash tidak dikirim ke klien; login hanya membaca master aktif. `SECURITY.md:17` mencatat revisi historis dan `:36-37` mencatat bahwa user terhapus mempertahankan datanya.
- **Alasan:** penyimpanannya sebagian besar terdokumentasi, tetapi dua efek berikut tidak:
  1. **Password lama dapat hidup kembali (direproduksi).** Setelah password diganti, admin menonaktifkan akun (tipe 5), menyunting revisi lama tanpa password, lalu mengaktifkan lagi. Hasilnya password **lama** diterima dan password **baru** ditolak.
  2. Penyuntingan profil oleh admin menyalin SHA-1/SHA-256 ke revisi baru (3 baris). Dua baris tetap berisi SHA-1 setelah `change_password`.

  Efek pertama hanya dapat dipicu admin level 4 dengan urutan yang tidak biasa.
- **Standar:** V2.4.1 tepat. V8.3.8 cocok sebagian.
- **Penilaian remediasi:** benar, tetapi mengosongkan hash revisi **tanpa** memperbaiki `save_user` membuat urutan di atas menulis `NULL` ke master dan mengunci akun. Perbaiki dulu `:613-614` agar mengambil kredensial dari baris master. Usulan ini belum diuji dan perlu diperiksa terhadap revisi pending.
- **Patchable:** partial. Perbaikan `save_user` kecil. Pembersihan data lama tidak dapat dibatalkan, jadi perlu backup dan persetujuan pemilik.

### A06-01 — Kredensial bootstrap lama membuat ulang administrator

- **Verdict:** VERIFIED. **Confidence:** HIGH. **Severity akhir:** LOW (turun dari MEDIUM)
- **Lokasi terverifikasi:** `src/db/postgres_impl.rs:95-107`, `:188-211`
- **Kontrol kompensasi:** `README.md:54`, `docs/RAILWAY.md:46-47`, dan `SECURITY.md:62` meminta variabel dihapus. Mengganti password saja tidak memicu masalah, dan user terhapus tetap mereservasi email.
- **Alasan:** direproduksi. Setelah email dan password admin diganti, `bootstrap_user` membuat akun baru yang dapat login dengan password awal dan memiliki level 4. Diturunkan karena butuh tiga syarat sekaligus: instruksi penghapusan diabaikan, email admin diubah, dan penyerang mengetahui kredensial awal.
- **Standar:** V2.5.4 cocok longgar. V2.10.2 mengatur akun layanan sehingga kurang tepat. CWE-1188 cocok.
- **Penilaian remediasi:** "lewati bila sudah ada admin level 4" menutup celah, tetapi juga menghilangkan cara operator membuat admin dengan email baru saat admin lama terkunci. Alternatif yang diuji lebih sempit: hapus syarat `AND IDENT_MASTER IS NULL` pada cek keberadaan. Revisi lama masih menyimpan email semula, sehingga akun tidak dibuat ulang, sedangkan email baru tetap dapat di-bootstrap. Batasnya: bila revisi yang memuat email itu pernah disunting langsung, jejaknya dapat hilang. Tambahkan juga `tracing::warn!` saat variabel masih terisi.
- **Patchable:** yes. Satu baris ditambah log; 9/9 tes integrasi PostgreSQL lulus.

### A06-02 — `POSTGRES_BOOTSTRAP_ADMIN_EMAIL` memberi ulang hak admin

- **Verdict:** VERIFIED. **Confidence:** HIGH untuk grant; startup penuh lewat `from_env` hanya dibaca dari kode. **Severity akhir:** LOW
- **Lokasi terverifikasi:** `src/db/postgres_impl.rs:109-113`; `src/db/postgres_security.rs:199-216`, `:349-350`
- **Kontrol kompensasi:** `.env.opensource.example:14-15` dan `docs/RAILWAY.md:46-47` meminta variabel dikosongkan. Profile yang dinonaktifkan tidak dihidupkan.
- **Alasan:** direproduksi. Setelah assignment dihapus, grant berikutnya mengembalikan level 4. Email yang tidak ada menghasilkan error yang diteruskan `?`, sehingga service gagal start. Kedua efek tidak terdokumentasi.
- **Standar:** V4.1.3 cukup tepat. V14.1 terlalu umum.
- **Penilaian remediasi:** "hanya bila belum ada admin level 4" tidak cocok, karena menggagalkan pemakaian sah untuk menambah admin saat admin lain masih ada. Bila dipasang di dalam `grant_security_admin`, tes `tests/postgres_repository.rs:994` juga akan gagal. Penanda per email di `systemprop` lebih tepat.
- **Patchable:** partial. Peringatan startup mudah; penanda sekali pakai perlu keputusan pemilik karena mengubah perilaku operasional.

### A02-02 — Pemulihan admin melaporkan sukses padahal hak tidak aktif

- **Verdict:** VERIFIED. **Confidence:** HIGH. **Severity akhir:** INFORMATIONAL (turun dari LOW)
- **Lokasi terverifikasi:** `src/db/postgres_security.rs:340-350`, `:204-214`, `:18`; `src/db/postgres_impl.rs:109-112`
- **Kontrol kompensasi:** operator dapat memakai email lain atau bootstrap baru.
- **Alasan:** direproduksi untuk profile kedaluwarsa dan akun Suspended: grant mengembalikan `Ok`, tetapi level 4 tetap tidak ada. Diturunkan karena sistem gagal ke arah aman dan tidak ada penyerang yang diuntungkan; ini masalah keandalan operasi.
- **Standar:** V4.1.5 tidak cocok. Requirement itu meminta kontrol akses gagal secara aman, dan itu yang terjadi.
- **Penilaian remediasi:** **jangan diterapkan sendirian.** Saat ini penonaktifan profile bertahan setelah restart. Membuat profile baru bila yang lama nonaktif akan membatalkan pencabutan itu di setiap restart dan memperburuk A06-02. Menggagalkan startup bila hak belum efektif juga membuat admin yang sengaja di-suspend menghentikan service selama variabel masih terpasang.
- **Patchable:** partial. Yang aman sekarang: periksa `require_function` setelah grant dan catat peringatan jelas sebagai ganti "assignment ready". Pembuatan profile baru menunggu perbaikan A06-02.

## 3. Keterbatasan

- Gateway, variabel Railway, dan data akun nyata tidak diperiksa. Uji memakai PostgreSQL 16, sedangkan produksi 17.
- Suite `tests/postgres_repository.rs` memerlukan `APP_UTC_OFFSET_MINUTES=420` seperti di CI. Tanpa itu satu tes gagal juga pada kode asli, dan kegagalan itu tidak terkait patch percobaan.
- Patch percobaan yang lulus 9/9 tes integrasi hanya mencakup A01-4, A01-5 (`change_password`), dan cek email A06-01. Usulan lain dinilai dari kode.
