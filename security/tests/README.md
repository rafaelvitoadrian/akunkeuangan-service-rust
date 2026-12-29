# Tes Regresi

Setiap `SEC-NNN_tests.patch` hanya memuat tes dari `../patches/SEC-NNN.patch`. Gunanya untuk membuktikan bahwa tes gagal pada kode asli.
Tes yang sama sudah termasuk dalam patch perbaikan, jadi **jangan pasang keduanya bersamaan**.

Beberapa tes memanggil fungsi baru, sehingga tidak dapat dikompilasi pada kode asli. Tes SEC-014 menjaga perilaku lama dan memang
lulus pada kode asli. Rinciannya ada di [08](../08_TEST_RESULTS.md).

## Memeriksa semua patch

```bash
sh security/tests/validate_patches.sh
```

Skrip ini bekerja pada klon sementara dan tidak mengubah pohon kerja Anda.

## Menjalankan tes setelah patch dipasang

```bash
APP_UTC_OFFSET_MINUTES=420 cargo test --locked --no-default-features --features postgres
```

Tes integrasi memerlukan database PostgreSQL **khusus uji**. Jangan arahkan ke database produksi.

```bash
APP_UTC_OFFSET_MINUTES=420 TEST_DATABASE_URL="postgres://USER@127.0.0.1:5432/TEST_DB" cargo test --locked --no-default-features --features postgres --test postgres_repository -- --ignored
```

Bila `APP_UTC_OFFSET_MINUTES=420` tidak diset, satu tes presisi waktu bawaan proyek gagal. Itu bukan akibat patch.
