# Memasang backend di server sendiri

Image: `ghcr.io/rafaelvitoadrian/akunkeuangan-service-rust`, untuk Intel/AMD (`amd64`) dan ARM (`arm64`). Server memerlukan Docker dengan Compose v2. PostgreSQL ikut dipasang oleh Compose.

Instalasi baru dimulai dengan **database kosong**. Untuk membawa data yang ada, lihat [Memindahkan data dari Railway](#memindahkan-data-dari-railway) sebelum langkah 3.

## 1. Ambil file

```bash
mkdir -p ~/akunkeuangan && cd ~/akunkeuangan
```

```bash
curl -fsSL https://raw.githubusercontent.com/rafaelvitoadrian/akunkeuangan-service-rust/main/compose.latest.yaml -o compose.yaml
```

```bash
curl -fsSL https://raw.githubusercontent.com/rafaelvitoadrian/akunkeuangan-service-rust/main/.env.opensource.example -o .env && chmod 600 .env
```

Nama folder menentukan nama volume database. Jangan menggantinya setelah terpasang.

## 2. Isi `.env`

Perintah ini membuat dua password database dan kunci login secara acak. Jalankan sekali saja, sebelum start pertama:

```bash
sed -i -e "s/^POSTGRES_PASSWORD=$/&$(openssl rand -hex 24)/" -e "s/^POSTGRES_APP_PASSWORD=$/&$(openssl rand -hex 24)/" -e "s/^JWT_SIGNING_KEY=$/&$(openssl rand -hex 64)/" .env
```

Lalu buka `.env` dan isi sendiri:

| Nama | Isi |
| --- | --- |
| `POSTGRES_BOOTSTRAP_USER` | Administrator pertama, ditulis `email\|password`; password minimal 12 karakter. Kosongkan jika memindahkan data |
| `LOGIN_CLIENT_IP_HEADER` | `X-Forwarded-For` bila memakai contoh Caddy di bawah |
| `AKUN_GATEWAY_SECRET` | Nilai yang sama dengan di website, lihat [RAILWAY.md](RAILWAY.md#batas-percobaan-login) |
| `CORS_ALLOWED_ORIGINS` | Hanya untuk situs yang memanggil API langsung dari browser |
| `OTEL_EXPORTER_OTLP_ENDPOINT`, `OTEL_EXPORTER_OTLP_HEADERS` | Pemantauan di Grafana, lihat [GRAFANA.md](GRAFANA.md). Kosong = mati |

Jika nilai memuat tanda `$`, tulis `$$`. Jangan memasukkan `.env` ke Git atau chat.

## 3. Jalankan

```bash
docker compose up -d
```

```bash
curl http://127.0.0.1:9091/health/ready
```

Hasilnya harus `{"status":"UP"}`. Container `migrate` memang berhenti setelah selesai; ia menyiapkan tabel dan role database terbatas untuk API.

Administrator pertama langsung dapat membuka semua menu. Untuk pengguna lain, buat dulu role di **Manajemen Role** dengan tingkat **Initiate** pada `AkunKeuangan`, `Category`, `Transaction`, dan `AI Chatbot`, lalu pilih role itu saat membuat pengguna. Tanpa role, pengguna bisa login tetapi tidak bisa mencatat apa pun.

Setelah berhasil login, kosongkan `POSTGRES_BOOTSTRAP_USER` di `.env`, lalu jalankan lagi `docker compose up -d`.

Jika `docker compose up` menjawab `denied` atau `unauthorized`, paket image masih privat. Buka halaman paketnya di GitHub, pilih **Package settings → Change visibility → Public**, atau masuk dengan token yang memiliki izin `read:packages`:

```bash
docker login ghcr.io
```

## 4. Pasang HTTPS

API hanya mendengarkan di server itu sendiri dan tidak memiliki HTTPS. Pasang reverse proxy di depannya. Contoh `Caddyfile`, yang mengurus sertifikatnya sendiri:

```text
api.contoh.com {
    reverse_proxy 127.0.0.1:9091
}
```

Caddy mengganti `X-Forwarded-For` dari pengunjung dengan alamat aslinya, sehingga aman dipakai di `LOGIN_CLIENT_IP_HEADER`. Pada proxy lain, pakai hanya header yang selalu ditimpa proxy.

## 5. Arahkan aplikasi ke server ini

Cara termudah adalah memindahkan DNS alamat yang sudah dipakai (`api-ifintrack.rafaelvito.online`) ke server baru, karena web, Android, dan Tebby sudah mengenalnya. Untuk alamat lain, ubah ketiganya:

- **Tebby:** `AGENT_ALLOWED_BACKENDS`
- **Web fintrack:** `AKUN_ALLOWED_BACKENDS`
- **Android:** `API_HOST` di environment `android-release`, lalu build rilis

Merge ke `main` tetap men-deploy ke Railway selama `RAILWAY_DEPLOY_ENABLED` bernilai `true`.

## Memindahkan data dari Railway

Hentikan pemakaian aplikasi selama pemindahan, supaya tidak ada transaksi yang tertinggal. Kosongkan `POSTGRES_BOOTSTRAP_USER`, lalu jalankan databasenya saja:

```bash
docker compose up -d --wait postgres
```

Ambil `DATABASE_PUBLIC_URL` dari service PostgreSQL di Railway. Perintah berikut memintanya tanpa menampilkannya di layar:

```bash
read -rs SUMBER && export SUMBER
```

```bash
docker compose exec -T -e SUMBER postgres sh -c 'pg_dump --format=custom --no-owner --no-privileges "$SUMBER"' > railway.dump
```

```bash
docker compose exec -T postgres sh -c 'pg_restore --exit-on-error --single-transaction --no-owner --no-privileges -U "$POSTGRES_USER" -d "$POSTGRES_DB"' < railway.dump
```

Jika `pg_dump` menjawab `server version mismatch`, PostgreSQL di Railway lebih baru dari versi 17; pemindahan memerlukan `pg_dump` dengan versi yang sama. Setelah `pg_restore` selesai tanpa error, lanjutkan ke langkah 3 dan cocokkan saldo sebelum memindahkan DNS. File `railway.dump` berisi semua data keuangan; hapus setelah tidak diperlukan.

## Memperbarui

Cadangkan database dulu, karena mengembalikan image tidak membatalkan migrasi:

```bash
docker compose exec -T postgres sh -c 'pg_dump --format=custom -U "$POSTGRES_USER" "$POSTGRES_DB"' > cadangan-$(date +%F).dump
```

```bash
docker compose pull && docker compose up -d
```

`latest` mengikuti `main`. Untuk versi tetap, isi `AKUN_IMAGE_TAG` dengan nomor rilis (tag `v1.0.1` menjadi `1.0.1`) atau `sha-` diikuti 7 huruf pertama commit.

Jangan mengganti PostgreSQL 17 ke versi mayor baru hanya dengan mengubah image-nya; data lama tidak akan terbaca.

## Memulihkan cadangan

Perintah ini mengganti isi database sekarang dengan isi cadangan:

```bash
docker compose stop akunkeuangan-rs
```

```bash
docker compose exec -T postgres sh -c 'pg_restore --clean --if-exists --exit-on-error --single-transaction -U "$POSTGRES_USER" -d "$POSTGRES_DB"' < cadangan-TANGGAL.dump
```

```bash
docker compose up -d
```

Simpan salinan cadangan di luar server. File unggahan ada di volume `akunkeuangan_uploads` dan tidak ikut dalam cadangan database. `docker compose down -v` menghapus semua volume beserta datanya.
