# 02 — Threat Model Defensif (STRIDE)

Acuan: OWASP ASVS 4.0.3, OWASP API Security Top 10 (2023), NIST SP 800-63B, NIST SSDF (SP 800-218).
Dokumen ini mencatat kebutuhan kontrol. Status kontrol yang terverifikasi ada di `04_VERIFIED_FINDINGS.md`.

## 1. Aset

| ID | Aset | Klasifikasi | Dampak bila terganggu |
| --- | --- | --- | --- |
| A1 | Data akun, kategori, transaksi | Rahasia | Kebocoran atau perubahan catatan keuangan |
| A2 | Hash password, salt | Sangat rahasia | Pengambilalihan akun |
| A3 | Kunci JWT (memori proses) dan token | Sangat rahasia | Peniruan identitas |
| A4 | Hak `UserAccount` level 4 | Sangat rahasia | Kendali administratif penuh |
| A5 | Kredensial database, token Railway, kredensial registry | Sangat rahasia | Kompromi sistem |
| A6 | Ketersediaan API satu replica | Operasional | Layanan berhenti |
| A7 | Integritas image dan dependency | Operasional | Kode asing di produksi |
| A8 | Log dan jejak audit | Internal | Insiden tidak dapat ditelusuri |

## 2. Aktor

Anonim di internet; pengguna terautentikasi biasa; administrator (sah atau tokennya dicuri); operator; kontributor PR;
pihak di jalur jaringan antara API dan database.

## 3. STRIDE

| Kategori | Ancaman | Batas | Mitigasi yang ada | Kontrol yang dibutuhkan |
| --- | --- | --- | --- | --- |
| Spoofing | Tebak password / credential stuffing | TB1 | Argon2id, 10 percobaan per email per 60 detik | Kebijakan password minimum; pembatas per sumber |
| Spoofing | Token dicuri lalu dipakai mengganti password | TB1 | `exp` 120 menit, rotasi sesi | Re-autentikasi untuk perubahan password |
| Tampering | Perubahan data milik pengguna lain | TB3 | Lock akun dengan syarat pemilik | Pertahankan pengujian lintas pengguna |
| Tampering | SQL injection | TB4 | Bind SQLx | Pertahankan |
| Tampering | Perubahan supply chain | TB6 | SHA pin, RustSec, Trivy | Cakupan sama di semua pipeline penerbit image |
| Repudiation | Admin menyangkal perubahan role/password | TB2 | Request ID, status, `last_update_user` | Log peristiwa keamanan dengan identitas pelaku |
| Information disclosure | Penyadapan koneksi database | TB4 | TLS oportunistik | Mode TLS yang memverifikasi server |
| Information disclosure | Enumerasi akun | TB1 | Pesan error seragam | Waktu respons yang setara |
| Denial of service | Menghabiskan kuota login global | TB1 | Batas 300 per proses | Kuota yang tidak dapat dihabiskan satu sumber |
| Denial of service | Operasi mahal oleh pengguna biasa | TB1 | 2 slot Argon2, pool 15 | Batas laju dan query yang proporsional |
| Elevation of privilege | Pengguna biasa memakai fungsi admin | TB2 | `require_function` diperiksa di DB tiap request | Pertahankan |

## 4. Kebutuhan keamanan

| ID | Kebutuhan | Acuan |
| --- | --- | --- |
| SR-01 | Semua endpoint selain login dan readiness memerlukan sesi yang masih berlaku | ASVS V4.1 |
| SR-02 | Setiap objek keuangan diperiksa kepemilikannya di server | ASVS V4.2.1, API1:2023 |
| SR-03 | Password minimal memenuhi panjang yang ditetapkan | ASVS V2.1.1 |
| SR-04 | Pembatasan percobaan login yang tidak mengunci pengguna sah | ASVS V2.2.1 |
| SR-05 | Perubahan password memerlukan password lama | ASVS V2.1.6 |
| SR-06 | Koneksi ke database terenkripsi dan terautentikasi | ASVS V9.2 |
| SR-07 | Peristiwa autentikasi dan administrasi tercatat dengan pelaku | ASVS V7.1, V7.2 |
| SR-08 | Rahasia tidak berada di kode, image, atau log | ASVS V2.10, V7.1.1 |
| SR-09 | Dependency dan image diperiksa sebelum dirilis | ASVS V14.2, SSDF PW.4 |
| SR-10 | Konsumsi sumber daya dibatasi | ASVS V11.1, API4:2023 |

## 5. Risiko residual yang diterima oleh desain

- Kredensial login melalui query string tetap diterima demi klien lama; URL dapat tercatat di proxy.
- Kunci JWT per proses: restart mengakhiri semua sesi, dan replica lebih dari satu tidak didukung.
- Data JMS, settlement, dan penulisan tabel audit belum diimplementasikan.
- Oracle dan backend memory berada di luar target produksi menurut `SECURITY.md`.

## 6. Defense in depth yang disarankan

1. Rate limit per IP di edge/gateway, terpisah dari pembatas aplikasi.
2. Role database terpisah untuk migrasi dan runtime.
3. `sslmode=verify-full` untuk koneksi yang melewati jaringan publik.
4. Pengiriman log ke penyimpanan terpusat dengan peringatan untuk kegagalan login dan perubahan hak akses.
5. Rotasi berkala digest base image (misalnya Dependabot/Renovate).
