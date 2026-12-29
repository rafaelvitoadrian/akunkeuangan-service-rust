# 08 — Hasil Pengujian

Semua uji berjalan di salinan terisolasi dengan PostgreSQL 16 lokal sekali pakai. Tidak ada service atau database produksi yang diakses.
Lingkungan: `--no-default-features --features postgres`, `APP_UTC_OFFSET_MINUTES=420`, `cargo --locked --offline`.

Arti status: **PASSED** dan **FAILED** berarti uji benar-benar dijalankan. **BLOCKED** berarti lingkungan tidak mendukung.
**NOT RUN** berarti dapat dijalankan tetapi tidak dilakukan. **NOT APPLICABLE** berarti tidak ada yang perlu diuji.

## Ringkasan

| Pemeriksaan | Kode asli | Patch gabungan |
| --- | --- | --- |
| Unit | PASSED 31/31 | PASSED 39/39 |
| Contract | PASSED 39/39 | PASSED 42/42 |
| Request compatibility | PASSED 6/6 | PASSED 6/6 |
| Integrasi PostgreSQL | PASSED 9/9 | PASSED 21/21 |
| Clippy (semua target) | PASSED, dengan peringatan lama | PASSED, tanpa peringatan baru |
| Type check | PASSED | PASSED |
| Build release `--locked` | PASSED | PASSED |
| `cargo fmt --check` | FAILED (321 perbedaan lama) | FAILED (gaya proyek dipertahankan) |
| cargo-audit | FAILED (4 advisory) | FAILED (4 advisory yang sama) |
| `docker compose config`, 6 file | PASSED | PASSED, port terikat ke 127.0.0.1 |
| Sintaks YAML CI dan skrip shell | PASSED | PASSED |
| Build image, smoke test, Trivy | BLOCKED (tidak ada daemon Docker) | BLOCKED |
| Pipeline GitHub dan GitLab | BLOCKED (tidak ada runner) | BLOCKED |
| cargo-deny | BLOCKED (tool tidak tersedia) | BLOCKED |
| Feature `oracle` | BLOCKED (di luar cakupan, perlu Oracle client) | BLOCKED |

**cargo-audit:** `rsa` RUSTSEC-2023-0071, `libsqlite3-sys` RUSTSEC-2026-0459, `chrono` RUSTSEC-2026-0543, dan `paste`
RUSTSEC-2024-0436 hanya ada di lockfile. Keempatnya tidak dikompilasi ke build produksi PostgreSQL.

**Integrasi 21/21:** 20 tes dijalankan bersama pada versi akhir, dan tes `statement_timeout` (30 detik) dijalankan terpisah.

## Uji per patch

Kolom suite menunjukkan jumlah tes lulus saat patch itu dipasang sendirian. Kolom terakhir menunjukkan hasil tes baru pada kode **asli**:
"gagal" membuktikan tes mendeteksi masalahnya. "Tidak dapat dikompilasi" berarti tes memanggil fungsi yang baru dibuat oleh patch,
sehingga tidak dapat membuktikan kegagalan perilaku pada kode asli.

| Patch | Unit | Contract | Compat | PostgreSQL | Tes baru pada kode asli |
| --- | --- | --- | --- | --- | --- |
| SEC-001 | 31 | 39 | 6 | 9 | Tidak ada tes baru |
| SEC-002 | 31 | 40 | 6 | 9 | `change_password_verifies_the_current_password_when_it_is_sent`: gagal |
| SEC-003 | 32 | 40 | 6 | 9 | `minimum_password_length_counts_characters_not_bytes`: tidak dapat dikompilasi; `new_passwords_need_twelve_characters_but_login_accepts_existing_ones`: gagal |
| SEC-004 | 33 | 39 | 6 | 9 | `one_client_cannot_use_up_the_global_window`: tidak dapat dikompilasi; `client_address_comes_from_the_nearest_proxy`: tidak dapat dikompilasi |
| SEC-005 | 32 | 39 | 6 | 9 | `plaintext_fallback_is_reported_and_can_be_refused`: tidak dapat dikompilasi |
| SEC-006 | 31 | 39 | 6 | 10 | `password_hashing_does_not_hold_pool_connections`: gagal |
| SEC-007 | 31 | 39 | 6 | 10 | `oversized_text_is_rejected_before_it_is_repeated_in_lists`: gagal |
| SEC-008 | 32 | 39 | 6 | 9 | `decimals_that_expand_in_responses_are_rejected`: gagal |
| SEC-009 | 32 | 39 | 6 | 9 | `sparse_nested_indexes_share_one_growth_budget`: gagal |
| SEC-010 | 32 | 39 | 6 | 9 | `nested_identities_are_normalized_without_copying_each_level`: gagal |
| SEC-011 | 31 | 39 | 6 | 10 | `login_does_the_same_work_for_unknown_inactive_and_legacy_accounts`: gagal |
| SEC-013 | 31 | 39 | 6 | 10 | `the_last_administrator_cannot_be_locked_out`: gagal |
| SEC-014 | 31 | 39 | 6 | 10 | `user_models_keep_their_last_editor_when_revisions_are_skipped`: lulus (tes pelestarian perilaku) |
| SEC-015 | 31 | 39 | 6 | 9+1 | `a_blocked_statement_releases_its_connection`: gagal |
| SEC-018 | 31 | 39 | 6 | 10 | `editing_a_past_revision_does_not_restore_its_password`: gagal |
| SEC-019 | 31 | 39 | 6 | 10 | `a_renamed_first_administrator_is_not_bootstrapped_again`: gagal |
| SEC-020 | 31 | 39 | 6 | 9 | Tidak ada tes baru |
| SEC-021 | - | - | - | - | NOT APPLICABLE (bukan kode Rust) |
| SEC-022 | - | - | - | - | NOT APPLICABLE (bukan kode Rust) |
| SEC-023 | - | - | - | - | NOT APPLICABLE (bukan kode Rust) |
| SEC-024 | - | - | - | - | NOT APPLICABLE (bukan kode Rust) |
| SEC-025 | - | - | - | - | NOT APPLICABLE (bukan kode Rust) |
| SEC-027 | 31 | 40 | 6 | 9 | `security_events_carry_database_ids_but_no_personal_data`: gagal |
| SEC-028 | 31 | 39 | 6 | 10 | `a_password_reset_records_the_administrator_who_did_it`: gagal |
| SEC-029 | 31 | 39 | 6 | 9 | Tidak ada tes baru |
| SEC-030 | 31 | 39 | 6 | 10 | `account_updates_do_not_reveal_accounts_of_other_users`: gagal |
| SEC-031 | 31 | 39 | 6 | 9 | Tidak ada tes baru |
| SEC-032 | 31 | 39 | 6 | 10 | `unusable_text_is_a_client_error`: gagal |
| SEC-033 | 31 | 39 | 6 | 9 | `migrations_are_concurrent_repeatable_preserve_data_and_reject_checksum_changes` (diperluas): gagal |
| SEC-034 | 31 | 39 | 6 | 9 | Tidak ada tes baru |
| SEC-037 | - | - | - | - | NOT APPLICABLE (bukan kode Rust) |
| SEC-038 | 31 | 39 | 6 | 10 | `database_errors_log_a_code_without_row_values`: tidak dapat dikompilasi |
| SEC-040 | 32 | 39 | 6 | 9 | `new_log_files_are_private_and_append_only`: tidak dapat dikompilasi |

Semua angka di atas berstatus PASSED. SEC-015 memuat satu tes tambahan sekitar 30 detik.

## Uji di luar Rust

| Patch | Uji | Status |
| --- | --- | --- |
| SEC-001 | `publish-postgres-image.sh --check` mencetak 1.0.1 dan menolak tag `v1.0.0` | PASSED |
| SEC-021 | Compose menolak contoh konfigurasi yang belum diisi | PASSED |
| SEC-022 | Skrip melawan server tiruan lokal: password hanya ada di form body; tidak ada di URL atau argumen proses; file bermode 0600 | PASSED |
| SEC-023 | Sintaks YAML dan urutan langkah | PASSED; pipeline BLOCKED |
| SEC-024 | `docker compose config` menunjuk ke `Dockerfile` | PASSED; build BLOCKED |
| SEC-025 | `host_ip: 127.0.0.1` pada 6 file; `HOST_BIND=0.0.0.0` berfungsi | PASSED |
| SEC-020, SEC-029, SEC-031, SEC-037 | Hanya teks log atau dokumentasi | NOT APPLICABLE |

## Uji kinerja SEC-014

Tabel `users` dengan 300.000 revisi pada PostgreSQL 16 lokal: query versi awal patch belum selesai setelah 20 detik, sedangkan versi
akhir selesai dalam 54 ms. Versi awal itu ditolak reviewer dan tidak ada lagi di folder `patches/`.

## Kestabilan dan perilaku

- Seluruh contract test diulang 40 kali tanpa kegagalan pada versi akhir, termasuk tes log SEC-027.
- Uji gabungan dijalankan dari berkas `ALL_SECURITY_FIXES.patch` final pada klon baru, dengan kompilasi yang dipastikan baru.
- Tes yang ada tidak diubah, kecuali dua fixture password pendek (SEC-003) dan jumlah migrasi (SEC-033).
- Perubahan perilaku yang disengaja: SEC-003, 007, 008, 013, 015, 021, 025, 030, dan 032. Rinciannya ada di [07](07_PATCH_SUMMARY.md).

## Tidak dijalankan

- **NOT RUN:** uji beban pada patch gabungan, PostgreSQL 17, dan proxy nyata untuk `LOGIN_CLIENT_IP_HEADER`.
- **NOT RUN:** kehabisan memori dan respons 503 setelah 30 detik; keduanya tidak disimpulkan sebagai temuan.
- **NOT RUN:** peringatan log SEC-020 dan SEC-029 tidak diperiksa oleh tes otomatis.
