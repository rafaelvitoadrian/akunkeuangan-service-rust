# R1 — Tinjauan patch autentikasi, otorisasi, dan database

Peninjau independen; tidak menulis temuan maupun patch. Dasar: commit `562307e`. Source repositori tidak diubah; pengujian berjalan di salinan di luar repositori dengan PostgreSQL 16 lokal.

## 1. Ringkasan

| Patch | Verdict | Alasan singkat |
| --- | --- | --- |
| SEC-002 | APPROVED WITH NOTES | Verifikasi bekerja, tetapi admin masih dapat melewatinya lewat `PUT /api/v2/user`, dan Compose tidak meneruskan variabelnya |
| SEC-003 | APPROVED | Create, change-password, PUT, dan bootstrap baru tercakup; login lama tetap jalan |
| SEC-005 | APPROVED | Klasifikasi `sslmode` benar, termasuk `allow`, yang di SQLx tidak pernah memakai TLS |
| SEC-006 | APPROVED WITH NOTES | Koneksi database tidak lagi tertahan, tetapi login pengguna lain masih antre 15 detik; klaim "lengkap" terlalu tinggi |
| SEC-011 | APPROVED | Semua jalur login gagal menjalankan satu verifikasi Argon2 |
| SEC-013 | APPROVED WITH NOTES | Jalur langsung dan balapan dua admin tertutup; tanggal penonaktifan di masa depan masih mengunci sistem |
| SEC-014 | **REJECTED** | Di atas sekitar 262 ribu baris, query menjadi kuadratik dan lebih buruk daripada kode asli; perbaikannya satu kata |
| SEC-015 | APPROVED | Batas berlaku di semua koneksi, migrasi dikecualikan; "sebagian" jujur |
| SEC-018 | APPROVED | Revisi lama, revisi berjalan, dan revisi pending ditangani benar |
| SEC-019 | APPROVED WITH NOTES | Akar masalah tertutup, tetapi restart dapat gagal bila kedua variabel bootstrap tertinggal; belum diungkap |
| SEC-020 | APPROVED | Hanya log; "sebagian" jujur |
| SEC-028 | APPROVED | Pelaku tercatat benar untuk reset oleh admin dan ganti password sendiri |
| SEC-029 | APPROVED WITH NOTES | Patch individual tetap mencatat "assignment ready" setelah peringatan gagal |
| SEC-030 | APPROVED | Pemilik diperiksa lebih dahulu; ID tidak valid tetap 400 |
| SEC-033 | APPROVED | Indeks sesuai aturan aplikasi; risiko data ganda dan rollback sudah diungkap |

## 2. Penolakan

### SEC-014 — subquery tanpa `DISTINCT` menjadi kuadratik

Patch memakai `id IN (SELECT ident_lastupdateuser FROM users WHERE ident_lastupdateuser IS NOT NULL)`. Subquery ini menghasilkan satu baris per revisi. PostgreSQL hanya memakai hash bila perkiraan ukurannya muat di memori (`work_mem` 4 MB x 2, dibagi 32 byte per baris, sekitar 262 ribu baris). Di atas batas itu subquery dipindai ulang untuk setiap baris.

Hasil `GET /api/v2/user/{id}` milik sendiri (build debug):

| Kode | 5.000 revisi | 200.000 revisi | 300.000 revisi |
| --- | --- | --- | --- |
| Asli | 281 ms | tidak diuji | 200 dalam 19 detik |
| SEC-014 saja | tidak diuji | 173 ms | belum selesai setelah 60 detik; query tetap berjalan di server setelah klien pergi |
| Patch gabungan | 13 ms | tidak diuji | **500 setelah 30 detik** (`statement_timeout`) |
| Patch gabungan dengan `DISTINCT` | tidak diuji | tidak diuji | 200 dalam 86 ms |

`SecurityGraph::load` dipakai oleh pembacaan pengguna, daftar admin, role, profile, dan penulisan pengguna, sehingga semuanya ikut gagal. Setiap ganti password menambah satu revisi, jadi pengguna biasa dapat menaikkan jumlah ini. Jumlah sebesar itu tidak wajar untuk pemakaian normal, tetapi pertumbuhan revisi memang pokok temuan ini.

**Perubahan yang diminta**, di `raw_users` pada `src/db/postgres_impl.rs` (`SEC-014.patch` dan `ALL_SECURITY_FIXES.patch`):

```diff
-        OR id IN (SELECT ident_lastupdateuser FROM users WHERE ident_lastupdateuser IS NOT NULL) ORDER BY ID"))
+        OR id IN (SELECT DISTINCT ident_lastupdateuser FROM users WHERE ident_lastupdateuser IS NOT NULL) ORDER BY ID"))
```

Dengan perubahan itu, 21 dari 21 tes PostgreSQL lulus. Selain itu patch ini benar: semua baris yang dirujuk graph tetap dimuat. Catatan: tes regresinya juga lulus pada kode asli, karena hanya menjaga agar respons tidak berubah. Hal itu perlu disebut di laporan.

## 3. Catatan

### SEC-002

1. **Klaim di 06 tidak tepat untuk admin.** Dengan `REQUIRE_CURRENT_PASSWORD=true`, token admin masih dapat mengganti password sendiri lewat `PUT /api/v2/user` tanpa password lama (diuji: 200, dan password baru berlaku). Kalimat "Celah baru tertutup setelah ..." perlu dibatasi pada pengguna biasa. Dampak tambahannya kecil karena token admin juga dapat membuat admin baru.
2. **Compose tidak meneruskan variabelnya.** `compose.yaml`, `compose.latest.yaml`, dan `compose.postgres.yaml` memakai daftar `environment` eksplisit. Mengisi `REQUIRE_CURRENT_PASSWORD` di file env tidak berpengaruh, dan tidak ada peringatan. Tambahkan `REQUIRE_CURRENT_PASSWORD: ${REQUIRE_CURRENT_PASSWORD:-}` pada ketiganya. `LOGIN_CLIENT_IP_HEADER` dari SEC-004 mengalami hal yang sama.
3. Nilai selain `true` (misalnya `TRUE` atau `1`) diam-diam berarti mati, sedangkan `DATABASE_REQUIRE_TLS` menolak nilai yang tidak dikenal. Sebaiknya disamakan.

### SEC-006

Pada build release, 1.200 permintaan ganti password dari satu pengguna menghasilkan:

| Pengukuran untuk pengguna lain | Hasil |
| --- | --- |
| GET akun | 2,7 ms (sasaran patch tercapai) |
| Login | **15,1 detik**, dibanding 19 ms saat sepi |

Kedua slot Argon2 tetap dipakai bersama. Ubah "lengkap" menjadi "sebagian", atau tambahkan catatan bahwa login masih antre. Pada uji yang sama dengan `REQUIRE_CURRENT_PASSWORD=true`, 1.200 permintaan tanpa password lama ditolak dan login selesai dalam 22 ms. Bila password lama dikirim, batas 10 per menit per email berlaku.

### SEC-013

- Dua admin yang saling mencabut atau menghapus secara bersamaan (8 putaran) selalu menyisakan satu admin. Pada tiga dari empat putaran kode asli yang ditampilkan, salah satu permintaan berakhir 500; dengan patch, permintaan kedua mendapat 406 atau 409 pada tujuh putaran yang statusnya tercatat.
- 40 penulisan admin campuran selesai tanpa deadlock.
- **Celah tersisa:** admin terakhir dapat memberi profilnya `deactivationDate` besok, lewat `update-permission-profile` maupun `PUT /api/v2/user`. Keduanya mendapat 200, dan hak admin hilang saat tanggal itu tiba. `ensure_admin_remains` hanya memeriksa hari ini.
- Ubah klaim menjadi "sebagian" dengan catatan itu. Mewajibkan `deactivation_date IS NULL` di `ensure_admin_remains` akan menutupnya, tetapi memblokir semua penulisan hak pada instalasi yang seluruh adminnya sudah punya tanggal akhir. Karena itu pilihan ini perlu keputusan pemilik.

### SEC-019

Bila `POSTGRES_BOOTSTRAP_USER` dan `POSTGRES_BOOTSTRAP_ADMIN_EMAIL` sama-sama masih berisi email lama setelah admin mengganti email:

| Kode | Restart |
| --- | --- |
| Asli | Berhasil, dan admin lama dibuat ulang |
| Patch gabungan | **Service menolak start:** `admin email must resolve to exactly one existing master user` |

Gagal ke arah aman dapat diterima, tetapi perlu ditulis di 06 dan 07, karena "Memengaruhi bootstrap saja" tidak menggambarkan risiko berhenti ini. Operator harus menghapus kedua variabel sebelum memasang patch. Email yang pernah dipakai akun lain juga tidak lagi dapat di-bootstrap.

### SEC-029

Pada patch individual, baris `tracing::info!("explicit PostgreSQL security administrator assignment ready")` tetap dijalankan setelah peringatan, sehingga log masih melaporkan sukses. Pindahkan ke cabang `else`. `is_err()` juga menyamakan gangguan database dengan "user, role or profile is inactive". Di patch gabungan baris info itu sudah diganti, jadi masalah pertama tidak muncul di sana.

### Catatan kecil tanpa perubahan wajib

- **SEC-003 tanpa SEC-019:** `user_exists` menghitung revisi, sedangkan `bootstrap_user` tidak. Setelah admin berganti email, variabel lama dengan password pendek masih membuat akun (diuji). Patch gabungan tidak terkena. Jalur PUT tidak punya tes di patch; diuji di sini dan benar.
- **SEC-028:** bila pencarian ID pelaku gagal sesaat, `change_password_as(None)` mempertahankan nama admin sebelumnya. Kemungkinannya kecil.
- **SEC-015:** `SET` menimpa `statement_timeout` yang mungkin sudah diatur operator lewat URL.

## 4. Patch gabungan

- **change_password (002, 003, 006, 027, 028): benar.** Urutannya: ID target dicatat, hak atau password lama diperiksa, panjang diperiksa, hash dihitung di luar transaksi, lalu pelaku disimpan. Hash respons tetap `null`.
- **login (004, 011, 027, 032): benar.** NUL ditolak sebelum kuota dipakai, kuota diperiksa sebelum Argon2, dan pencarian ID target dilakukan untuk semua hasil sehingga tidak membedakan akun.
- **Bootstrap (003, 019, 020, 029): konsisten**, dengan catatan SEC-019 di atas.
- **013 dengan 015:** `save_user` menghitung Argon2 sambil memegang kunci admin. Saat antrean Argon2 panjang, penulisan admin lain dapat menunggu sampai 30 detik lalu mendapat 500. Hanya admin yang terdampak.
- **SEC-014** ikut termuat, jadi patch gabungan juga perlu perubahan `DISTINCT`.

## 5. Yang dijalankan

| Pemeriksaan | Hasil |
| --- | --- |
| `security/tests/validate_patches.sh` | Semua patch OK, termasuk SEC-033 di atas patch gabungan |
| Tes PostgreSQL pada gabungan + SEC-033 + `DISTINCT` | 21 lulus, 0 gagal |
| 9 probe tambahan pada patch gabungan; 4 di antaranya juga pada kode asli | Hasil di bagian 2 dan 3 |
| Probe SEC-003 saja dan SEC-014 saja | Hasil di bagian 2 dan 3 |
| Log tes pada kode asli yang sudah ada | Dibaca: tes semua patch yang memiliki tes gagal tanpa perbaikan (003 dan 005 sebagian lewat gagal kompilasi), kecuali SEC-014. Log untuk SEC-033 tidak ditemukan |

Suite `--lib`, `contract`, dan `request_compatibility` tidak diulang; log yang ada menunjukkan lulus.

Satu query uji SEC-014 tertinggal berjalan setelah batas waktu probe. Query itu dibatalkan lewat ID backend-nya sendiri, dan schema ujinya sudah terhapus.

## 6. Ketidakpastian

- Batas 262 ribu baris berlaku untuk `work_mem` default PostgreSQL 16; nilai produksi tidak diketahui.
- Angka waktu berasal dari satu mesin bersama. Hanya angka SEC-006 yang memakai build release.
- SEC-005 diperiksa lewat kode SQLx dan unit test, bukan dengan server TLS sungguhan.
- File Compose dibaca, tidak dijalankan. Backend Oracle tidak dikompilasi.
- Perilaku frontend terhadap status 400 dan 409 baru tidak dapat diperiksa.

## Putaran kedua

Patch yang direvisi dibaca ulang dari `security/patches/` dan diuji pada klon baru dari `562307e`.

| Patch | Verdict | Alasan singkat |
| --- | --- | --- |
| SEC-014 | APPROVED | `DISTINCT` terpasang di patch individual dan gabungan; perlambatan kuadratik hilang. Penolakan putaran pertama dicabut |
| SEC-002 | APPROVED | Ketiga file Compose meneruskan variabelnya, dan salah ketik tidak lagi mematikan pemeriksaan |
| SEC-020 | APPROVED | Peringatan muncul sebelum grant, sehingga tetap tercatat bila grant gagal |
| SEC-029 | APPROVED | Log sukses hanya muncul bila hak benar-benar berlaku |
| ALL_SECURITY_FIXES | APPROVED | Untuk bagian yang ditinjau R1; memuat keempat revisi dan tidak ada regresi |

Tidak ada perubahan wajib yang tersisa.

### SEC-014: 300.000 revisi

`GET /api/v2/user/{id}` milik sendiri, build debug:

| Kode | Putaran pertama | Putaran kedua |
| --- | --- | --- |
| SEC-014 saja | belum selesai setelah 60 detik | 200 dalam 83 ms |
| Patch gabungan | 500 setelah 30 detik | 200 dalam 83 ms dan 97 ms (dua kali uji) |

### SEC-002: nilai `REQUIRE_CURRENT_PASSWORD`

| Nilai | Tanpa `currentPassword` |
| --- | --- |
| `true`, `TRUE`, `1` | 400 |
| `false`, kosong | 200, seperti klien lama |

Diuji pada patch gabungan. `False`, `0`, dan `no` juga akan menyalakan pemeriksaan. Ini arah yang aman, tetapi baru dijelaskan di komentar kode; satu kalimat di `SECURITY.md` akan membantu operator (opsional).

### SEC-020 dan SEC-029: log startup

| Kasus | SEC-020 saja | SEC-029 saja | Gabungan |
| --- | --- | --- | --- |
| Pengguna aktif | peringatan, lalu "ready" | "ready" | peringatan, lalu "ready" |
| Pengguna nonaktif | peringatan, lalu "ready" | "no effect", tanpa "ready" | peringatan, lalu "no effect" |
| Email tidak ada | peringatan, lalu gagal start | gagal start | peringatan, lalu gagal start |

"ready" untuk pengguna nonaktif pada SEC-020 saja adalah perilaku lama yang menjadi cakupan SEC-029. `is_err()` pada SEC-029 masih menyamakan gangguan database dengan hak yang tidak berlaku; ini catatan kecil, bukan syarat.

### Dokumen

`06_REMEDIATION_PLAN.md` dan `07_PATCH_SUMMARY.md` sudah memuat semua pengungkapan yang diminta: SEC-006 dan SEC-013 menjadi "sebagian", SEC-002 dibatasi pada pengguna biasa, SEC-019 menyebut risiko gagal start, dan SEC-014 menyebut batas tes regresinya.

### Yang dijalankan

| Pemeriksaan | lib | contract | compatibility | PostgreSQL |
| --- | --- | --- | --- | --- |
| Patch gabungan | 39 | 42 | 6 | 21 |
| SEC-002 | 31 | 40 | 6 | 9 |
| SEC-014 | 31 | 39 | 6 | 10 |
| SEC-020 | 31 | 39 | 6 | 9 |
| SEC-029 | 31 | 39 | 6 | 9 |

Semua lulus. `validate_patches.sh` melaporkan semua patch OK. Tes migrasi pada gabungan + SEC-033 lulus. Probe putaran pertama pada patch gabungan diulang, kecuali uji banjir SEC-006 karena kodenya tidak berubah; hasilnya sama.

Hasil pertama untuk SEC-014, SEC-020, dan SEC-029 dibuang: klon yang berbagi direktori target membuat cargo memakai binary lama. Angka di atas berasal dari build ulang setelah waktu file diperbarui.

File Compose hanya diperiksa sebagai YAML dan tidak dijalankan. Tidak ada proses atau schema besar milik R1 yang tertinggal.
