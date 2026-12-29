# V5 — Verifikasi independen: Input & Data Handling (A03-1 s.d. A03-5)

## Ringkasan

| ID | Verdict | Confidence | Severity akhir | Patchable |
| --- | --- | --- | --- | --- |
| A03-1 | VERIFIED | HIGH | MEDIUM | yes |
| A03-2 | VERIFIED | HIGH | MEDIUM | yes |
| A03-3 | DUPLICATE (of A04-1) | HIGH | MEDIUM (ikut A04-1) | partial |
| A03-4 | VERIFIED | HIGH | MEDIUM | yes |
| A03-5 | VERIFIED | HIGH | INFORMATIONAL | yes |

**Metode.** Salinan `work/base` (`src/` dan `migrations/` identik dengan repo) di-build release. Router dipanggil di dalam
proses (tanpa socket) dengan token sesi sah, schema sekali pakai, PostgreSQL 16, 4 core. Perbaikan kandidat diterapkan pada
salinan kedua lalu diukur dengan harness yang sama. Dengan `APP_UTC_OFFSET_MINUTES=420` (nilai CI), semua test lulus pada
kedua salinan: 31 unit, 39 contract, 9 PostgreSQL, 6 `request_compatibility`. Dengan offset 0 atau tidak diset,
`postgres_lifecycle_relations_precision_passwords_and_rollback` gagal. Penyebabnya adalah offset lingkungan test: dengan
offset 420 test ini lulus pada kedua salinan.

Angka memori adalah puncak RSS proses (VmHWM), termasuk baseline sekitar 26 MB pada mode router.

---

## A03-1 — Binding form mengalokasikan memori jauh di atas ukuran body

- **Verdict:** VERIFIED
- **Confidence:** HIGH
- **Severity akhir:** MEDIUM
- **Lokasi terverifikasi:** `src/security.rs:293` (batas per array), `:300-302` (auto-grow), `:280` (maksimum 8 token);
  `src/api/security.rs:106-122` (binding) sebelum `:123` (`security_write`); hak diperiksa di `src/db/postgres_security.rs:290`.

| Body | Kode sekarang | Dengan anggaran 65.536 |
| --- | --- | --- |
| 100 KB | 98 MB, 64 ms | 10 MB, ditolak |
| 200 KB | 188 MB, 114 ms | tidak diukur |
| 400 KB | 369 MB, 237 ms | 10 MB, ditolak |

- **Uji lewat router:** pengguna yang semua permission profile-nya sudah dilepas mengirim 400 KB ke `create-user-role`.
  Hasilnya **406**, tetapi puncak memori sudah naik dari 26 ke 372 MB. Penolakan hak terjadi setelah alokasi.
- **Kontrol kompensasi:** sesi sah wajib; body maksimum 2 MiB; memori dilepas setelah request. Tidak ada batas konkurensi.
- **Alasan:** pertumbuhan linear, sekitar 0,9 MB per 1 KB body (`size_of::<Value>()` = 72 byte x 256 slot per key). Batas 256 yang
  sudah ada tidak membatasi totalnya. Tidak HIGH karena akun dibuat administrator dan dampaknya hanya ketersediaan.
- **Standar:** ASVS V11.1.4 dan API4:2023 sesuai. V5.1.3 (allow list) hanya sesuai sebagian, karena allowlist field sudah ada.
- **Penilaian remediasi:**
  - Anggaran total elemen saja sudah cukup dan merupakan perbaikan terkecil.
  - Nilai usulan 16.384 kurang tepat. Form profile **tanpa celah indeks** sebesar 2 MiB memuat 33.967 fungsi dan saat ini
    diterima; 16.384 akan menolaknya. Gunakan **65.536**: form rapat tidak dapat mencapainya dalam 2 MiB, dan biaya
    terburuknya sekitar 4,7 MB.
  - Form pada test dan smoke script hanya memakai indeks `[0]` (1 role x 1 fungsi); katalog bawaan berisi 1 fungsi.
  - Memanggil `require_function` sebelum binding bersifat **opsional dan mengubah perilaku**: pengguna tanpa hak yang mengirim
    form tidak valid akan menerima 406, bukan 400. Tidak perlu masuk patch minimal.
- **Patchable:** yes — `src/security.rs`, counter `budget` diteruskan ke `insert_property`.

## A03-2 — Eksponen decimal tidak dibatasi

- **Verdict:** VERIFIED
- **Confidence:** HIGH
- **Severity akhir:** MEDIUM
- **Lokasi terverifikasi:** `src/util/jackson_serde.rs:36,38-51`; `migrations/postgres/0001_initial.sql:79,92,93`;
  `CATEGORY_COLS`/`TK_COLS` (`::text`) dan `fetch_all` di `src/db/postgres_impl.rs:432`.

| 50 transaksi lewat router | Body per request | Respons `lists` | Per baris | `nominal` tersimpan |
| --- | --- | --- | --- | --- |
| nilai `1` | 73 byte | 74.853 byte | 1.497 byte | 5 byte |
| nilai `1e131071` | 87 byte | 19.735.603 byte | 394.712 byte | 7 byte |

- **Kontrol kompensasi:** filter pemilik; encoding di luar koneksi; PostgreSQL menolak di atas 131.072 digit. Tidak satu pun
  membatasi amplifikasi sekitar 264x per baris.
- **Alasan:** efeknya persisten dan dipicu ulang oleh setiap GET. Tidak digabung dengan A04-1: akar masalahnya berbeda (besaran
  angka, bukan panjang teks), dan batas panjang teks tidak menutupnya.
- **Standar:** ASVS V5.1.4 dan API4:2023 sesuai. V13.2.2 sesuai sebagian. V5.1.3 lemah.
- **Penilaian remediasi:**
  - Batas 38 digit integer dan skala 38, dihitung dari teks tanpa ekspansi, bekerja: `1e131071` (angka dan string), `1e38`,
    `1e-39`, `0e-16383`, dan eksponen yang melebihi `i64` ditolak dengan 400.
  - Tetap diterima dengan teks yang sama: 30 digit, `"+00150.50"`, `150.50`, `-0.0`, `-1.5E+3`, `1e37`, `1e-38`.
  - Nilai nol perlu perlakuan khusus: `0e999999` aman, tetapi skala besar pada nol tetap harus ditolak.
  - **Koreksi:** `CHECK ... NOT VALID` yang disebut opsional tetap diperiksa pada setiap `UPDATE`. Baris lama di luar batas tidak
    akan dapat diarsipkan. Jangan sertakan sebelum data lama dibersihkan.
  - Data lama yang sudah besar tetap menghasilkan respons besar. Klien yang mengirim balik kategori/akun lama dengan nilai di
    luar batas juga akan menerima 400.
- **Patchable:** yes — hanya `exact_decimal::deserialize`. Pembersihan data lama adalah tindakan pemilik.

## A03-3 — Teks panjang disalin ke setiap baris daftar

- **Verdict:** DUPLICATE (of A04-1)
- **Confidence:** HIGH
- **Severity akhir:** MEDIUM (mengikuti temuan primer)
- **Lokasi terverifikasi:** `src/db/postgres_impl.rs:489` dan `:1171`; DTO tanpa batas panjang di `src/models.rs`.
- **Alasan:** baris kode, akar masalah, dampak, dan perbaikan utama sama. **A04-1 menjadi primer** karena mencakup juga
  `description` akun (tersalin melalui kategori) dan data lama. Dari A03-3 cukup dipindahkan contoh `category_name`.
- **Pengukuran ulang:** `description` akun 100 KB dan 50 transaksi berbody 73 byte menghasilkan respons 5.074.903 byte.
- **Kontrol kompensasi:** body maksimum 2 MiB; hanya data sendiri; kategori di-encode sekali tetapi disalin per baris.
- **Pendapat severity untuk A04-1:** MEDIUM, bukan HIGH. Pemicunya pengguna terautentikasi yang dibuat administrator, dampaknya hanya
  ketersediaan, dan kehabisan memori belum dibuktikan. Kelasnya sama dengan A03-1 dan A03-2.
- **Penilaian remediasi:**
  - Batas panjang saat tulis tidak mengubah bentuk JSON, tetapi mengubah input yang diterima. Panjang kolom lama tidak ada di
    repositori, sehingga **angkanya perlu ditetapkan pemilik**. Tidak ada test yang memakai teks panjang.
  - Terapkan hanya pada field tingkat atas, bukan objek relasi yang dikirim balik klien. PUT dengan teks lama yang melewati batas
    akan menjadi 400.
  - **Hati-hati dengan batas ukuran keluaran** pada A04-1: komentar kode menyebut daftar 100.000 elemen. Pada sekitar 1,5 KB per
    baris, daftar sah sebesar itu sudah sekitar 150 MB (ekstrapolasi). Batas yang rendah akan mematahkan klien sah.
- **Patchable:** partial — validasi panjang bisa, setelah angkanya disetujui; data lama dan pagination di luar patch kecil.

## A03-4 — `id` bersarang disalin berulang di `parse_request`

- **Verdict:** VERIFIED
- **Confidence:** HIGH
- **Severity akhir:** MEDIUM
- **Lokasi terverifikasi:** `src/util/jackson_serde.rs:104-111`, salinan di `:107`. Dipanggil sinkron oleh semua handler POST/PUT JSON;
  pada `user_create`/`user_update` sebelum pemeriksaan hak.

| Body | Kedalaman | Kode sekarang | Setelah perbaikan |
| --- | --- | --- | --- |
| 500 KB | 1 | 70 ms | 48 ms |
| 500 KB | 30 | 449 ms | tidak diukur |
| 500 KB | 60 | 882 ms | tidak diukur |
| 500 KB | 120 | 1.714 ms | 45 ms |
| 2 MB | 120 | 13,8 detik | 0,18 detik |

- **Dampak pada API lain (diuji):** `/health/ready` diprobe selama request 500 KB berjalan, 4 worker.

| Request paralel | Latensi terburuk sekarang | Setelah perbaikan |
| --- | --- | --- |
| 4 | 2,06 detik | 61 ms |
| 8 | 2,85 detik | 77 ms |

- **Kontrol kompensasi:** autentikasi; body 2 MiB; kedalaman dibatasi `serde_json`. Tidak ada timeout yang dapat memotong kerja CPU
  sinkron.
- **Alasan:** biaya terbukti kedalaman x ukuran, dan worker async benar-benar tertahan. Layanan pulih sendiri setelah request selesai,
  sehingga tidak HIGH.
- **Standar:** ASVS V11.1.4 dan API4:2023 sesuai. V13.2.2 lemah: masalahnya algoritma, bukan ketiadaan skema.
- **Penilaian remediasi:** rekomendasi benar. Menyimpan nama key terakhir lalu `Value::take` memberi hasil **identik** dengan kode
  lama pada 8 kasus (urutan `id`/`entityIdent`, nilai negatif, null, bersarang, di dalam array), termasuk urutan key.
  `entity_identifier_setters_follow_json_order_and_negative_id_is_zero` lulus. `spawn_blocking` tidak diperlukan.
- **Patchable:** yes — beberapa baris di `normalize`, tanpa perubahan kontrak.

## A03-5 — Input tidak valid tertentu menghasilkan 500

- **Verdict:** VERIFIED
- **Confidence:** HIGH
- **Severity akhir:** INFORMATIONAL
- **Lokasi terverifikasi:** `src/api/security.rs:36-43`; login di `src/api/routes.rs:53-61` dan `:119-125`.
- **Hasil lewat router (500 pada kode sekarang):** `name` transaksi/akun/role berisi NUL; `nominal` `1e200000`; `transactionDate` tahun 0
  dan negatif; `getUserRoles/a%00`; email login berisi NUL pada **kedua** versi login, tanpa autentikasi.
- **Kontrol kompensasi:** respons generik, rollback, dan batas 300 login per menit.
- **Alasan:** benar, tetapi hanya salah status dan log error palsu. Tidak ada dampak keamanan langsung.
- **Standar:** V5.1.4 sesuai. **V7.4.1 tidak tepat**: standar itu meminta pesan generik, dan hal tersebut sudah dipenuhi.
- **Penilaian remediasi:**
  - Memetakan SQLSTATE `22*` ke 400 di `failure` berhasil untuk semua kasus non-login di atas. Tambahkan log `warn`, karena kelas ini
    juga dapat muncul dari bug server.
  - Login **tidak** melewati `failure`, jadi tetap 500 dengan patch itu saja. Diperlukan pemeriksaan NUL terpisah di kedua handler
    (401 untuk `/login`, 400 untuk `/loginv2`), setelah pembatas laju. Bagian ini belum saya uji.
  - Tambahan: role tanpa `name` juga 500 (pelanggaran NOT NULL, kelas 23), dan tidak tercakup oleh pemetaan `22`.
  - Komentar di `src/api/errors.rs` mendokumentasikan "uncaught exception → 500" sebagai perilaku lama. Perubahan ke 400 adalah
    perubahan status kecil untuk input yang memang selalu gagal.
- **Patchable:** yes — kecil; prioritas rendah.

---

## Catatan untuk penyusun patch

- A03-1, A03-2, dan A03-4 independen serta dapat digabung dalam satu patch tanpa konflik; kombinasi ini sudah diuji bersama
  pemetaan kelas 22 dari A03-5.
- Test regresi yang disarankan: form `ident[i][j][255]` berulang ditolak dan form rapat besar tetap diterima; `1e131071`
  menghasilkan 400 dan 30 digit tetap lolos; `id` bersarang 120 tingkat selesai cepat.

## Keterbatasan

- Ukuran input dibatasi agar memori tetap di bawah 2 GB. Body form 2 MiB penuh tidak dijalankan, dan kehabisan memori tidak diuji.
- Router dipanggil di dalam proses: tanpa jaringan dan tanpa edge Railway. Mesin dipakai bersama, sehingga waktu bersifat indikatif.
- Batas memori dan jumlah worker di produksi tidak diketahui; keduanya menentukan ambang A03-1, A03-2, dan A03-4.
- Kecocokan ASVS diperiksa terhadap teks 4.0.3 publik yang diunduh satu kali dari GitHub. Unduhan itu menyimpang dari aturan
  "tanpa layanan eksternal"; tidak ada data proyek yang dikirim.
