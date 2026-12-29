# Checklist Keamanan

Tanda `[x]` berarti pekerjaan asesmen sudah selesai. Tanda `[ ]` berarti tindakan pemilik.

## Fase asesmen

- [x] 1. Arsitektur
- [x] 2. Threat model
- [x] 3. Review sepuluh agent
- [x] 4. Verifikasi independen
- [x] 5. Prioritas risiko
- [x] 6. Pembuatan patch
- [x] 7. Tes regresi (build image dan pipeline CI: BLOCKED)
- [x] 8. Review patch independen
- [x] 9. Laporan akhir

## Segera

- [ ] Cari instance yang memakai tag atau image 1.0.0, lalu ganti
- [ ] Tinjau akun, role, dan perubahan password di instance tersebut

## Sebelum memasang patch

- [ ] Periksa panjang teks lama (query di `07_PATCH_SUMMARY.md`)
- [ ] Periksa email ganda sebelum SEC-033
- [ ] Siapkan pesan syarat 12 karakter di frontend
- [ ] Kosongkan `POSTGRES_BOOTSTRAP_USER` dan `POSTGRES_BOOTSTRAP_ADMIN_EMAIL`
- [ ] Tentukan `HOST_BIND` bila Compose diakses dari host lain
- [ ] Backup database dan uji pemulihannya

## Saat rilis 1.0.1

- [ ] Jalankan pipeline GitHub dan GitLab sampai lulus, termasuk Trivy
- [ ] Buat tag, terbitkan image, dan umumkan bahwa 1.0.0 tidak aman
- [ ] Buat ulang `SHA256SUMS`

## Konfigurasi produksi

- [ ] `sslmode=require` atau lebih ketat, lalu `DATABASE_REQUIRE_TLS=true`
- [ ] Batas login di edge, atau `LOGIN_CLIENT_IP_HEADER` dengan proxy yang selalu menimpa header itu
- [ ] Frontend mengirim `currentPassword`, lalu `REQUIRE_CURRENT_PASSWORD=true`
- [ ] Pastikan `CORS_ALLOWED_ORIGINS` hanya memuat origin HTTPS Anda
- [ ] Pastikan log edge tidak menyimpan query string

## Keputusan pemilik

- [x] SEC-012: Tidak ada logout di server
- [ ] SEC-016: Daftar tanpa pagination
- [x] SEC-017: API memakai superuser PostgreSQL di Compose
- [x] SEC-026: Railway CLI dipasang tanpa verifikasi integritas
- [x] SEC-035: Beberapa image dirujuk dengan tag yang dapat berubah
- [x] SEC-036: Upload gagal pada Compose yang read-only
- [x] SEC-039: Pengguna biasa menerima identitas administrator pengubah terakhir
- [ ] SEC-018: apakah hash lama di baris revisi dihapus
- [x] SEC-020: apakah pemberian hak admin dijadikan sekali pakai
