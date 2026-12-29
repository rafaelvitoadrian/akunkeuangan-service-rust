# Laporan Akhir Asesmen Keamanan

Proyek: `akunkeuangan-service-rust`, commit `562307e`. Tanggal: 2026-12-29. Acuan: OWASP ASVS 4.0.3, OWASP API Security Top 10 (2023), NIST SSDF.

## 1. Ringkasan eksekutif

Kode di HEAD memiliki dasar keamanan yang baik: query memakai bind, password memakai Argon2id, hak akses diperiksa di database pada
setiap permintaan, dan data keuangan difilter menurut pemilik. Tidak ditemukan SQL injection, rahasia di repositori, atau akses
lintas pengguna pada HEAD.

**Yang paling mendesak adalah versi 1.0.0 (SEC-001).** Tag `v1.0.0` dibuat sebelum pemeriksaan hak ditambahkan. Pada kode itu,
pengguna biasa dapat mengganti password pengguna lain. Bila ada instance 1.0.0 yang berjalan, ganti sekarang juga dan tinjau akun di
dalamnya. Isi image di registry tidak diperiksa.

Sembilan temuan MEDIUM terbagi dua: kebijakan password dan login yang lemah, serta permintaan kecil yang memakan memori, CPU, atau
koneksi secara berlebihan. Sebagian besar sudah tersedia patch-nya.

| | Jumlah |
| --- | --- |
| Temuan awal dari 10 agent | 61 |
| Terverifikasi | 40 |
| Patch | 33 individual, 1 gabungan |
| Tes pada patch gabungan | 108 lulus, 0 gagal |

Tidak ada source asli yang diubah, dan tidak ada commit atau push.

## 2. Gambaran proyek

HTTP API keuangan dalam Rust (axum, SQLx) dengan PostgreSQL 17. API ini mempertahankan kontrak JSON sistem Java lama untuk akun,
kategori, transaksi, pengguna, role, dan profile. Repositori tidak memuat frontend.

## 3. Cakupan

Seluruh 86 file yang terlacak Git (sekitar 15.150 baris; 7.886 di `src/`): API, database, migrasi, tes, konfigurasi, container, CI/CD,
skrip, dependency, dan dokumentasi. Oracle dan memory hanya ditinjau sepintas karena proyek menyatakannya di luar produksi.
Produksi, registry, dan layanan pihak ketiga tidak diakses.

## 4. Arsitektur

Klien masuk lewat edge TLS ke satu container API, lalu ke PostgreSQL. Urutan middleware: log, header keamanan, autentikasi, tipe media.
Kunci JWT acak dibuat saat proses start, sehingga hanya satu replica yang didukung. Diagram ada di [01](01_ARCHITECTURE.md).

## 5. Threat model

Analisis STRIDE mencakup tujuh batas kepercayaan dan sepuluh kebutuhan keamanan. Ancaman utama adalah pengambilalihan akun, akses
lintas pengguna, dan penghentian layanan satu replica oleh pengguna yang sudah login. Rinciannya ada di [02](02_THREAT_MODEL.md).

## 6. Penilaian kontrol

| Area | Penilaian | Temuan utama |
| --- | --- | --- |
| Autentikasi dan sesi | Perlu perbaikan | SEC-002, 003, 004, 011, 012, 018 |
| Otorisasi | Baik di HEAD | SEC-013, 029, 030, 031 |
| Input dan data | Perlu perbaikan | SEC-007, 008, 009, 010, 032 |
| API dan ketersediaan | Perlu perbaikan | SEC-006, 014, 015, 016 |
| Database | Cukup | SEC-005, 017, 033 |
| Rahasia dan konfigurasi | Cukup | SEC-019, 020, 021, 022 |
| Dependency | Baik | SEC-034 |
| Infrastruktur dan CI/CD | Perlu perbaikan | SEC-001, 023, 024, 025, 026, 035, 036, 037 |
| Keamanan browser | Baik | Tidak ada temuan yang bertahan; frontend tidak tersedia |
| Logging dan privasi | Cukup | SEC-027, 028, 038, 039, 040 |

## 7. Temuan terverifikasi

### HIGH

| ID | Temuan | Confidence | Patch |
| --- | --- | --- | --- |
| SEC-001 | Rilis 1.0.0 mendahului perbaikan otorisasi, tetapi versi di HEAD masih 1.0.0 | MEDIUM | sebagian |

### MEDIUM

| ID | Temuan | Confidence | Patch |
| --- | --- | --- | --- |
| SEC-002 | Ganti password sendiri tidak meminta password lama | HIGH | sebagian |
| SEC-003 | Tidak ada panjang minimum password | HIGH | lengkap |
| SEC-004 | Pihak anonim dapat menghabiskan kuota login semua pengguna | HIGH | sebagian |
| SEC-005 | TLS ke PostgreSQL bersifat oportunistik | HIGH | sebagian |
| SEC-006 | Argon2 berjalan sambil menahan koneksi database dan row lock | HIGH | sebagian |
| SEC-007 | Teks tanpa batas panjang digandakan di setiap baris daftar | HIGH | lengkap |
| SEC-008 | Eksponen angka desimal tidak dibatasi | HIGH | lengkap |
| SEC-009 | Binding form berindeks mengalokasikan memori jauh di atas ukuran body | HIGH | lengkap |
| SEC-010 | Identitas JSON bertingkat menyalin subtree di setiap level | HIGH | lengkap |

### LOW

| ID | Temuan | Confidence | Patch |
| --- | --- | --- | --- |
| SEC-011 | Waktu respons login membedakan akun yang ada | HIGH | lengkap |
| SEC-012 | Tidak ada logout di server | HIGH | tidak ada |
| SEC-013 | Administrator terakhir dapat mengunci sistem | HIGH | sebagian |
| SEC-014 | Seluruh revisi pengguna dibaca pada permintaan pengguna biasa | HIGH | lengkap |
| SEC-015 | Tidak ada batas waktu statement dan header | HIGH | sebagian |
| SEC-016 | Daftar tanpa pagination | HIGH | tidak ada |
| SEC-017 | API memakai superuser PostgreSQL di Compose | HIGH | tidak ada |
| SEC-018 | Menyunting revisi lama menghidupkan kembali password lama | HIGH | sebagian |
| SEC-019 | Variabel bootstrap yang tertinggal membuat ulang administrator | HIGH | lengkap |
| SEC-020 | Hak administrator diberikan ulang pada setiap startup | HIGH | sebagian |
| SEC-021 | Contoh konfigurasi berisi password yang dapat dipakai | HIGH | lengkap |
| SEC-022 | Skrip perekam fixture membocorkan password dan menulis data nyata ke path terlacak | HIGH | lengkap |
| SEC-023 | GitLab menerbitkan image tanpa pemeriksaan RustSec dan Trivy | HIGH | lengkap |
| SEC-024 | `Dockerfile.postgres` tertinggal dari Dockerfile utama | HIGH | lengkap |
| SEC-025 | Compose membuka API HTTP di semua interface | HIGH | lengkap |
| SEC-026 | Railway CLI dipasang tanpa verifikasi integritas | MEDIUM | tidak ada |
| SEC-027 | Peristiwa keamanan tidak mencatat pelaku dan target | HIGH | sebagian |
| SEC-028 | Reset password tercatat atas nama administrator yang salah | HIGH | lengkap |

### INFORMATIONAL

| ID | Temuan | Confidence | Patch |
| --- | --- | --- | --- |
| SEC-029 | Pemberian hak admin melaporkan sukses walau tidak berpengaruh | HIGH | lengkap |
| SEC-030 | Status respons membedakan akun milik orang lain dari akun yang tidak ada | HIGH | lengkap |
| SEC-031 | Backend selain PostgreSQL tidak memeriksa hak | HIGH | sebagian |
| SEC-032 | Karakter NUL dan nilai di luar rentang menghasilkan 500 | HIGH | lengkap |
| SEC-033 | Keunikan email master tidak ditegakkan database | HIGH | lengkap |
| SEC-034 | Empat dependency langsung tidak dipakai | HIGH | lengkap |
| SEC-035 | Beberapa image dirujuk dengan tag yang dapat berubah | HIGH | tidak ada |
| SEC-036 | Upload gagal pada Compose yang read-only | HIGH | tidak ada |
| SEC-037 | `SHA256SUMS` tidak sesuai dengan isi repositori | HIGH | sebagian |
| SEC-038 | Penyebab error 500 tidak dicatat | HIGH | lengkap |
| SEC-039 | Pengguna biasa menerima identitas administrator pengubah terakhir | MEDIUM | tidak ada |
| SEC-040 | File log dibuat dengan izin default | HIGH | lengkap |

Bukti, lokasi, dan dampak ada di [04](04_VERIFIED_FINDINGS.md).

## 8. Distribusi severity

| CRITICAL | HIGH | MEDIUM | LOW | INFORMATIONAL |
| --- | --- | --- | --- | --- |
| 0 | 1 | 9 | 18 | 12 |

## 9. False positive

Lima temuan ditolak, dua sudah dimitigasi, satu perlu pemeriksaan manual, dan 13 merupakan duplikat. Alasannya ada di
[05](05_FALSE_POSITIVES.md) dan [03](03_VERIFICATION_REPORT.md).

## 10. Prioritas perbaikan

1. **Sekarang:** ganti setiap instance 1.0.0 dengan build dari HEAD atau yang lebih baru (SEC-001).
2. **Rilis 1.0.1:** tinjau dan pasang patch gabungan setelah pemeriksaan data di [07](07_PATCH_SUMMARY.md).
3. **Konfigurasi:** atur `sslmode`, batas login di edge atau `LOGIN_CLIENT_IP_HEADER`, dan field `currentPassword` di frontend, lalu
   aktifkan `DATABASE_REQUIRE_TLS` dan `REQUIRE_CURRENT_PASSWORD`.
4. **Keputusan pemilik:** logout, pagination, role database terpisah, digest image, checksum Railway CLI, upload pada Compose, dan
   identitas admin di respons.

Urutan lengkap ada di [06](06_REMEDIATION_PLAN.md).

## 11. Patch

33 patch individual dan `patches/ALL_SECURITY_FIXES.patch`. Patch gabungan memuat semuanya kecuali SEC-033, karena migrasinya
membuat service gagal start bila ada email ganda di database. Tujuh temuan tidak memiliki patch, dan alasannya dicatat.

## 12. Hasil uji

Patch gabungan: unit 39/39, contract 42/42, compatibility 6/6, integrasi PostgreSQL 21/21, clippy tanpa peringatan baru, dan build
release berhasil. Setiap patch kode juga lulus semua suite saat dipasang sendirian. `cargo fmt --check` dan cargo-audit sudah gagal
pada kode asli dan hasilnya sama setelah patch. Build image, Trivy, smoke test, dan pipeline CI **BLOCKED**. Rinciannya ada di
[08](08_TEST_RESULTS.md).

## 13. Verifikasi independen

Lima verifikator memeriksa temuan, dan dua reviewer lain memeriksa patch. Putaran pertama review patch: 19 disetujui, 13 disetujui
dengan catatan, 1 ditolak (SEC-014, karena kinerjanya memburuk pada data besar). Setelah revisi, semuanya disetujui pada putaran kedua. Rinciannya ada di [09](09_PATCH_REVIEW.md).

## 14. Risiko yang tersisa

- Instance 1.0.0 mungkin masih berjalan.
- SEC-002, 004, dan 005 belum tertutup sebelum konfigurasinya diaktifkan. SEC-002 tidak membatasi token administrator.
- Login masih dapat antre di belakang ganti password massal (SEC-006).
- Admin terakhir masih dapat menjadwalkan deaktivasi dirinya (SEC-013).
- Daftar tetap tanpa pagination, sehingga riwayat yang sangat besar masih menghasilkan respons besar.
- API memakai superuser PostgreSQL di Compose.
- Token tidak dapat dicabut dengan logout.
- Hash password lama masih tersimpan di baris revisi.
- Koneksi dengan header lambat harus ditangani di edge.

## 15. Saran lanjutan

- Batasi laju permintaan per IP di edge, dan jangan catat query string.
- Kirim log ke penyimpanan terpusat dengan peringatan untuk lonjakan login gagal dan perubahan hak.
- Pasang pembaruan otomatis untuk digest image dan dependency, lalu jadwalkan pemindaian.
- Enkripsi backup dan uji pemulihannya secara berkala.
- Tolak password yang diketahui bocor (ASVS V2.1.7).

## 16. Cakupan dan keterbatasan

- Tool pemindaian Claude Security memerlukan `Workflow`, yang tidak tersedia di sesi ini. Asesmen memakai subagent independen.
- Uji memakai PostgreSQL 16, sedangkan produksi memakai 17. Angka waktu dan memori berasal dari mesin uji.
- Tidak ada daemon Docker atau runner CI. Perubahan pipeline dan image hanya diperiksa konfigurasinya.
- Frontend, edge, registry, variabel Railway, backup, dan data produksi tidak diperiksa.
- Pemeriksaan rahasia mencakup ref Git lokal dengan pola buatan sendiri, bukan alat khusus.
- Satu verifikator mengambil teks publik ASVS dari GitHub walaupun instruksinya melarang kontak keluar, dan satu agent mengunduh
  source crate publik ke cache lokal. Satu verifikator juga membaca daftar tag dari remote Git proyek ini. Tidak ada data proyek yang
  dikirim ke layanan lain.
- Asesmen ini mengurangi risiko, tetapi tidak membuktikan bahwa tidak ada celah lain.
