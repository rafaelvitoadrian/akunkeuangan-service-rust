# 09 — Review Patch Independen

Dua agent baru meninjau patch. Keduanya tidak menulis temuan maupun patch, dan diminta mencari alasan untuk menolak.
Laporan asli: [R1: autentikasi dan database](agents/verification/R1_patch_review_auth_db.md) dan
[R2: input, logging, dan operasional](agents/verification/R2_patch_review_input_ops.md).

## Hasil putaran pertama

| Verdict | Jumlah |
| --- | --- |
| APPROVED | 19 |
| APPROVED WITH NOTES | 13 |
| REJECTED | 1 |

| Patch | Verdict | Alasan |
| --- | --- | --- |
| SEC-001 | APPROVED WITH NOTES | Versi konsisten dan tag 1.0.0 ditolak, tetapi satu dokumen masih menyuruh menjalankan 1.0.0 |
| SEC-002 | APPROVED WITH NOTES | Verifikasi bekerja, tetapi admin masih dapat melewatinya lewat `PUT /api/v2/user`, dan Compose tidak meneruskan variabelnya |
| SEC-003 | APPROVED | Create, change-password, PUT, dan bootstrap baru tercakup; login lama tetap jalan |
| SEC-004 | APPROVED WITH NOTES | Batas per klien benar; variabelnya tidak diteruskan oleh Compose, dan ada kode mati |
| SEC-005 | APPROVED | Klasifikasi `sslmode` benar, termasuk `allow`, yang di SQLx tidak pernah memakai TLS |
| SEC-006 | APPROVED WITH NOTES | Koneksi database tidak lagi tertahan, tetapi login pengguna lain masih antre 15 detik; klaim "lengkap" terlalu tinggi |
| SEC-007 | APPROVED WITH NOTES | Batas berlaku saat create dan update; komentar benchmark berpindah ke tes yang salah |
| SEC-008 | APPROVED | Batas benar untuk angka dan string, tanpa mengekspansi eksponen |
| SEC-009 | APPROVED WITH NOTES | Pengisian array renggang tertutup; form dengan objek bertingkat masih memakai sekitar 109 kali ukuran body |
| SEC-010 | APPROVED | Hasil sama; 16,4 detik menjadi 0,68 detik untuk body 1,7 MB (build debug) |
| SEC-011 | APPROVED | Semua jalur login gagal menjalankan satu verifikasi Argon2 |
| SEC-013 | APPROVED WITH NOTES | Jalur langsung dan balapan dua admin tertutup; tanggal penonaktifan di masa depan masih mengunci sistem |
| SEC-014 | REJECTED | Di atas sekitar 262 ribu baris, query menjadi kuadratik dan lebih buruk daripada kode asli; perbaikannya satu kata |
| SEC-015 | APPROVED | Batas berlaku di semua koneksi, migrasi dikecualikan; "sebagian" jujur |
| SEC-018 | APPROVED | Revisi lama, revisi berjalan, dan revisi pending ditangani benar |
| SEC-019 | APPROVED WITH NOTES | Akar masalah tertutup, tetapi restart dapat gagal bila kedua variabel bootstrap tertinggal; belum diungkap |
| SEC-020 | APPROVED | Hanya log; "sebagian" jujur |
| SEC-021 | APPROVED | Compose menolak start saat password kosong |
| SEC-022 | APPROVED | Password tidak muncul di URL maupun argumen; keluaran diabaikan Git |
| SEC-023 | APPROVED WITH NOTES | Kedua pemeriksaan berjalan sebelum push; disarankan membuat kegagalan checksum lebih eksplisit |
| SEC-024 | APPROVED | Kedua file Compose memakai Dockerfile yang dipindai |
| SEC-025 | APPROVED | Keenam file Compose bind ke 127.0.0.1; `HOST_BIND` berfungsi |
| SEC-027 | APPROVED WITH NOTES | ID pelaku dan target tercatat tanpa data pribadi; `target_id` tercetak dua kali pada update |
| SEC-028 | APPROVED | Pelaku tercatat benar untuk reset oleh admin dan ganti password sendiri |
| SEC-029 | APPROVED WITH NOTES | Patch individual tetap mencatat "assignment ready" setelah peringatan gagal |
| SEC-030 | APPROVED | Pemilik diperiksa lebih dahulu; ID tidak valid tetap 400 |
| SEC-031 | APPROVED | Peringatan sesuai dengan perilaku default trait |
| SEC-032 | APPROVED WITH NOTES | Jalur utama benar, tetapi `/event/evententries` masih 500 untuk NUL; klaim "lengkap" belum tepat |
| SEC-033 | APPROVED | Indeks sesuai aturan aplikasi; risiko data ganda dan rollback sudah diungkap |
| SEC-034 | APPROVED | Tidak ada pemakaian tersisa; semua target dapat dikompilasi |
| SEC-037 | APPROVED | Pernyataannya benar: 35 file berbeda di checkout, 0 di tag |
| SEC-038 | APPROVED WITH NOTES | SQLSTATE tercatat tanpa nilai baris; 503 di middleware autentikasi masih tanpa sebab |
| SEC-040 | APPROVED | File baru bermode 0600 dan tetap append |

## Revisi setelah review

| Patch | Perubahan |
| --- | --- |
| SEC-014 (**ditolak**) | `SELECT DISTINCT` pada subquery. Dengan 300.000 revisi, query selesai dalam 54 ms; versi awal belum selesai setelah 20 detik |
| SEC-001 | Menghapus petunjuk menjalankan 1.0.0 dari `docs/OPEN-SOURCE-RELEASE.md` |
| SEC-002 | Tiga file Compose meneruskan variabelnya; nilai salah ketik kini mengaktifkan pemeriksaan, bukan mematikannya |
| SEC-004 | Tiga file Compose meneruskan variabelnya; kode mati dihapus; format alamat didokumentasikan |
| SEC-007 | Tes baru dipindah agar komentar benchmark tetap di tempatnya |
| SEC-020, SEC-029 | Pesan "assignment ready" tidak lagi muncul bila pemberian hak tidak berpengaruh |
| SEC-023 | `set -eu` agar kegagalan checksum selalu menghentikan job |
| SEC-027 | ID target tidak lagi tercatat dua kali pada update |
| SEC-032 | NUL pada `eventId` kini juga menghasilkan 400 |
| SEC-038 | Penyebab 503 di middleware autentikasi kini dicatat |

Klaim SEC-006 dan SEC-013 diturunkan menjadi "sebagian". Batas SEC-002, SEC-009, dan SEC-019 ditambahkan ke [06](06_REMEDIATION_PLAN.md).

## Putaran kedua

Kedua reviewer memeriksa ulang semua patch yang berubah dan patch gabungan. **Semuanya APPROVED**, dan penolakan SEC-014 dicabut: dengan
300.000 revisi, permintaan pengguna biasa selesai dalam 83 ms, sedangkan sebelumnya tidak menjawab setelah 60 detik.

Sesudah putaran ini hanya satu kalimat `SECURITY.md` yang ditambahkan pada SEC-002, atas saran reviewer: nilai selain `false` atau kosong
mengaktifkan pemeriksaan. Perubahan dokumentasi itu tidak ditinjau ulang, dan tidak ada kode yang berubah.

Reviewer juga mengingatkan bahwa klon yang berbagi `CARGO_TARGET_DIR` dapat memakai binary lama. Karena itu uji akhir diulang pada klon
baru dari berkas patch final dengan kompilasi yang dipastikan baru. Hasilnya ada di [08](08_TEST_RESULTS.md).

## Yang dijalankan reviewer

- R1: sembilan probe pada patch gabungan, empat di antaranya juga pada kode asli, termasuk 300.000 revisi pengguna dan 1.200
  permintaan bersamaan. Putaran kedua menjalankan semua suite lagi untuk patch yang direvisi.
- R2: unit 39, contract 42, compatibility 6, dan PostgreSQL 21 tes lulus pada patch gabungan. Tes terpisah untuk SEC-007, 008, 009, 010,
  027, dan 032 gagal pada kode asli, sesuai harapan.
- Perbandingan baris: patch gabungan sama dengan gabungan patch individual tanpa SEC-033, ditambah catatan di `CHANGELOG.md`.

## Ketidakpastian yang tersisa

- TLS terhadap server PostgreSQL dengan sertifikat nyata, Compose saat berjalan, build image, Trivy, dan pipeline GitLab belum diuji.
- Penanganan respons 400 dan 409 yang baru oleh frontend tidak diketahui.
- Data produksi dengan teks di atas 4.000 karakter atau angka di atas 38 digit akan ditolak saat disunting.
- Tidak ada tes otomatis untuk baris log 503 (SEC-038), `target_id` tunggal (SEC-027), serta peringatan SEC-020 dan SEC-029.
- SEC-029 melaporkan gangguan database saat pemeriksaan sebagai "tidak aktif". Dampaknya hanya teks log.
- SEC-013 bersama SEC-015: saat antrean Argon2 panjang, penulisan admin lain dapat gagal setelah 30 detik.
