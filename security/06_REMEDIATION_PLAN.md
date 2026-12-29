# 06 — Rencana Remediasi

Prioritas ditentukan oleh dampak, sensitivitas data, mitigasi yang ada, confidence, dan kerumitan perbaikan. Tidak ada skor CVSS
karena konteks produksi yang diperlukan tidak tersedia.

## Urutan kerja yang disarankan

| Tahap | Temuan | Alasan |
| --- | --- | --- |
| 1. Segera | SEC-001 | Instance 1.0.0 yang masih berjalan mengizinkan pengambilalihan akun |
| 2. Rilis 1.0.1 | SEC-006, SEC-008, SEC-009, SEC-010, SEC-011, SEC-013, SEC-018, SEC-019, SEC-028, SEC-030, SEC-032, SEC-038, SEC-040 | Perbaikan kode kecil tanpa keputusan tambahan |
| 3. Setelah pemeriksaan | SEC-003, SEC-007, SEC-025, SEC-033 | Mengubah perilaku atau bergantung pada data yang ada |
| 4. Konfigurasi | SEC-002, SEC-004, SEC-005 | Baru efektif setelah frontend, proxy, atau URL database disesuaikan |
| 5. Pipeline | SEC-021, SEC-022, SEC-023, SEC-024, SEC-034, SEC-037 | Tidak mengubah API |
| 6. Keputusan pemilik | SEC-012, SEC-016, SEC-017, SEC-026, SEC-035, SEC-036, SEC-039 | Belum ada patch; alasannya di bawah |

## Ringkasan

| ID | Severity | Confidence | Effort | Patch | Temuan |
| --- | --- | --- | --- | --- | --- |
| SEC-001 | HIGH | MEDIUM | Kecil untuk patch; sedang untuk rilis | sebagian | Rilis 1.0.0 mendahului perbaikan otorisasi, tetapi versi di HEAD masih 1.0.0 |
| SEC-002 | MEDIUM | HIGH | Kecil; perlu perubahan frontend | sebagian | Ganti password sendiri tidak meminta password lama |
| SEC-003 | MEDIUM | HIGH | Kecil | lengkap | Tidak ada panjang minimum password |
| SEC-004 | MEDIUM | HIGH | Kecil; perlu konfigurasi proxy | sebagian | Pihak anonim dapat menghabiskan kuota login semua pengguna |
| SEC-005 | MEDIUM | HIGH | Kecil | sebagian | TLS ke PostgreSQL bersifat oportunistik |
| SEC-006 | MEDIUM | HIGH | Kecil | sebagian | Argon2 berjalan sambil menahan koneksi database dan row lock |
| SEC-007 | MEDIUM | HIGH | Kecil; perlu cek data | lengkap | Teks tanpa batas panjang digandakan di setiap baris daftar |
| SEC-008 | MEDIUM | HIGH | Kecil | lengkap | Eksponen angka desimal tidak dibatasi |
| SEC-009 | MEDIUM | HIGH | Kecil | lengkap | Binding form berindeks mengalokasikan memori jauh di atas ukuran body |
| SEC-010 | MEDIUM | HIGH | Kecil | lengkap | Identitas JSON bertingkat menyalin subtree di setiap level |
| SEC-011 | LOW | HIGH | Kecil | lengkap | Waktu respons login membedakan akun yang ada |
| SEC-012 | LOW | HIGH | Kecil; perlu perubahan frontend | tidak ada | Tidak ada logout di server |
| SEC-013 | LOW | HIGH | Kecil | sebagian | Administrator terakhir dapat mengunci sistem |
| SEC-014 | LOW | HIGH | Kecil | lengkap | Seluruh revisi pengguna dibaca pada permintaan pengguna biasa |
| SEC-015 | LOW | HIGH | Kecil | sebagian | Tidak ada batas waktu statement dan header |
| SEC-016 | LOW | HIGH | Sedang | tidak ada | Daftar tanpa pagination |
| SEC-017 | LOW | HIGH | Sedang | tidak ada | API memakai superuser PostgreSQL di Compose |
| SEC-018 | LOW | HIGH | Kecil | sebagian | Menyunting revisi lama menghidupkan kembali password lama |
| SEC-019 | LOW | HIGH | Kecil | lengkap | Variabel bootstrap yang tertinggal membuat ulang administrator |
| SEC-020 | LOW | HIGH | Kecil | sebagian | Hak administrator diberikan ulang pada setiap startup |
| SEC-021 | LOW | HIGH | Kecil | lengkap | Contoh konfigurasi berisi password yang dapat dipakai |
| SEC-022 | LOW | HIGH | Kecil | lengkap | Skrip perekam fixture membocorkan password dan menulis data nyata ke path terlacak |
| SEC-023 | LOW | HIGH | Kecil | lengkap | GitLab menerbitkan image tanpa pemeriksaan RustSec dan Trivy |
| SEC-024 | LOW | HIGH | Kecil | lengkap | `Dockerfile.postgres` tertinggal dari Dockerfile utama |
| SEC-025 | LOW | HIGH | Kecil | lengkap | Compose membuka API HTTP di semua interface |
| SEC-026 | LOW | MEDIUM | Kecil | tidak ada | Railway CLI dipasang tanpa verifikasi integritas |
| SEC-027 | LOW | HIGH | Kecil | sebagian | Peristiwa keamanan tidak mencatat pelaku dan target |
| SEC-028 | LOW | HIGH | Kecil | lengkap | Reset password tercatat atas nama administrator yang salah |
| SEC-029 | INFORMATIONAL | HIGH | Kecil | lengkap | Pemberian hak admin melaporkan sukses walau tidak berpengaruh |
| SEC-030 | INFORMATIONAL | HIGH | Kecil | lengkap | Status respons membedakan akun milik orang lain dari akun yang tidak ada |
| SEC-031 | INFORMATIONAL | HIGH | Kecil | sebagian | Backend selain PostgreSQL tidak memeriksa hak |
| SEC-032 | INFORMATIONAL | HIGH | Kecil | lengkap | Karakter NUL dan nilai di luar rentang menghasilkan 500 |
| SEC-033 | INFORMATIONAL | HIGH | Kecil; perlu cek data | lengkap | Keunikan email master tidak ditegakkan database |
| SEC-034 | INFORMATIONAL | HIGH | Kecil | lengkap | Empat dependency langsung tidak dipakai |
| SEC-035 | INFORMATIONAL | HIGH | Kecil | tidak ada | Beberapa image dirujuk dengan tag yang dapat berubah |
| SEC-036 | INFORMATIONAL | HIGH | Kecil | tidak ada | Upload gagal pada Compose yang read-only |
| SEC-037 | INFORMATIONAL | HIGH | Kecil | sebagian | `SHA256SUMS` tidak sesuai dengan isi repositori |
| SEC-038 | INFORMATIONAL | HIGH | Kecil | lengkap | Penyebab error 500 tidak dicatat |
| SEC-039 | INFORMATIONAL | MEDIUM | Kecil | tidak ada | Pengguna biasa menerima identitas administrator pengubah terakhir |
| SEC-040 | INFORMATIONAL | HIGH | Kecil | lengkap | File log dibuat dengan izin default |

## Detail

### SEC-001 — Rilis 1.0.0 mendahului perbaikan otorisasi, tetapi versi di HEAD masih 1.0.0

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | HIGH / MEDIUM |
| Status verifikasi | VERIFIED |
| Komponen | Rilis dan distribusi |
| File dan baris | `Cargo.toml:3`, `README.md:35-44`, `compose.1.0.0.yaml:19`, `.github/workflows/ci.yml:65` |
| Standar | ASVS V14.2.1; NIST SSDF RV.2 |
| Akar masalah | Tag `v1.0.0` menunjuk commit `422974d`, sebelum pemeriksaan pemilik dan hak admin ditambahkan. Perbaikannya masuk ke HEAD tanpa kenaikan versi. |
| Dampak | Instance dari tag itu mengizinkan pengguna biasa mengganti password pengguna lain dan membaca akun pengguna lain. Keduanya direproduksi secara lokal pada kode tag tersebut. |
| Mitigasi yang ada | Kode HEAD sudah benar. Isi image `1.0.0` di registry dan ada tidaknya instance yang berjalan tidak diperiksa. |
| Perbaikan | Naikkan versi, peringatkan pengguna, terbitkan 1.0.1, dan ganti semua instance 1.0.0. Tinjau akun, role, dan perubahan password di instance lama. |
| Kebutuhan tes regresi | Pemeriksaan versi `scripts/publish-postgres-image.sh --check` dan build `--locked`. |
| Estimasi effort | Kecil untuk patch; sedang untuk rilis |
| Patch | `patches/SEC-001.patch` (sebagian) |

**Catatan:** Tag, publikasi image, dan pemberitahuan pengguna harus dilakukan pemilik. Severity turun ke MEDIUM bila pemilik memastikan 1.0.0 tidak pernah diterbitkan atau dijalankan.

### SEC-002 — Ganti password sendiri tidak meminta password lama

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | MEDIUM / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Autentikasi |
| File dan baris | `src/api/routes.rs:209-226`, `src/models.rs:221-228`, `src/db/postgres_impl.rs:1083-1108` |
| Standar | ASVS V2.1.6 |
| Akar masalah | DTO hanya memuat `identUser` dan `newPassword`; sesi yang sah dianggap cukup. |
| Dampak | Pemegang token curian dapat mengambil alih akun secara permanen dan mengeluarkan pemilik aslinya. |
| Mitigasi yang ada | Token berumur 120 menit; admin dapat mereset password. |
| Perbaikan | Verifikasi `currentPassword`, lalu wajibkan setelah frontend mengirimnya. |
| Kebutuhan tes regresi | Password lama yang salah atau kosong ditolak; klien lama tetap berjalan saat opsi mati. |
| Estimasi effort | Kecil; perlu perubahan frontend |
| Patch | `patches/SEC-002.patch` (sebagian) |

**Catatan:** Celah baru tertutup setelah `REQUIRE_CURRENT_PASSWORD=true` diaktifkan, dan hanya untuk pengguna biasa. Token administrator tetap dapat mengganti password apa pun, termasuk miliknya, lewat `PUT /api/v2/user`. Default-nya mati agar klien lama tidak rusak.

### SEC-003 — Tidak ada panjang minimum password

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | MEDIUM / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Autentikasi |
| File dan baris | `src/api/routes.rs:218`, `src/db/postgres_impl.rs:606`, `src/db/postgres_impl.rs:609`, `src/db/postgres_impl.rs:100-103` |
| Standar | ASVS V2.1.1 |
| Akar masalah | Kode hanya menolak password kosong. |
| Dampak | Password satu karakter diterima. Batas login 10 per menit per email tidak cukup melindungi password selemah itu. |
| Mitigasi yang ada | Argon2id dan batas percobaan login. |
| Perbaikan | Minimum 12 karakter untuk password baru, termasuk akun bootstrap baru. Login dengan password lama yang pendek tetap diterima. |
| Kebutuhan tes regresi | 11 karakter ditolak, 12 diterima, dihitung per karakter; login lama tetap bekerja. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-003.patch` (lengkap) |

**Catatan:** Mengubah perilaku: permintaan dengan password pendek kini mendapat 400. Daftar password bocor (V2.1.7) tidak dicakup.

### SEC-004 — Pihak anonim dapat menghabiskan kuota login semua pengguna

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | MEDIUM / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Autentikasi dan ketersediaan |
| File dan baris | `src/api/login_limit.rs:18`, `src/api/login_limit.rs:21`, `src/api/routes.rs:50`, `src/api/routes.rs:116` |
| Standar | ASVS V11.1.4; OWASP API4:2023 |
| Akar masalah | Batas 300 per menit berlaku global tanpa membedakan sumber. |
| Dampak | Sekitar 300 permintaan anonim per menit membuat semua login sah mendapat 429. |
| Mitigasi yang ada | Kuota pulih tiap 60 detik; sesi aktif tetap berjalan; `SECURITY.md` menganjurkan batas di gateway. |
| Perbaikan | Tambahkan batas per klien dari header proxy tepercaya, dan pertahankan batas per email serta batas global. |
| Kebutuhan tes regresi | Satu klien tidak dapat menghabiskan kuota; alamat diambil dari proxy terdekat. |
| Estimasi effort | Kecil; perlu konfigurasi proxy |
| Patch | `patches/SEC-004.patch` (sebagian) |

**Catatan:** Aktif hanya bila `LOGIN_CLIENT_IP_HEADER` diisi dan proxy selalu menimpa header itu. Penyerang dengan banyak alamat tetap perlu ditahan di edge.

### SEC-005 — TLS ke PostgreSQL bersifat oportunistik

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | MEDIUM / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Koneksi database |
| File dan baris | `src/db/postgres_impl.rs:76`, `docs/RAILWAY.md:34-36` |
| Standar | ASVS V9.2.1, V9.2.2 |
| Akar masalah | Tanpa `sslmode`, SQLx memakai `prefer` dan kembali ke koneksi polos bila server menolak TLS. |
| Dampak | Pihak di jalur jaringan dapat membaca password database dan data keuangan. Uji lokal dengan server tiruan memperlihatkan password uji dikirim polos. |
| Mitigasi yang ada | Jaringan privat Compose atau Railway mengurangi paparan. |
| Perbaikan | Pakai `sslmode=require` atau lebih ketat di luar jaringan privat. Beri peringatan saat startup dan sediakan opsi menolak start. |
| Kebutuhan tes regresi | Setiap mode `sslmode` diklasifikasikan benar; opsi wajib menolak mode yang longgar. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-005.patch` (sebagian) |

**Catatan:** Nilai `sslmode` produksi harus diatur pemilik. `require` mencegah koneksi polos, tetapi tidak memeriksa identitas server.

### SEC-006 — Argon2 berjalan sambil menahan koneksi database dan row lock

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | MEDIUM / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Password dan pool koneksi |
| File dan baris | `src/db/postgres_impl.rs:1085-1095`, `src/db/postgres_impl.rs:126-129`, `src/db/password.rs:6` |
| Standar | ASVS V11.1.4; OWASP API4:2023 |
| Akar masalah | `encode` dipanggil setelah `pool.begin()`, padahal hanya ada dua slot Argon2. |
| Dampak | Satu pengguna dengan 1.200 permintaan bersamaan menahan API bagi pengguna lain selama 28,8 detik. |
| Mitigasi yang ada | Token gugur setelah perubahan pertama, tetapi permintaan yang sudah berjalan tetap selesai. |
| Perbaikan | Hitung hash sebelum mengambil koneksi. |
| Kebutuhan tes regresi | Pembacaan pengguna lain tidak ikut antre di belakang ganti password. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-006.patch` (sebagian) |

**Catatan:** Koneksi database tidak lagi tertahan, tetapi login pengguna lain masih antre di dua slot Argon2: 15,1 detik saat 1.200 perubahan berjalan bersamaan. `REQUIRE_CURRENT_PASSWORD=true` menahan permintaan tanpa password lama. `save_user` (khusus admin) belum diubah.

### SEC-007 — Teks tanpa batas panjang digandakan di setiap baris daftar

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | MEDIUM / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | API keuangan |
| File dan baris | `src/db/postgres_impl.rs:473-489`, `src/db/postgres_impl.rs:697-699`, `src/db/postgres_impl.rs:823-827`, `src/db/postgres_impl.rs:885-901` |
| Standar | ASVS V5.1.4; OWASP API4:2023 |
| Akar masalah | Akun dan kategori disalin ke tiap transaksi, sedangkan panjang teksnya tidak dibatasi. |
| Dampak | Deskripsi 2 MB dengan 100 transaksi menghasilkan respons 200 MB dan RSS 430 MB dari satu GET. |
| Mitigasi yang ada | Body maksimum 2 MiB; hanya data milik sendiri; akun dibuat admin. |
| Perbaikan | Tolak teks di atas 4.000 karakter saat menulis. |
| Kebutuhan tes regresi | 4.000 karakter diterima, 4.001 ditolak pada akun, kategori, dan transaksi. |
| Estimasi effort | Kecil; perlu cek data |
| Patch | `patches/SEC-007.patch` (lengkap) |

**Catatan:** Sebelum rilis, periksa `max(length(kolom))` di produksi: PUT pada baris lama yang lebih panjang akan ditolak. Baris lama tidak dipotong.

### SEC-008 — Eksponen angka desimal tidak dibatasi

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | MEDIUM / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Parsing input |
| File dan baris | `src/util/jackson_serde.rs:36-51`, `migrations/postgres/0001_initial.sql:79` |
| Standar | ASVS V5.1.4; OWASP API4:2023 |
| Akar masalah | Nilai seperti `1e131071` diterima dan disimpan ringkas oleh PostgreSQL. |
| Dampak | Delapan karakter input menjadi 131.072 digit di setiap baris respons. Lima puluh transaksi menghasilkan 19,7 MB. |
| Mitigasi yang ada | Hanya data milik sendiri; PostgreSQL membatasi 131.072 digit. |
| Perbaikan | Batasi 38 digit bulat dan skala 38, dihitung tanpa mengekspansi eksponen. |
| Kebutuhan tes regresi | Nilai batas diterima dan nilai di luar batas ditolak, baik berupa angka maupun string. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-008.patch` (lengkap) |

**Catatan:** Nilai lama di database tidak diubah.

### SEC-009 — Binding form berindeks mengalokasikan memori jauh di atas ukuran body

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | MEDIUM / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Parsing input |
| File dan baris | `src/security.rs:293-302`, `src/api/security.rs:106-122` |
| Standar | ASVS V11.1.4; OWASP API4:2023 |
| Akar masalah | Batas 256 berlaku per array, bukan untuk seluruh permintaan. |
| Dampak | Body 400 KB memakai 369 MB, juga dari pengguna tanpa hak admin karena binding mendahului pemeriksaan hak. |
| Mitigasi yang ada | Sesi sah wajib; body maksimum 2 MiB. |
| Perbaikan | Batasi total elemen per permintaan menjadi 65.536. |
| Kebutuhan tes regresi | Form renggang ditolak; form rapat 256 elemen tetap diterima. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-009.patch` (lengkap) |

**Catatan:** Form dengan objek bertingkat masih memakai sekitar 109 kali ukuran body (218 MiB untuk body maksimum 2 MiB), mendekati JSON biasa (141 MiB).

### SEC-010 — Identitas JSON bertingkat menyalin subtree di setiap level

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | MEDIUM / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Parsing input |
| File dan baris | `src/util/jackson_serde.rs:104-111` |
| Standar | ASVS V11.1.4; OWASP API4:2023 |
| Akar masalah | `value.clone()` dijalankan untuk setiap `id` atau `entityIdent`, termasuk yang bertingkat. |
| Dampak | Body kecil dapat memakai CPU jauh lebih besar daripada body biasa berukuran sama. |
| Mitigasi yang ada | Kedalaman JSON maksimum 128; body maksimum 2 MiB; sesi wajib. |
| Perbaikan | Pindahkan nilai terakhir satu kali, tanpa menyalin. |
| Kebutuhan tes regresi | Hasil normalisasi tetap sama; waktunya sebanding dengan JSON biasa. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-010.patch` (lengkap) |

### SEC-011 — Waktu respons login membedakan akun yang ada

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | LOW / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Autentikasi |
| File dan baris | `src/db/postgres_impl.rs:30`, `src/db/postgres_impl.rs:33-45` |
| Standar | CWE-208; WSTG-IDNT-04 |
| Akar masalah | Argon2 hanya dijalankan bila akun aktif dan sudah memakai hash baru. |
| Dampak | Email terdaftar dapat ditebak dari waktu respons (20,6 ms dibanding 0,2 ms di tingkat repository). |
| Mitigasi yang ada | Pesan seragam; batas login global. |
| Perbaikan | Jalankan verifikasi tiruan pada jalur gagal lainnya. |
| Kebutuhan tes regresi | Waktu akun tidak ada, nonaktif, dan lama setara dengan akun aktif. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-011.patch` (lengkap) |

**Catatan:** Batas login global harus tetap ada karena email acak kini ikut memakai slot Argon2.

### SEC-012 — Tidak ada logout di server

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | LOW / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Sesi |
| File dan baris | `src/lib.rs:35-113`, `src/auth.rs:78` |
| Standar | ASVS V3.3.1 |
| Akar masalah | Tidak ada endpoint yang memutar `session_version` atas permintaan pengguna. |
| Dampak | Token yang bocor berlaku sampai 120 menit setelah pengguna merasa sudah keluar. |
| Mitigasi yang ada | Umur token 120 menit; ganti password mencabut semua token. |
| Perbaikan | Tambahkan endpoint logout yang memutar `session_version`. |
| Kebutuhan tes regresi | Token lama mendapat 401 setelah logout. |
| Estimasi effort | Kecil; perlu perubahan frontend |
| Patch | Tidak dibuat |

**Catatan:** Menambah endpoint publik memerlukan persetujuan pemilik, dan hanya berguna bila frontend memanggilnya.

### SEC-013 — Administrator terakhir dapat mengunci sistem

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | LOW / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Otorisasi |
| File dan baris | `src/db/postgres_impl.rs:989-998`, `src/db/postgres_security.rs:283-329`, `src/db/postgres_impl.rs:949-976` |
| Standar | ASVS V11.1.1 (logika bisnis) |
| Akar masalah | Tidak ada pemeriksaan bahwa masih ada admin efektif setelah perubahan. |
| Dampak | Kesalahan admin, atau dua admin yang saling mencabut hak, membuat sistem tanpa admin. |
| Mitigasi yang ada | Admin tidak dapat menghapus dirinya; operator dapat memulihkan lewat variabel lingkungan. |
| Perbaikan | Serialkan perubahan hak dan tolak dengan 409 bila tidak ada admin tersisa. |
| Kebutuhan tes regresi | Tiga jalur penguncian mendapat 409; admin kedua membuka kembali operasi itu. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-013.patch` (sebagian) |

**Catatan:** Penguncian langsung dan perubahan bersamaan tertutup. Admin terakhir masih dapat mengisi tanggal deaktivasi di masa depan dan kehilangan akses pada tanggal itu; melarangnya perlu keputusan pemilik. `save_user` menghitung Argon2 sambil memegang kunci admin, sehingga penulisan admin lain dapat gagal bila antrean Argon2 melebihi 30 detik.

### SEC-014 — Seluruh revisi pengguna dibaca pada permintaan pengguna biasa

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | LOW / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | API pengguna |
| File dan baris | `src/db/postgres_impl.rs:327-330`, `src/db/postgres_security_graph.rs:22-28`, `src/api/security.rs:46`, `src/api/routes.rs:183` |
| Standar | OWASP API4:2023; ASVS V11.1.4 |
| Akar masalah | `raw_users` memuat semua baris, termasuk revisi yang tidak pernah dirujuk. |
| Dampak | Biaya setiap permintaan naik seiring jumlah revisi (96 ms pada 5.000 baris). |
| Mitigasi yang ada | Hash tidak dikirim ke klien; biayanya kecil pada ukuran wajar. |
| Perbaikan | Muat hanya baris master dan baris yang dirujuk. |
| Kebutuhan tes regresi | Nama pengubah terakhir dan model revisi tetap sama. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-014.patch` (lengkap) |

**Catatan:** Tes regresinya hanya menjaga perilaku lama dan juga lulus pada kode asli. Kecepatannya diukur terpisah.

### SEC-015 — Tidak ada batas waktu statement dan header

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | LOW / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Ketersediaan |
| File dan baris | `src/db/postgres_impl.rs:126-141`, `src/main.rs:51` |
| Standar | OWASP API4:2023 |
| Akar masalah | `statement_timeout` bernilai 0 dan `axum::serve` tidak memiliki batas waktu header. |
| Dampak | Statement yang macet menahan koneksi pool; klien lambat menahan soket. |
| Mitigasi yang ada | `acquire_timeout` 30 detik; edge mungkin menutup koneksi lambat. |
| Perbaikan | Pasang `statement_timeout` 30 detik kecuali untuk migrasi. Batasi header lambat di reverse proxy. |
| Kebutuhan tes regresi | Statement yang terkunci berhenti, dan koneksi kembali dapat dipakai. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-015.patch` (sebagian) |

**Catatan:** Header lambat tidak ditutup patch ini dan perlu ditangani di edge.

### SEC-016 — Daftar tanpa pagination

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | LOW / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | API keuangan |
| File dan baris | `src/db/postgres_impl.rs:430-432`, `src/db/postgres_impl.rs:1162-1164`, `src/api/routes.rs:500-502` |
| Standar | OWASP API4:2023 |
| Akar masalah | Kontrak lama mengembalikan daftar penuh. |
| Dampak | 100.000 transaksi menghasilkan 143 MB dan RSS 324 MB untuk satu permintaan. |
| Mitigasi yang ada | Hanya data milik sendiri; dukungan gzip. |
| Perbaikan | Tambahkan parameter pagination opsional bersama frontend. |
| Kebutuhan tes regresi | Urutan dan kelengkapan halaman; perilaku default tetap. |
| Estimasi effort | Sedang |
| Patch | Tidak dibuat |

**Catatan:** Tes yang ada menegaskan daftar penuh sebagai kontrak, jadi perubahan ini keputusan pemilik.

### SEC-017 — API memakai superuser PostgreSQL di Compose

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | LOW / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Database |
| File dan baris | `compose.yaml:7`, `compose.yaml:26`, `compose.latest.yaml:7`, `compose.postgres.yaml:6` |
| Standar | ASVS V1.2.1, V14.1.1 |
| Akar masalah | `POSTGRES_USER` image resmi adalah superuser dan dipakai langsung oleh API. |
| Dampak | Bila API dikuasai penyerang, dampaknya meluas ke seluruh server database. |
| Mitigasi yang ada | Query memakai bind; database tidak dibuka ke jaringan luar. |
| Perbaikan | Pisahkan role migrasi dan role runtime dengan hak minimum. |
| Kebutuhan tes regresi | Startup dan seluruh tes integrasi dengan role runtime. |
| Estimasi effort | Sedang |
| Patch | Tidak dibuat |

**Catatan:** Kumpulan GRANT belum diuji, init script tidak berjalan pada volume lama, dan role Railway tidak diketahui.

### SEC-018 — Menyunting revisi lama menghidupkan kembali password lama

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | LOW / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Password |
| File dan baris | `src/db/postgres_impl.rs:612-614`, `src/db/postgres_lifecycle.rs:251-256` |
| Standar | ASVS V2.4.1 |
| Akar masalah | `save_user` menyalin kredensial dari revisi yang disunting, bukan dari baris master. |
| Dampak | Password yang sudah diganti dapat berlaku kembali tanpa peringatan. |
| Mitigasi yang ada | Hanya admin level 4 dengan urutan yang tidak biasa. |
| Perbaikan | Ambil kredensial dari master, kecuali revisi itu masih pending. |
| Kebutuhan tes regresi | Password baru tetap berlaku setelah revisi lama disunting. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-018.patch` (sebagian) |

**Catatan:** Hash lama pada revisi historis tidak dihapus: tindakan itu tidak dapat dibatalkan dan perlu backup serta persetujuan.

### SEC-019 — Variabel bootstrap yang tertinggal membuat ulang administrator

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | LOW / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Bootstrap |
| File dan baris | `src/db/postgres_impl.rs:95-107`, `src/db/postgres_impl.rs:188-211` |
| Standar | CWE-1188; ASVS V2.5.4 (sebagian) |
| Akar masalah | Pemeriksaan keberadaan hanya melihat email master saat ini. |
| Dampak | Setelah email admin diubah, restart membuat admin baru dengan password awal. |
| Mitigasi yang ada | Dokumentasi meminta variabel dihapus. |
| Perbaikan | Periksa email di semua revisi dan beri peringatan selama variabel masih terisi. |
| Kebutuhan tes regresi | Admin yang diganti emailnya tidak dibuat ulang; email baru tetap dapat di-bootstrap. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-019.patch` (lengkap) |

**Catatan:** Hapus kedua variabel bootstrap sebelum upgrade: bila email admin sudah diganti dan keduanya masih berisi email lama, service menolak start. Perbaikan tidak berlaku bila revisi yang memuat email lama pernah disunting langsung.

### SEC-020 — Hak administrator diberikan ulang pada setiap startup

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | LOW / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Bootstrap |
| File dan baris | `src/db/postgres_impl.rs:109-113`, `src/db/postgres_security.rs:199-216` |
| Standar | ASVS V4.1.3 |
| Akar masalah | `POSTGRES_BOOTSTRAP_ADMIN_EMAIL` diproses setiap kali service start. |
| Dampak | Hak yang sudah dicabut kembali setelah restart. |
| Mitigasi yang ada | Dokumentasi meminta variabel dikosongkan. |
| Perbaikan | Beri peringatan; pertimbangkan penanda sekali pakai. |
| Kebutuhan tes regresi | Tidak ada tes otomatis: hanya teks log yang berubah. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-020.patch` (sebagian) |

**Catatan:** Hanya peringatan. Penanda sekali pakai mengubah prosedur operasional dan perlu keputusan pemilik.

### SEC-021 — Contoh konfigurasi berisi password yang dapat dipakai

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | LOW / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Konfigurasi |
| File dan baris | `.env.postgres.example:5`, `.env.postgres.example:23` |
| Standar | ASVS V2.10.2; CWE-1188 |
| Akar masalah | Placeholder adalah nilai yang sah, sehingga database berjalan dengan password yang diketahui umum. |
| Dampak | Akses database dengan password contoh bila operator lupa menggantinya. |
| Mitigasi yang ada | Port database Compose hanya terbuka di loopback. |
| Perbaikan | Kosongkan kedua nilai agar Compose menolak start. |
| Kebutuhan tes regresi | `docker compose config` gagal saat password kosong. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-021.patch` (lengkap) |

### SEC-022 — Skrip perekam fixture membocorkan password dan menulis data nyata ke path terlacak

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | LOW / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Alat pengembang |
| File dan baris | `scripts/record-golden.sh:16`, `scripts/record-golden.sh:28`, `scripts/record-golden.sh:31` |
| Standar | ASVS V8.3.1 |
| Akar masalah | Password masuk ke URL dan argumen proses; keluaran ditulis ke `golden/`. |
| Dampak | Password terbaca di log atau daftar proses, dan data nyata dapat ikut ter-commit. |
| Mitigasi yang ada | `golden/README.md` melarang rekaman produksi. |
| Perbaikan | Kirim password lewat stdin dan tulis keluaran ke `.runtime/golden`. |
| Kebutuhan tes regresi | Uji terhadap server tiruan: password tidak ada di URL maupun argumen proses. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-022.patch` (lengkap) |

**Catatan:** Jangan lupa menyalin fixture sintetis secara manual.

### SEC-023 — GitLab menerbitkan image tanpa pemeriksaan RustSec dan Trivy

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | LOW / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | CI/CD |
| File dan baris | `.gitlab-ci.yml:26-39`, `.gitlab-ci.yml:62-70` |
| Standar | ASVS V14.2.1, V1.14.3 |
| Akar masalah | Pemeriksaan hanya dipasang di GitHub Actions, sedangkan image diterbitkan GitLab. |
| Dampak | Image dengan advisory yang sudah diketahui dapat terbit. |
| Mitigasi yang ada | GitHub Actions menjalankan kedua pemeriksaan pada source yang sama. |
| Perbaikan | Jalankan kedua pemeriksaan di GitLab sebelum publikasi. |
| Kebutuhan tes regresi | Pipeline GitLab setelah patch dipasang. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-023.patch` (lengkap) |

**Catatan:** Tidak dapat diuji di sini: tidak ada GitLab runner dan daemon Docker.

### SEC-024 — `Dockerfile.postgres` tertinggal dari Dockerfile utama

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | LOW / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Container |
| File dan baris | `Dockerfile.postgres:20`, `compose.postgres.yaml:23`, `compose.postgres.external.yaml:8` |
| Standar | ASVS V14.1.1 |
| Akar masalah | Dua Dockerfile dipelihara terpisah dan hanya satu yang dipindai. |
| Dampak | Compose lokal memakai image dasar yang tidak dipatok dan tidak dipindai. |
| Mitigasi yang ada | Hanya memengaruhi build lokal. |
| Perbaikan | Arahkan kedua file Compose ke `Dockerfile`. |
| Kebutuhan tes regresi | `docker compose config` dan build image. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-024.patch` (lengkap) |

**Catatan:** Build image tidak diuji di sini. File lama tidak dihapus.

### SEC-025 — Compose membuka API HTTP di semua interface

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | LOW / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Container |
| File dan baris | `compose.yaml:38`, `compose.latest.yaml:38`, `compose.1.0.0.yaml:38`, `compose.postgres.yaml:41`, `compose.postgres.external.yaml:16`, `compose.gitlab-postgres.yaml:13` |
| Standar | ASVS V9.1.1 |
| Akar masalah | Port dipublikasikan tanpa alamat host. |
| Dampak | Token dan password melintas tanpa enkripsi di jaringan yang dapat mencapai host. |
| Mitigasi yang ada | Anjuran HTTPS di `SECURITY.md`. |
| Perbaikan | Bind ke 127.0.0.1 secara default, dengan `HOST_BIND` sebagai pilihan. |
| Kebutuhan tes regresi | `docker compose config` menampilkan `host_ip: 127.0.0.1`. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-025.patch` (lengkap) |

**Catatan:** Mengubah default: klien LAN dan reverse proxy di host lain perlu `HOST_BIND`.

### SEC-026 — Railway CLI dipasang tanpa verifikasi integritas

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | LOW / MEDIUM |
| Status verifikasi | VERIFIED |
| Komponen | CI/CD |
| File dan baris | `.github/workflows/ci.yml:97-102` |
| Standar | ASVS V10.3.2 |
| Akar masalah | `npm install --global` memasang paket yang mengunduh binary, tanpa checksum di repositori. |
| Dampak | Paket yang disusupi berjalan di job yang memegang `RAILWAY_TOKEN`. |
| Mitigasi yang ada | Versi dipatok; token hanya diberikan pada langkah tertentu. |
| Perbaikan | Unduh binary rilis dan periksa checksum yang diverifikasi pemilik. |
| Kebutuhan tes regresi | Job deploy gagal bila checksum berbeda. |
| Estimasi effort | Kecil |
| Patch | Tidak dibuat |

**Catatan:** Checksum harus diperoleh dan diperiksa pemilik; nilainya tidak boleh dikarang.

### SEC-027 — Peristiwa keamanan tidak mencatat pelaku dan target

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | LOW / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Logging |
| File dan baris | `src/api/request_log.rs:7-8`, `src/api/routes.rs:50-52`, `src/api/routes.rs:64-67`, `src/api/routes.rs:126-130`, `src/api/security.rs:29-35` |
| Standar | ASVS V7.1.4, V7.2.1, V7.2.2 |
| Akar masalah | Log hanya memuat request ID, method, dan template path. |
| Dampak | Login gagal, penolakan hak, dan perubahan role tidak dapat dikaitkan dengan seseorang. |
| Mitigasi yang ada | Tabel `users` dan `userrole` menyimpan pengubah terakhir. |
| Perbaikan | Catat ID pelaku dan target pada span permintaan, tanpa email. |
| Kebutuhan tes regresi | ID muncul di log; email dan password tidak. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-027.patch` (sebagian) |

**Catatan:** Kolom pelaku pada tabel profile memerlukan migrasi terpisah. Alamat sumber tidak dicatat.

### SEC-028 — Reset password tercatat atas nama administrator yang salah

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | LOW / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Jejak audit |
| File dan baris | `src/db/postgres_impl.rs:1083-1108`, `src/api/routes.rs:221-226` |
| Standar | ASVS V7.1.4, V7.2.2 |
| Akar masalah | `change_password` tidak menerima pelaku dan mempertahankan nilai lama. |
| Dampak | Database menunjuk admin sebelumnya sebagai pelaku reset. |
| Mitigasi yang ada | Revisi dan waktu perubahan tersimpan. |
| Perbaikan | Teruskan ID pelaku ke repository. |
| Kebutuhan tes regresi | Dengan dua admin, pelaku yang tercatat di master dan revisi benar. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-028.patch` (lengkap) |

### SEC-029 — Pemberian hak admin melaporkan sukses walau tidak berpengaruh

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | INFORMATIONAL / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Bootstrap |
| File dan baris | `src/db/postgres_security.rs:340-350`, `src/db/postgres_impl.rs:109-112` |
| Standar | Keandalan operasi |
| Akar masalah | Grant tidak memeriksa hasil akhirnya. |
| Dampak | Operator mengira pemulihan admin berhasil. |
| Mitigasi yang ada | Sistem gagal ke arah aman. |
| Perbaikan | Periksa hak setelah grant dan beri peringatan. |
| Kebutuhan tes regresi | Tidak ada tes otomatis: hanya teks log yang berubah. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-029.patch` (lengkap) |

### SEC-030 — Status respons membedakan akun milik orang lain dari akun yang tidak ada

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | INFORMATIONAL / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Otorisasi |
| File dan baris | `src/db/postgres_impl.rs:668-671` |
| Standar | ASVS V4.2.1 |
| Akar masalah | Validasi lifecycle berjalan sebelum pemeriksaan pemilik. |
| Dampak | Pengguna dapat mengetahui bahwa suatu ID akun ada. |
| Mitigasi yang ada | ID berurutan; tidak ada data yang dikembalikan. |
| Perbaikan | Periksa pemilik lebih dahulu. |
| Kebutuhan tes regresi | Keempat kombinasi menghasilkan 404. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-030.patch` (lengkap) |

### SEC-031 — Backend selain PostgreSQL tidak memeriksa hak

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | INFORMATIONAL / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Arsitektur |
| File dan baris | `src/db/mod.rs:42-44`, `src/db/mod.rs:85-89` |
| Standar | ASVS V4.1.5 |
| Akar masalah | Implementasi default pada trait mengizinkan semua pemanggil. |
| Dampak | Bila backend Oracle diekspos, setiap pengguna dapat memakai endpoint admin. |
| Mitigasi yang ada | Oracle dan memory dinyatakan di luar cakupan produksi. |
| Perbaikan | Tulis peringatan yang jelas di kode dan dokumentasi. |
| Kebutuhan tes regresi | Tidak berlaku (dokumentasi). |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-031.patch` (sebagian) |

**Catatan:** Hanya dokumentasi. Jalur Oracle tidak dapat dikompilasi di sini.

### SEC-032 — Karakter NUL dan nilai di luar rentang menghasilkan 500

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | INFORMATIONAL / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Penanganan error |
| File dan baris | `src/api/routes.rs:42`, `src/api/routes.rs:109`, `src/api/security.rs:37-41`, `src/api/routes.rs:535` |
| Standar | ASVS V7.4.1 |
| Akar masalah | Kesalahan data PostgreSQL (SQLSTATE kelas 22) tidak dipetakan. |
| Dampak | Kesalahan klien tampak sebagai gangguan server dan mengotori pemantauan. |
| Mitigasi yang ada | Respons tidak membocorkan detail. |
| Perbaikan | Kembalikan 400. |
| Kebutuhan tes regresi | NUL pada login dan nama akun menghasilkan 400. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-032.patch` (lengkap) |

### SEC-033 — Keunikan email master tidak ditegakkan database

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | INFORMATIONAL / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Database |
| File dan baris | `migrations/postgres/0001_initial.sql:51`, `src/db/postgres_impl.rs:595-600` |
| Standar | ASVS V1.11.1 |
| Akar masalah | Indeks email tidak unik; keunikan hanya dijaga aplikasi. |
| Dampak | Penulisan di luar aplikasi dapat membuat duplikat, dan login kedua akun itu gagal. |
| Mitigasi yang ada | Advisory lock per email pada jalur aplikasi. |
| Perbaikan | Tambahkan indeks unik parsial setelah data diperiksa. |
| Kebutuhan tes regresi | Penyisipan duplikat ditolak; jumlah migrasi menjadi 5. |
| Estimasi effort | Kecil; perlu cek data |
| Patch | `patches/SEC-033.patch` (lengkap) |

**Catatan:** TIDAK masuk ALL_SECURITY_FIXES.patch. Bila ada duplikat, migrasi gagal dan service tidak start.

### SEC-034 — Empat dependency langsung tidak dipakai

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | INFORMATIONAL / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Dependency |
| File dan baris | `Cargo.toml:35`, `Cargo.toml:42`, `Cargo.toml:61-62`, `src/auth.rs:11` |
| Standar | ASVS V14.2.2 |
| Akar masalah | Sisa kode lama. |
| Dampak | Permukaan supply chain lebih besar daripada yang dibutuhkan. |
| Mitigasi yang ada | RustSec memeriksa lockfile. |
| Perbaikan | Hapus dari manifest dan lockfile. |
| Kebutuhan tes regresi | Build dan seluruh tes tetap lulus. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-034.patch` (lengkap) |

**Catatan:** Feature `oracle` tidak dibangun; pencarian tidak menemukan pemakaian di sana.

### SEC-035 — Beberapa image dirujuk dengan tag yang dapat berubah

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | INFORMATIONAL / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Container |
| File dan baris | `Dockerfile:3`, `.gitlab-ci.yml:27`, `.gitlab-ci.yml:44`, `compose.yaml:4`, `.github/workflows/ci.yml:24` |
| Standar | ASVS V10.3.2 |
| Akar masalah | Tag dipakai tanpa digest. |
| Dampak | Build yang sama dapat memakai isi image yang berbeda. |
| Mitigasi yang ada | Image runtime utama sudah dipatok digest. |
| Perbaikan | Patok digest dan pasang pembaruan otomatis. |
| Kebutuhan tes regresi | Build ulang dengan digest. |
| Estimasi effort | Kecil |
| Patch | Tidak dibuat |

**Catatan:** Digest harus diambil dari registry, yang tidak diakses. Tanpa pembaruan otomatis, digest membekukan patch keamanan.

### SEC-036 — Upload gagal pada Compose yang read-only

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | INFORMATIONAL / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Container |
| File dan baris | `compose.yaml:40-42`, `Dockerfile:41-42`, `src/api/upload.rs:157` |
| Standar | Cacat fungsional |
| Akar masalah | Filesystem read-only tanpa volume untuk `/app/uploads`. |
| Dampak | Upload selalu gagal pada deployment Compose. |
| Mitigasi yang ada | Gagal ke arah aman. |
| Perbaikan | Pasang volume upload dan perluas smoke test. |
| Kebutuhan tes regresi | Smoke test upload dengan `--read-only`. |
| Estimasi effort | Kecil |
| Patch | Tidak dibuat |

**Catatan:** Bukan masalah keamanan, dan perbaikannya perlu smoke test Docker yang tidak tersedia di sini.

### SEC-037 — `SHA256SUMS` tidak sesuai dengan isi repositori

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | INFORMATIONAL / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Rilis |
| File dan baris | `SHA256SUMS:1`, `docs/OPEN-SOURCE-RELEASE.md:21` |
| Standar | NIST SSDF PS.2 |
| Akar masalah | Manifest dibuat untuk snapshot 1.0.0 dan tidak diperbarui. |
| Dampak | Pemeriksaan integritas gagal pada checkout yang sah, sehingga peringatannya diabaikan. |
| Mitigasi yang ada | Git menyimpan integritas source. |
| Perbaikan | Jelaskan cakupan manifest dan buat ulang pada setiap rilis. |
| Kebutuhan tes regresi | Tidak berlaku (dokumentasi). |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-037.patch` (sebagian) |

**Catatan:** Manifest tidak dibuat ulang; itu bagian dari proses rilis.

### SEC-038 — Penyebab error 500 tidak dicatat

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | INFORMATIONAL / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Logging |
| File dan baris | `src/api/routes.rs:163`, `src/api/routes.rs:185`, `src/api/security.rs:42`, `src/api/auth_middleware.rs:48` |
| Standar | ASVS V7.1.4 |
| Akar masalah | `Err(_)` membuang error. |
| Dampak | Gangguan database dan serangan sulit dibedakan saat insiden. |
| Mitigasi yang ada | Request ID dan status tercatat. |
| Perbaikan | Catat SQLSTATE, tabel, dan constraint tanpa pesan database. |
| Kebutuhan tes regresi | Kode muncul di log, nilai baris tidak. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-038.patch` (lengkap) |

### SEC-039 — Pengguna biasa menerima identitas administrator pengubah terakhir

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | INFORMATIONAL / MEDIUM |
| Status verifikasi | VERIFIED |
| Komponen | Privasi |
| File dan baris | `src/api/routes.rs:176-183`, `src/db/postgres_security_graph.rs:193-207` |
| Standar | ASVS V8.3.4 (sebagian) |
| Akar masalah | DTO lama menyertakan objek `lastUpdateUser`. |
| Dampak | Nama dan email admin terlihat oleh pengguna yang datanya ia ubah. |
| Mitigasi yang ada | Field kredensial selalu `null`. |
| Perbaikan | Kosongkan nilainya untuk pemohon tanpa level 2. |
| Kebutuhan tes regresi | Kunci JSON tetap; nilai kosong bagi pengguna biasa. |
| Estimasi effort | Kecil |
| Patch | Tidak dibuat |

**Catatan:** Mengubah isi respons lama; pemilik perlu memastikan frontend tidak menampilkannya.

### SEC-040 — File log dibuat dengan izin default

| Atribut | Nilai |
| --- | --- |
| Severity / confidence | INFORMATIONAL / HIGH |
| Status verifikasi | VERIFIED |
| Komponen | Logging |
| File dan baris | `src/util/logging.rs:29-33` |
| Standar | ASVS V7.3.3 |
| Akar masalah | `OpenOptions` memakai umask proses. |
| Dampak | Pengguna lokal lain dapat membaca log. |
| Mitigasi yang ada | Log produksi memakai stdout. |
| Perbaikan | Buat file baru dengan mode 0600. |
| Kebutuhan tes regresi | Mode file baru 0600 dan isi ditambahkan di akhir. |
| Estimasi effort | Kecil |
| Patch | `patches/SEC-040.patch` (lengkap) |

**Catatan:** File yang sudah ada perlu di-`chmod` operator.
