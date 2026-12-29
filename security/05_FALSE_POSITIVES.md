# 05 — False Positive dan Temuan yang Tidak Ditindaklanjuti

Temuan berikut diperiksa dan tidak masuk tahap patch. Duplikat tercantum di [03](03_VERIFICATION_REPORT.md).

| ID awal | Verdict | Confidence | Temuan | Alasan |
| --- | --- | --- | --- | --- |
| A02-05 | FALSE POSITIVE | MEDIUM | Update user ke ID revisi mengembalikan 200 | Perilaku ini disengaja dan diuji (`tests/postgres_repository.rs:443-452`). Hanya admin level 4 yang dapat memakainya. |
| A02-06 | FALSE POSITIVE | MEDIUM | Pemeriksaan hak di luar transaksi tulis | Hak diperiksa di database pada setiap permintaan. Jendela waktunya setara dengan permintaan yang sudah berjalan, dan hal itu didokumentasikan. |
| A04-7 | FALSE POSITIVE | HIGH | Readiness terbuka untuk publik | Probe ini terdokumentasi, hanya membaca satu primary key, dan dibatasi 3 detik. Bebannya setara dengan path lain yang tidak dikenal. |
| A07-3 | FALSE POSITIVE | HIGH | Empat advisory pada lockfile | `rsa`, `libsqlite3-sys`, `chrono`, dan `paste` tidak dikompilasi ke build produksi PostgreSQL. |
| A09-2 | FALSE POSITIVE | MEDIUM | CORS menerima origin `http://` | Origin hanya berasal dari allowlist yang ditulis operator. Isi allowlist produksi perlu dicek operator. |
| A09-1 | ALREADY MITIGATED | HIGH | Kredensial login dapat dikirim lewat query string | Kompatibilitas ini disengaja. Query tidak masuk log aplikasi, dan `SECURITY.md` menganjurkan form body. |
| A07-2 | ALREADY MITIGATED | MEDIUM | Tidak ada pemindaian dependency terjadwal | Prosedur menjalankan ulang CI sudah tertulis di `SECURITY.md:63`. Trigger terjadwal bersifat opsional. |
| A05-6 | NEEDS MANUAL REVIEW | MEDIUM | Enkripsi backup dan penyimpanan | Repositori hanya meminta backup dibuat. Enkripsi, retensi, dan uji pemulihannya hanya dapat diperiksa operator. |

## Yang masih perlu dicek operator

- **A05-6:** pastikan backup dan volume database dienkripsi, tentukan retensinya, dan uji pemulihannya.
- **A09-2:** pastikan `CORS_ALLOWED_ORIGINS` produksi hanya memuat origin HTTPS milik Anda.
- **A09-1:** pastikan log gateway tidak menyimpan query string, selama masih ada klien yang login lewat query.
