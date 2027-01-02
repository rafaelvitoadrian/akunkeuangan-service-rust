# Deploy ke Railway melalui GitHub Actions

Pipeline `.github/workflows/ci.yml` menjalankan unit/contract test, integration
test PostgreSQL 17, build Docker, dan smoke test image. Hanya push ke `main`
atau **Run workflow** pada `main` yang dapat deploy setelah seluruh test lulus.
Pull request dan tag hanya menjalankan CI. Checkout deployment memakai commit
yang sama dengan job test. Railway membangun ulang Dockerfile dengan Cargo.lock.
Deployment berjalan bergantian agar run lama tidak menimpa run baru.

## 1. Buat service dan database

1. Buat project Railway dan environment `production` (atau environment pilihan).
2. Tambahkan PostgreSQL dan sebuah **Empty Service** bernama, misalnya,
   `akunkeuangan-api`. GitHub Actions akan mengunggah source ke service tersebut.
3. Jangan aktifkan GitHub autodeploy di service yang sama. Jika sudah terhubung,
   putuskan koneksi source GitHub agar deployment selalu melalui test Actions.
4. Root directory aplikasi adalah root repositori. `railway.toml` memilih
   `Dockerfile`, readiness `/health/ready`, timeout 300 detik, satu replica,
   dan maksimal tiga restart saat proses gagal.

## 2. Atur Variables pada service API Railway

| Variable | Nilai |
| --- | --- |
| `DATABASE_URL` | `${{Postgres.DATABASE_URL}}` melalui **Add Reference**; sesuaikan nama service `Postgres` |
| `REPO_BACKEND` | `postgres` |
| `POSTGRES_AUTO_MIGRATE` | `true` |
| `APP_LOG_FILE` | kosong, agar log masuk stdout/stderr |
| `APP_UTC_OFFSET_MINUTES` | `420` (sesuai default aplikasi) |
| `RUST_LOG` | `info` |
| `JWT_SIGNING_KEY` | minimal 64 karakter acak; lihat "Sesi login dan replica" |
| `AKUN_GATEWAY_SECRET` | minimal 32 karakter acak; lihat "Batas percobaan login" |
| `CORS_ALLOWED_ORIGINS` | opsional: origin frontend, dipisahkan koma tanpa trailing slash |
| `OTEL_EXPORTER_OTLP_ENDPOINT`, `OTEL_EXPORTER_OTLP_HEADERS` | opsional: pemantauan di Grafana, lihat [GRAFANA.md](GRAFANA.md) |

Gunakan URL private jika PostgreSQL berada di project dan environment yang sama.
Untuk API dan PostgreSQL di project terpisah, simpan `DATABASE_PUBLIC_URL`
PostgreSQL sebagai `DATABASE_URL` di Variables service API. Koneksi lintas
project wajib memakai TLS: tambahkan `?sslmode=require` pada URL dan isi
`DATABASE_REQUIRE_TLS=true` agar service menolak start tanpa TLS. Tanpa
`sslmode`, driver dapat kembali ke koneksi tanpa enkripsi. `require` tidak
memeriksa identitas server; gunakan `verify-full` dengan `PGSSLROOTCERT`
bila CA dan hostname sertifikat sudah Anda pastikan cocok.
`DATABASE_PASSWORD` tidak perlu diisi jika password sudah ada dalam URL;
hapus nilai lama karena variable ini akan menimpa password dari URL.
Aplikasi mendengarkan `0.0.0.0` dan mengutamakan `PORT` dari Railway.
Jika membuat domain publik, samakan target port dengan `PORT` efektif
(default image `9091`). Tidak perlu mengganti start command Docker.

Untuk membuat administrator pertama, isi sementara `POSTGRES_BOOTSTRAP_USER`
dengan `email|password` milik Anda. Akun baru otomatis mendapat hak admin.
Untuk memberikan hak tersebut ke akun yang sudah ada, gunakan
`POSTGRES_BOOTSTRAP_ADMIN_EMAIL` dengan email akun itu. Hak diberikan sekali per
akun; start berikutnya hanya memberikannya lagi bila tidak ada administrator aktif.
Hapus variabel
bootstrap setelah provisioning berhasil. Jangan memasukkan kredensial
ke Git, workflow, atau chat.

Migrasi SQL dijalankan sebelum HTTP mulai mendengarkan; readiness memeriksa
database. Jangan tambahkan pre-deploy migrasi kedua.

## 3. Hubungkan GitHub Actions

Di Railway **Project Settings → Tokens**, buat **project token** untuk project
dan environment tujuan. Gunakan project token, bukan personal/account token.

Di GitHub repository **Settings → Secrets and variables → Actions**, buat:

| Jenis | Nama | Nilai |
| --- | --- | --- |
| Secret | `RAILWAY_TOKEN` | project token Railway |
| Variable | `RAILWAY_SERVICE` | nama atau ID service API, misalnya `akunkeuangan-api` |
| Variable | `RAILWAY_ENVIRONMENT` | nama atau ID environment Railway; default `production` |
| Variable | `RAILWAY_DEPLOY_ENABLED` | `true`, setelah konfigurasi siap |

Flag enable harus menjadi **repository variable**, karena kondisi job dibaca
sebelum GitHub environment dimasuki. Tanpa flag ini CI tetap berjalan dan job
deploy dilewati. Jika diaktifkan tanpa token/service, job gagal dengan pesan
konfigurasi yang diperlukan. Token hanya diberikan kepada langkah validasi
dan deploy; PR tidak mendapatkannya.

Job menggunakan GitHub environment bernama `production`. Environment ini
berbeda dari environment Railway; Anda dapat memasang aturan branch `main`
dan required reviewers di GitHub sesuai kebutuhan. Secret token juga boleh
disimpan sebagai environment secret di `production`.

## 4. Deploy dan verifikasi

Merge perubahan ke `main` atau buka **Actions → Rust and PostgreSQL → Run
workflow**, pilih `main`. CLI Railway dipatok ke versi `5.81.1` beserta checksum
SHA-256-nya (ubah keduanya bersamaan di `ci.yml`) dan memakai
`railway up --ci`; kegagalan deployment membuat job gagal. Timeout Actions
30 menit membatasi proses build/deploy; jika timeout, periksa status Railway
karena deployment yang sudah dikirim dapat tetap berjalan di sana.

Setelah deployment sehat, buat domain melalui **Networking → Generate Domain**
bila API perlu diakses publik, lalu periksa:

```sh
curl --fail --show-error https://YOUR-DOMAIN/health/ready
# {"status":"UP"}
```

Uji login dengan akun sendiri menggunakan form sesuai petunjuk README.
Jika deploy gagal, lihat log job Actions dan build/deploy log di Railway:
pastikan reference database, environment token, nama service, dan target port
benar. Health check ini menentukan kesiapan deployment, bukan monitoring
uptime terus-menerus.

## Rollback dan batasan runtime

Untuk rollback, gunakan deployment sebelumnya di Railway atau revert commit
di GitHub kemudian jalankan pipeline. Backup database sebelum perubahan
schema: rollback image tidak membatalkan migrasi database.

### Role database

Service di Railway memakai role dari `DATABASE_URL`. Bila role itu pemilik tabel atau
superuser, siapkan role terbatas dengan perintah `akunkeuangan_service migrate`;
lihat "Database role" di [SECURITY.md](../SECURITY.md). Setelah itu migrasi tidak lagi
berjalan otomatis saat deploy, jadi perintah yang sama perlu dijalankan sebelum
setiap versi yang membawa migrasi.

### Sesi login dan replica

Tanpa `JWT_SIGNING_KEY`, kunci sesi dibuat baru pada setiap startup: gunakan
satu replica, dan pengguna perlu login lagi setelah redeploy/restart. Agar sesi
bertahan, buat kunci dengan perintah ini dan simpan hasilnya sebagai Variable di
service API Railway (pilih **Seal** agar nilainya tidak bisa dibaca lagi):

```sh
openssl rand -hex 64
```

- Jangan memasukkannya ke Git atau chat. Pemegang kunci dapat membuat sesi palsu.
- Pakai kunci berbeda untuk setiap environment.
- Mengganti kunci mengeluarkan semua pengguna. Service menolak start bila kunci
  kurang dari 64 karakter.
- Setelah kunci terpasang, `numReplicas` di `railway.toml` boleh dinaikkan.
  Setiap replica memakai maksimal 15 koneksi database dan menghitung batas
  percobaan login sendiri-sendiri.

### Batas percobaan login

Percobaan login dihitung per pengunjung. Setelah lima kali untuk satu username,
pengunjung itu menunggu 5 sampai 60 detik di antara percobaan; pengunjung lain
tidak ikut tertahan, dan password yang benar menghapus jedanya. Batas lainnya per
menit: 30 per pengunjung, 100 per username, dan 600 untuk seluruh service.

Alamat pengunjung diambil dari sumber pertama yang tersedia:

1. Gateway website, bila `AKUN_GATEWAY_SECRET` cocok.
2. Header pada `LOGIN_CLIENT_IP_HEADER`.
3. Alamat koneksi, kecuali alamat privat. Alamat privat berarti reverse proxy
   sendiri; tanpa sumber 1 atau 2, semua pengguna berbagi 10 percobaan per
   username per menit.

Tanpa `AKUN_GATEWAY_SECRET`, semua pengunjung website tampak sebagai satu alamat.
Buat satu nilai, lalu simpan nilai yang sama di dua tempat:

```sh
openssl rand -hex 32
```

1. Service API di Railway: **Variables → `AKUN_GATEWAY_SECRET`**. Pada Docker, isi
   `.env` lalu jalankan `docker compose up -d`.
2. Cloudflare: **Workers & Pages → project website → Settings → Variables and
   Secrets → Add**, jenis **Secret**, nama `AKUN_GATEWAY_SECRET`, lalu deploy ulang.

Gateway hanya mengirimnya ke alamat backend bawaannya (`AKUN_API_HOST`). Nilai yang
kurang dari 32 karakter diabaikan, dengan peringatan di log.

Tinjau [SECURITY.md](../SECURITY.md) sebelum membuka API ke publik, termasuk DTO
legacy yang mengandung field kredensial. File lokal pada container bersifat
sementara; bila memakai upload file, konfigurasi Railway Volume dan
`FILETRANSFER_TARGET_DIRECTORY` dengan direktori yang dapat ditulis UID
`65532`. Database tetap berada di service PostgreSQL.

## Daily Schedule

Aktifkan `DAILY_SCHEDULE_ENABLED=true` pada backend PostgreSQL untuk melayani
`/dailyschedule/*` pada port API yang sama. Versi Rust dipatok pada commit
di Cargo.toml. Koneksi menggunakan pengaturan PostgreSQL yang sama dengan akun.
Jika `POSTGRES_AUTO_MIGRATE=true`, API menjalankan migrasi skema
`dailyschedule` setelah migrasi akun. Saat instalasi kosong, dua jadwal manual
tersedia untuk membuat dan memublikasikan jadwal. Endpoint
`/health/dailyschedule` menguji database dan worker. Endpoint internal untuk
mengirim pesan settlement tidak terpasang. Cek menu memakai sesi iFinTrack
berizin DailySchedule. Untuk menonaktifkan modul, hapus variabel pengaktifan
dan deploy ulang. Data jadwal tetap tersimpan.
