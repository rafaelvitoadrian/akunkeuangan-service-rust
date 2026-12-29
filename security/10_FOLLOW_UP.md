# Tindak Lanjut Temuan

Status per 29 Desember 2026. Dokumen lain di folder ini menggambarkan keadaan saat
asesmen dan tidak diubah, kecuali tanda selesai di `SECURITY_CHECKLIST.md`.
Perubahan ini belum ditinjau oleh reviewer independen.

## Ditutup setelah asesmen

| Temuan | Perbaikan | Bukti |
| --- | --- | --- |
| SEC-006 | Password dihitung sebelum koneksi dan kunci admin diambil; ganti password sendiri dibatasi 10 per menit | `password_hashing_does_not_hold_pool_connections`, `own_password_changes_are_limited_per_user` |
| SEC-012 | `POST /api/v1/user/logout` mengakhiri semua sesi pengguna | `logout_ends_every_session_of_that_user_only` |
| SEC-013 | Tanggal akhir untuk administrator terakhir ditolak (409) | `the_last_administrator_cannot_be_locked_out` |
| SEC-017 | Compose memakai role terbatas; migrasi memakai service `migrate` | `the_service_runs_with_a_restricted_database_role`, `scripts/test-compose.sh` |
| SEC-020 | Hak admin dari variabel bootstrap diberikan sekali per akun | `a_start_up_grant_happens_once_but_still_recovers_a_lost_administrator` |
| SEC-026 | Railway CLI diperiksa dengan SHA-256 | `.github/workflows/ci.yml` |
| SEC-027 | Pelaku, target, dan alamat sumber dicatat di audit trail | `docs/AUDIT.md` |
| SEC-031 | Backend tanpa pemeriksaan hak hanya mendengarkan `127.0.0.1` | `backends_without_permission_checks_are_not_exposed_by_default` |
| SEC-033 | Index unik dibuat saat start; email ganda hanya menghasilkan peringatan | `duplicate_emails_do_not_stop_the_service_and_are_refused_once_resolved` |
| SEC-035 | Image dipatok dengan digest; Dependabot mengusulkan pembaruan | `Dockerfile`, Compose, workflow CI |
| SEC-036 | Upload memakai volume tersendiri | `scripts/test-compose.sh` |
| SEC-039 | `lastUpdateUser` kosong bagi pengguna tanpa hak View | `users_do_not_see_which_administrator_changed_their_record` |

Checksum Railway CLI dihitung dari arsip rilis GitHub versi itu. Rilis tersebut tidak
menerbitkan checksum sendiri, jadi pemeriksaan ini mendeteksi perubahan setelahnya,
bukan membuktikan isi awalnya.

## Masih terbuka

| Temuan | Yang tersisa |
| --- | --- |
| SEC-001 | Menerbitkan 1.0.1 dan mengganti semua instance 1.0.0 |
| SEC-002 | `REQUIRE_CURRENT_PASSWORD=true` setelah semua klien mengirim password lama |
| SEC-004 | `LOGIN_CLIENT_IP_HEADER` atau batas login di gateway |
| SEC-005 | `sslmode=require` dan `DATABASE_REQUIRE_TLS=true` |
| SEC-015 | Batas waktu header lambat di gateway |
| SEC-016 | Pagination tersedia, tetapi daftar tanpa parameter tetap penuh demi klien lama |
| SEC-018 | Hash lama di revisi historis; penghapusannya permanen dan perlu backup serta persetujuan |
| SEC-037 | `SHA256SUMS` dibuat ulang saat rilis |

Role database di Railway (bagian dari SEC-017) belum diperiksa.
