# Verifikasi V2 — Pemakaian sumber daya

Verifikator independen atas A04-1, A04-2, A04-3, A04-5, A04-6, A04-7, A01-5, dan A05-5. Target: commit `562307e`, backend PostgreSQL.

Setiap klaim diperiksa ulang di source. Perilaku yang murah diuji diukur sendiri: build release, in-process, 4 CPU, PostgreSQL 16 lokal, schema sekali pakai.
Angka absolut hanya berlaku untuk mesin ini.

## Ringkasan

| ID | Verdict | Severity akhir | Confidence | Patchable |
| --- | --- | --- | --- | --- |
| A04-1 | VERIFIED | MEDIUM (turun dari HIGH) | HIGH | partial |
| A04-2 | VERIFIED | MEDIUM | HIGH | yes |
| A04-3 | VERIFIED | LOW (turun dari MEDIUM) | HIGH | yes |
| A04-5 | VERIFIED | LOW | HIGH | partial |
| A04-6 | VERIFIED | LOW | HIGH | partial |
| A04-7 | FALSE POSITIVE | INFORMATIONAL | HIGH | tidak perlu |
| A01-5 | DUPLICATE (of A04-2) | MEDIUM, ikut A04-2 | HIGH | yes, lewat A04-2 |
| A05-5 | DUPLICATE (of A04-2) | MEDIUM, ikut A04-2 | HIGH | yes, lewat A04-2 |

## A04-1 — Amplifikasi ukuran respons daftar

- **Verdict:** VERIFIED
- **Confidence:** HIGH untuk amplifikasi. Kehabisan memori sendiri tidak dijalankan.
- **Severity akhir:** MEDIUM
- **Lokasi terverifikasi:** `src/db/postgres_impl.rs:473-489` (kategori disalin per baris), `:1165-1172` (`category/lists`: `account.clone()` per baris, di worker Tokio dan sambil memegang koneksi);
  penulisan tanpa batas di `:697-699`, `:823-827`, `:885-901`; angka di `src/util/jackson_serde.rs:33-52`; kolom `TEXT` dan `NUMERIC` tanpa presisi di `migrations/postgres/0001_initial.sql`.
- **Kontrol kompensasi:** body 2 MiB, akun hanya dibuat administrator, dan query dibatasi pada data milik sendiri. Gzip bekerja setelah buffer penuh terbentuk. Tidak ada batas panjang, jumlah baris, atau batas `lists` bersamaan.

**Pengukuran** (100 transaksi, total body transaksi 7.300 byte, semuanya lewat HTTP handler):

| Isi relasi | Respons satu `GET` | RSS sebelum → puncak |
| --- | --- | --- |
| Normal | 0,15 MB | 10 → 10 MB |
| `description` akun 100 KB | 10,2 MB | 11 → 30 MB |
| `description` akun 2 MB | 200 MB | 33 → 430 MB |
| `category_type` = `1e131071`, tanpa teks panjang | 13,3 MB | 49 → 62 MB |
| `nominal` = `1e131071` per transaksi, tanpa kategori | 13,1 MB | tidak diukur |

**Koreksi penting atas laporan asal.** Teks panjang bukan satu-satunya pemicu. Literal angka 8 karakter menjadi 131.072 digit di setiap baris; 100 nilai `nominal` itu hanya memakan 700 byte di database.
Batas panjang teks saja karena itu **tidak menutup** temuan ini.

**Alasan severity.**
- *Siapa:* setiap pengguna aktif dapat membuat akun, kategori, dan transaksi sendiri tanpa hak khusus. Tidak ada registrasi mandiri, jadi pemicunya orang dalam atau akun yang diambil alih.
- *Kerugian:* memori yang habis adalah memori server bersama, bukan milik pemicu. Hanya ada satu replica dan kunci JWT dibuat saat startup, jadi proses yang mati mengakhiri semua sesi. Data pemicu persisten dan restart otomatis dibatasi 3 kali (`railway.toml:8-12`).
- *Mengapa bukan HIGH:* perlu akun yang diberikan administrator, dampaknya hanya ketersediaan, dan batas memori container tidak diketahui sehingga kematian proses tidak terbukti.

**Standar:** API4:2023, ASVS 4.0.3 V5.1.4 dan V11.1.4 sesuai.

**Penilaian remediasi.** Perbaikan terkecil adalah validasi saat tulis di `save_account`, `save_category`, dan `save_transaksi` yang mengembalikan `Rejected::Invalid` (400 dengan bentuk error yang ada):
- Teks (`name`, `description`, `category_name`, `externalreference`): maksimum 4.000 karakter, sama dengan batas standar `VARCHAR2` Oracle.
- Angka (`category_type`, `jenis`, `nominal`): mantissa maksimum 130 karakter dan |eksponen| maksimum 130. Rentang ini mencakup `NUMBER` Oracle.

Diuji pada salinan: 4.000 karakter → 200, 4.001 → 400; `1e30` → 200, `1e131071` dan `1e-16383` → 400. Semua test yang ada lulus.
Nilai terpanjang di test dan golden jauh di bawah batas; angka terpanjang adalah 30 digit ditambah 9 desimal.

Yang perlu diputuskan atau tetap tersisa:
- **Kompatibilitas:** input di atas batas yang dulu diterima akan ditolak, termasuk `PUT` atas baris lama yang sudah terlalu panjang. Panjang kolom lama tidak tercatat di repositori. Sebelum rilis, pemilik perlu menjalankan `max(length(...))` untuk tiap kolom, termasuk `length(kolom::text)` untuk kolom angka.
- **Baris lama:** tidak dibatasi oleh validasi tulis. Batas keluaran di `into_json_bytes` menutupnya, tetapi mengubah daftar besar menjadi 500. Nilainya harus jauh di atas daftar sah: 100.000 baris menghasilkan 143 MB.
- **Pertumbuhan jumlah baris** tetap ada (A04-6).

**Patchable:** partial — validasi tulis kecil dan teruji; baris lama perlu pemeriksaan data.
**Catatan duplikat lintas laporan:** A03-3 memiliki akar masalah yang sama (teks) dan A03-2 adalah sisi angkanya. Sebaiknya satu patch.

## A04-2 — `change-password` memegang koneksi dan row lock selama Argon2

- **Verdict:** VERIFIED
- **Confidence:** HIGH
- **Severity akhir:** MEDIUM
- **Lokasi terverifikasi:** `src/db/postgres_impl.rs:1085-1095`; pool 15 koneksi dan `acquire_timeout` 30 detik di `:126-129`; `src/db/password.rs:6`; pemanggil `src/api/routes.rs:209-226`. Jalur admin: `:605-610`.
- **Kontrol kompensasi:** token gugur setelah commit pertama, tetapi permintaan yang sudah melewati middleware tetap diproses. Login ulang 10 per menit membatasi jumlah gelombang, bukan ukurannya. `SECURITY.md` mencatat "Already running requests may finish" tanpa menyebut dampak pada pool.

**Pengukuran** (satu token pengguna biasa; "korban" adalah `GET /api/v1/akunkeuangan` pengguna lain):

| Permintaan bersamaan | Hasil | Korban, kode asli | Korban, `encode` dipindah |
| --- | --- | --- | --- |
| 15 | 15 × 200 | 15 ms | 1 ms |
| 60 | 60 × 200 | 1.505 ms | 1 ms |
| 200 | 200 × 200 | 6.006 ms | 1 ms |
| 1.200 | 1.200 × 200 | **28.756 ms** | 2 ms |

**Alasan.** Sekitar 1.200 permintaan kecil menahan seluruh API hampir 29 detik, tepat di bawah batas 30 detik. Di atas itu middleware diperkirakan mengembalikan 503; bagian ini tidak diuji.
Dampaknya sementara dan perlu akun sah, sehingga bukan HIGH. LOW (usulan A01-5 dan A05-5) terlalu rendah karena gangguan penuh kini terukur.

**Standar:** API4:2023 dan V11.1.4 sesuai. V2.2.1 kurang tepat: isinya anti-otomasi terhadap penebakan kredensial.

**Penilaian remediasi.** Memindahkan `encode` ke sebelum `pool.begin()` di `change_password` sudah cukup untuk dampak pada pengguna lain (dua baris, kontrak tetap). Yang lain opsional:
- `save_user` hanya untuk administrator dan validasinya mendahului hash; pemindahan bisa menyusul.
- Cek ulang `session_version` setelah lock mengubah trait `Repository`; tangani bersama A01-1.
- Pembatas laju 429 menambah perilaku baru. Tanpa itu, tiap gelombang tetap menambah baris revisi dan memakai slot Argon2 yang juga dipakai login.

**Patchable:** yes.

## A04-3 — Seluruh tabel `users` dibaca per permintaan

- **Verdict:** VERIFIED
- **Confidence:** HIGH
- **Severity akhir:** LOW
- **Lokasi terverifikasi:** `src/db/postgres_impl.rs:327-330`; `src/db/postgres_security_graph.rs:22-28`; `src/db/postgres_security.rs:218-220`, `:36-38`; pemicu tanpa hak khusus di `src/api/security.rs:46` dan `src/api/routes.rs:176-183`.
- **Kontrol kompensasi:** tiap tabel dibaca sekali per permintaan. `user_model` selalu mengisi field kredensial dengan `null` (`src/security.rs:187-189`), jadi hash tidak keluar ke klien.

**Pengukuran** `fetchAuthorizedPermissionProfiles` untuk pengguna tanpa hak:

| Baris tambahan | Waktu rata-rata |
| --- | --- |
| 0 | 2 ms |
| 200 | 5 ms |
| 1.000 | 17 ms |
| 5.000 | 96 ms |

**Alasan.** Pada jumlah pengguna wajar biayanya kecil. Risiko muncul karena pengguna biasa dapat menambah baris revisi lewat `change-password`, lalu setiap pembacaan menjadi lebih mahal. Itu perlu ribuan permintaan, sehingga LOW.

**Standar:** API4:2023 dan V11.1.4 sesuai. V8.3.4 tidak tepat: isinya identifikasi data sensitif dan kebijakan penanganannya.

**Penilaian remediasi.** Usulan memuat hanya ID yang dirujuk benar, tetapi menyentuh banyak pemanggil. Perbaikan yang lebih kecil ada di `raw_users` saja: ambil baris master, ditambah baris yang dirujuk `permissionprofile.user_id` atau `ident_lastupdateuser`.
Baris yang mungkin dirujuk graph tetap termuat dan revisi lain dilewati. Pada salinan dengan 5.000 revisi, waktu turun dari 69 ms ke 2 ms dan semua test lulus. Biaya masih tumbuh dengan jumlah pengguna master, yang dikendalikan administrator.

**Patchable:** yes.

## A04-5 — Tidak ada batas waktu header, request, dan statement

- **Verdict:** VERIFIED
- **Confidence:** HIGH
- **Severity akhir:** LOW
- **Lokasi terverifikasi:** `src/main.rs:51`; `src/db/postgres_impl.rs:126-141`; `axum` 0.7.9 `serve.rs:254` (tanpa timer) dan `hyper` `common/time.rs` (default diabaikan bila timer tidak ada).
- **Kontrol kompensasi:** `acquire_timeout` 30 detik dan readiness 3 detik. Edge Railway mungkin menutup koneksi lambat, tetapi tidak dapat dipastikan dari repositori. Compose membuka port langsung.

**Pengujian.** Koneksi TCP loopback dengan header tidak lengkap masih terbuka setelah 40 detik, melewati default 30 detik `hyper`. Body login yang tidak lengkap hanya diamati 1 detik, jadi tidak membuktikan apa pun. `SHOW statement_timeout` menghasilkan `0`.

**Standar:** API4:2023 sesuai; V11.1.4 dapat diterima.

**Penilaian remediasi.** Tiga hal pada rekomendasi asal perlu diperhatikan:
- `TimeoutLayer` tidak menutup header lambat, karena layer baru berjalan setelah header selesai dibaca. Layer ini juga menambah status 408, dan sebaiknya dipasang di `src/main.rs` agar router untuk test tidak berubah.
- `after_connect` juga berlaku untuk koneksi yang menjalankan migrasi (`:144-148`). `statement_timeout` di sana dapat menggagalkan migrasi panjang, jadi perlu pool terpisah atau pengecualian untuk migrasi.
- Batas header memerlukan penggantian `axum::serve` dengan loop `hyper-util`, atau reverse proxy yang diwajibkan di dokumentasi.

**Patchable:** partial — timeout request dan database bisa dengan patch kecil; header lambat lebih tepat ditangani di edge.

## A04-6 — Daftar tanpa pagination

- **Verdict:** VERIFIED
- **Confidence:** HIGH
- **Severity akhir:** LOW
- **Lokasi terverifikasi:** `src/db/postgres_impl.rs:430-432`, `:1131-1133`, `:1162-1164`, `:1270-1272`, `:1277-1278`; `src/api/routes.rs:500-502`.
- **Kontrol kompensasi:** hanya data milik sendiri; `integration` dan `evententries` perlu level 4; `lists` dienkode di luar koneksi.

**Pengukuran.** 100.000 transaksi biasa menghasilkan 143 MB dalam 472 ms; RSS naik dari 10 ke 324 MB untuk satu permintaan.

**Alasan.** Daftar penuh adalah kontrak yang disengaja: `tests/postgres_repository.rs` menegaskan "No hidden limit/pagination". Temuan tetap diterima karena konsekuensi memorinya terukur dan tidak dicatat di `SECURITY.md`.
Bukan duplikat A04-1: pertumbuhan ini tetap ada setelah ukuran field dibatasi.

**Standar:** API4:2023 sesuai; V11.1.4 dapat diterima.

**Penilaian remediasi.** `limit`/`offset` opsional aman, tetapi tidak melindungi dari klien yang tidak memakainya. Perlindungan yang menjaga kontrak adalah semaphore kecil untuk `lists` bersamaan, seperti pola Argon2; ini membatasi jumlah buffer, bukan ukuran satu respons.
`SELECT count(*)` untuk `integration` benar, tetapi trait `Repository` mengembalikan daftar sehingga backend lain ikut berubah. Prioritasnya rendah karena khusus administrator.

**Patchable:** partial.

## A04-7 — Readiness publik memakai query database

- **Verdict:** FALSE POSITIVE (faktanya benar, tetapi bukan kekurangan keamanan)
- **Confidence:** HIGH
- **Severity akhir:** INFORMATIONAL
- **Lokasi terverifikasi:** `src/lib.rs:124-126`; `src/api/health.rs:7-19`; `src/db/postgres_impl.rs:1019-1031`.
- **Kontrol kompensasi:** satu lookup primary key, timeout 3 detik, respons hanya `UP`/`DOWN`.

**Alasan.** Pemeriksaan database adalah tujuan endpoint ini dan didokumentasikan di `src/api/health.rs`, `src/lib.rs:124`, dan `docs/RAILWAY.md`.
Pada 200 pemanggil terus-menerus, waktu tunggu pengguna lain rata-rata 9,8 ms. Beban yang sama ke path tidak dikenal, yang ditolak tanpa database, menghasilkan 5,2 ms. Tidak ada jalur gangguan yang jelas berbeda dari banjir trafik biasa.

**Penilaian remediasi.** Cache 1–2 detik tidak diperlukan. Ketiadaan log saat readiness gagal sudah dibahas di `10_logging_privacy.md`.

**Patchable:** tidak perlu.

## A01-5 dan A05-5 — Argon2 di dalam transaksi

- **Verdict:** keduanya DUPLICATE (of A04-2)
- **Confidence:** HIGH
- **Severity akhir:** MEDIUM, mengikuti A04-2
- **Lokasi terverifikasi:** sama, `src/db/postgres_impl.rs:1085-1095` dan `:605-610`.
- **Kontrol kompensasi:** sama dengan A04-2.
- **Alasan:** kode, akar masalah, pemicu, dan perbaikan utamanya sama. A05-5 menambahkan ketiadaan timeout database; bagian itu tercakup di A04-5.
- **Penilaian remediasi:** memindahkan `encode` benar dan teruji. Saran A05-5 untuk memasang timeout di `after_connect` "setelah migrasi" tidak dapat dilakukan begitu saja, karena pool yang sama menjalankan migrasi.
- **Patchable:** yes, lewat A04-2.

## Pengujian perbaikan

Perubahan untuk A04-1, A04-2, dan A04-3 diterapkan hanya pada salinan di scratchpad. Hasilnya: unit 31, contract 39, request compatibility 6, dan integration PostgreSQL 9, semuanya lulus.
Integration test memerlukan `APP_UTC_OFFSET_MINUTES=420` seperti di CI. Tanpa variabel itu satu test gagal, juga pada kode asli.

## Keterbatasan

- Proses tidak pernah dibuat kehabisan memori. Respons terbesar yang diuji 200 MB.
- Kegagalan 503 setelah 30 detik disimpulkan dari kode; tunggu terlama yang terukur 28,8 detik.
- Batas memori container, konfigurasi edge, dan panjang data produksi tidak tersedia.
- Pengukuran berjalan in-process sehingga batas koneksi jaringan nyata tidak tercermin, kecuali uji header A04-5.
