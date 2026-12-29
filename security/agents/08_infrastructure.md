# AGENT 08 — Infrastructure & DevOps

Asesmen statis pada commit `562307e`, 2026-12-29. Tidak ada image yang dibangun, dijalankan, atau diunduh.

## 1. Ruang lingkup & file yang direview

`Dockerfile`, `Dockerfile.postgres`, keenam `compose*.yaml`, `.dockerignore`, `.railwayignore`, `railway.toml`,
`.github/workflows/ci.yml`, `.gitlab-ci.yml`, keempat `scripts/*.sh`, `docs/RAILWAY.md`, `docs/OPEN-SOURCE-RELEASE.md`,
`docs/RELEASE-VALIDATION.md`, `SECURITY.md`, `README.md`, `CHANGELOG.md`, `SHA256SUMS`, `.env.*.example`.
Kode pendukung: `src/main.rs`, `src/config.rs`, `src/api/upload.rs`, `src/db/postgres_impl.rs`, serta isi commit rilis
`422974d` ("Release 1.0.0") sebagai pembanding.

### Siapa menerbitkan apa

| | GitHub Actions | GitLab CI |
| --- | --- | --- |
| Hasil | Deploy ke Railway (`railway up`, dibangun ulang di Railway) | Push image ke GitLab Container Registry |
| Pengguna | Instance operator | **Semua pengguna `compose.yaml`, `compose.latest.yaml`, `compose.1.0.0.yaml`, `compose.gitlab-postgres.yaml`** |
| Test Rust + integrasi PostgreSQL | Ya (`ci.yml:60-63`) | Ya (`.gitlab-ci.yml:39-40`) |
| RustSec (cargo-deny) | Ya (`ci.yml:49-57`) | **Tidak** |
| Trivy OS | Ya (`ci.yml:66-67`) | **Tidak** |
| Smoke test image | Ya (`ci.yml:68-69`) | Ya (`.gitlab-ci.yml:69`) |
| `Dockerfile.postgres` dibangun/diuji | Tidak | Tidak |

## 2. Kontrol yang sudah ada

- Runtime utama dipin digest dan menjalankan `apk upgrade` saat build: `Dockerfile:18`, `Dockerfile:27`.
- Non-root UID 65532 di kedua Dockerfile (`Dockerfile:43`, `Dockerfile.postgres:45`); direktori upload `0700` (`Dockerfile:41`).
- Semua service API di Compose: `read_only`, `cap_drop: ALL`, `no-new-privileges`, tmpfs `noexec,nosuid` (mis. `compose.yaml:40-46`).
- PostgreSQL tidak dipublikasikan ke host; pada `compose.postgres.yaml:9` hanya loopback.
- Password database wajib diisi (`:?`) dan tidak ditanam di image; smoke test menolak image yang memuat `DATABASE_PASSWORD` (`scripts/test-postgres-image.sh:10-13`).
- GitHub Actions: `contents: read` (`ci.yml:10-11`), action dipin SHA, `persist-credentials: false`, arsip cargo-deny dan Trivy diverifikasi SHA-256 (`ci.yml:55`, `scripts/scan-runtime.sh:8`).
- Deploy hanya dari `main`, setelah `test` lulus, melalui environment `production` (`ci.yml:73-80`); PR tidak menerima `RAILWAY_TOKEN`. Token hanya diberikan ke dua langkah (`ci.yml:93`, `ci.yml:101`).
- GitLab: login registry lewat `--password-stdin` (`.gitlab-ci.yml:61`), dind memakai TLS (`.gitlab-ci.yml:49-52`), smoke test sebelum push, tag rilis harus sama dengan `Cargo.toml` (`scripts/publish-postgres-image.sh:5-13`).

## 3. Temuan

### A08-1 — Perbaikan keamanan tidak menaikkan versi; `compose.1.0.0.yaml` mengarah ke rilis yang belum diperbaiki

- **Severity usulan:** MEDIUM. **Confidence:** tinggi untuk isi kode; sedang untuk isi registry (tidak diperiksa).
- **Lokasi:** `compose.1.0.0.yaml:19`, `Cargo.toml:3`, `CHANGELOG.md:3`, `SECURITY.md:3`, `README.md:35-45`, `scripts/publish-postgres-image.sh:36-40`
- **Bukti:** commit rilis `422974d` (2026-11-06) dan HEAD sama-sama `version = "1.0.0"`, dan `CHANGELOG.md` hanya punya entri 1.0.0. Tiga commit sesudahnya memuat perbaikan penting. Pada `422974d`:
  - `src/api/routes.rs:201` `user_change_password(State(state), body)` tidak menerima `AuthUser`, tidak memanggil `require_function`, lalu mengubah password untuk `ident_user` dari body. HEAD memeriksanya di `src/api/routes.rs:209-223`.
  - `src/api/routes.rs:271` `akun_get_by_id` mengembalikan akun berdasarkan ID tanpa pemeriksaan pemilik. HEAD memeriksanya di `src/api/routes.rs:290-299`.
  - Belum ada Argon2id, pembatas login, dan rotasi `session_version`.
- **Akar masalah:** rilis keamanan tidak diberi nomor versi baru, sementara dokumentasi menyebut `1.0.0` sebagai versi yang dipin dan tidak boleh ditimpa.
- **Dampak & pemicu:** operator yang mengikuti petunjuk "pinned version" menjalankan kode tersebut. Setiap pengguna yang punya akun biasa di instance itu dapat membaca akun pengguna lain dan meminta penggantian password pengguna lain. `SECURITY.md:3` menyatakan "1.0.x is the current release line", sehingga operator tidak punya tanda bahwa versinya tertinggal.
- **Efek tambahan:** pipeline tag mana pun memindahkan `latest` (`publish-postgres-image.sh:37`), jadi menjalankan ulang pipeline `v1.0.0` memundurkan `latest` ke kode lama. Database yang sudah memiliki migrasi `202610200002/3` membuat binary lama gagal start (`VersionMissing` dari SQLx, karena `ignore_missing` tidak diaktifkan): aman, tetapi saran README memakai volume yang sama untuk kedua file tidak berlaku lagi.
- **Mitigasi yang ada:** pengguna `latest` menerima perbaikan jika `main` GitLab sudah disinkronkan. README menyatakan imutabilitas tag bergantung pada kebijakan registry.
- **Batas bukti:** tidak diverifikasi apakah tag `1.0.0` sudah dipublikasikan, atau dari commit mana. Bila benar berasal dari `422974d`, severity layak dinaikkan ke HIGH.
- **Standar:** ASVS 4.0.3 V14.2.1; NIST SSDF RV.2, PS.3.
- **Rekomendasi:** rilis `1.0.1` (Cargo.toml, Cargo.lock, default `VERSION` di Dockerfile, CHANGELOG berisi catatan keamanan), tambahkan `compose.1.0.1.yaml`, dan tandai 1.0.0 tidak didukung di `SECURITY.md`. Jangan menimpa tag 1.0.0. Pindahkan `latest` hanya dari default branch.

### A08-2 — Pipeline yang menerbitkan image publik tidak menjalankan RustSec maupun Trivy

- **Severity usulan:** MEDIUM. **Confidence:** tinggi.
- **Lokasi:** `.gitlab-ci.yml:37-40`, `.gitlab-ci.yml:62-70`; pembanding `.github/workflows/ci.yml:49-57` dan `:66-67`; klaim `SECURITY.md:63`
- **Bukti:** tahap image GitLab hanya `docker build` → `test-postgres-image.sh` → `publish-postgres-image.sh`. Pencarian `cargo deny|trivy|scan-runtime` di seluruh repositori hanya menemukan pemakaian di GitHub Actions dan skripnya sendiri.
- **Akar masalah:** gate ditambahkan di `fe34015`/`562307e` hanya pada GitHub, padahal README baris 7 menyatakan GitLab yang menerbitkan image.
- **Dampak & pemicu:** image dengan advisory HIGH/CRITICAL yang sudah punya perbaikan tetap dapat didorong ke `latest`. Tidak perlu penyerang di pipeline; cukup advisory baru pada crate atau paket Alpine. Tidak ada jaminan commit GitLab pernah lulus di GitHub, karena `docs/OPEN-SOURCE-RELEASE.md:89-100` menyebut keduanya repositori terpisah.
- **Klaim dokumen:** `SECURITY.md:54-55` membatasi cakupan pada GitHub Actions, sehingga tidak keliru secara harfiah. Namun `SECURITY.md:63` menulis "RustSec and Trivy OS checks in CI" tanpa menyebut bahwa image registry tidak melewatinya.
- **Mitigasi yang ada:** `apk upgrade` pada build dind yang bersih menarik paket Alpine terbaru, sehingga celah RustSec lebih nyata daripada celah OS. `Cargo.lock` terkunci.
- **Terkait:** kedua pipeline hanya dipicu push/PR/tag/manual; tidak ada jadwal, sehingga advisory baru tidak terdeteksi selama tidak ada commit.
- **Standar:** ASVS 4.0.3 V14.2.1, V1.14.3; NIST SSDF PW.4, RV.1.
- **Rekomendasi:** di `postgres-tests`, jalankan cargo-deny dengan versi dan checksum yang sama seperti GitHub. Di `postgres-image`, jalankan `sh scripts/scan-runtime.sh "$AKUNKEUANGAN_IMAGE:$CI_COMMIT_SHA"` **sebelum** `publish-postgres-image.sh`; image `docker:28.1.1-cli` berbasis Alpine memerlukan `apk add --no-cache curl python3`. Tambahkan `schedule` di GitHub dan perjelas `SECURITY.md:63`.

### A08-3 — `Dockerfile.postgres` tertinggal dari `Dockerfile` dan tidak melewati pipeline mana pun

- **Severity usulan:** LOW. **Confidence:** tinggi.
- **Lokasi:** `Dockerfile.postgres:20`, `:29-31`, `:44-45`; dipakai oleh `compose.postgres.yaml:23` dan `compose.postgres.external.yaml:8`
- **Bukti:** isi file identik dengan `Dockerfile` saat rilis (hash yang sama di `SHA256SUMS`), tetapi hardening `562307e` hanya masuk ke `Dockerfile`:

| | `Dockerfile` | `Dockerfile.postgres` |
| --- | --- | --- |
| Base runtime | `alpine:3.24@sha256:…` | `debian:bookworm-slim` tanpa digest |
| Upgrade paket OS | `apk upgrade` | tidak ada |
| `/app/uploads` + `FILETRANSFER_TARGET_DIRECTORY` | ada | tidak ada |
| Build, smoke test, Trivy di CI | GitHub (GitLab tanpa Trivy) | tidak pernah |

- **Akar masalah:** dua definisi image untuk binary yang sama tanpa pemeriksaan kesesuaian.
- **Dampak & pemicu:** operator yang menjalankan kedua file Compose itu, termasuk untuk database Railway eksternal, memakai image yang tidak pernah dipindai. Base lama di cache lokal dapat dipakai terus karena tidak ada `--pull` atau upgrade. Bila `FILETRANSFER_TARGET_DIRECTORY` tidak diisi, upload jatuh ke default Windows (`src/config.rs:56-59`) dan gagal 500.
- **Mitigasi yang ada:** non-root dan hardening Compose tetap berlaku.
- **Standar:** ASVS 4.0.3 V14.1.1, V14.2.1.
- **Rekomendasi:** arahkan kedua file Compose ke `Dockerfile` dan pensiunkan `Dockerfile.postgres`; atau samakan isinya dan tambahkan ke job build + Trivy.

### A08-4 — Image builder dan service memakai tag yang dapat berubah

- **Severity usulan:** LOW. **Confidence:** tinggi.
- **Lokasi:** `Dockerfile:3`, `Dockerfile.postgres:3`, `.gitlab-ci.yml:27`, `:44`, `:46`, `compose.yaml:4` (juga `compose.latest.yaml:4`, `compose.1.0.0.yaml:4`, `compose.postgres.yaml:3`)
- **Bukti:** `FROM rust:${RUST_VERSION}-alpine AS build`; `docker:28.1.1-dind`; `postgres:17-alpine`. Hanya runtime Alpine yang dipin.
- **Dampak & pemicu:** memerlukan perubahan tag di hulu (Docker Hub), bukan pengguna API. Yang paling peka adalah builder, karena menghasilkan binary produksi, dan `docker:*`, karena jobnya memegang kredensial registry. Build Railway juga dapat memakai builder yang berbeda dari yang diuji CI.
- **Mitigasi yang ada:** versi Rust dan Docker spesifik; `cargo --locked`. `SECURITY.md:68` sudah mengakui bahwa CI tidak membuktikan digest akhir Railway. Komentar `railway.toml:1` ("builds the same … image") lebih kuat daripada kenyataan itu.
- **Standar:** ASVS 4.0.3 V14.2.4; NIST SSDF PW.4.
- **Rekomendasi:** pin digest untuk builder dan image job penerbit, dengan Renovate/Dependabot agar digest diperbarui. Untuk `postgres:17-alpine`, tag minor bergerak dapat dipertahankan agar patch diterima; dokumentasikan pilihannya.

### A08-5 — Compose mempublikasikan API HTTP di semua antarmuka host

- **Severity usulan:** LOW. **Confidence:** tinggi.
- **Lokasi:** `compose.yaml:38`, `compose.latest.yaml:38`, `compose.1.0.0.yaml:38`, `compose.postgres.yaml:41`, `compose.gitlab-postgres.yaml:13`, `compose.postgres.external.yaml:16`
- **Bukti:** `- "${HOST_PORT:-9091}:9091"` tanpa alamat bind, sedangkan `compose.postgres.yaml:9` memakai `127.0.0.1:`. Aplikasi tidak menyediakan TLS (`src/main.rs:48-51`).
- **Dampak & pemicu:** pada host yang terjangkau jaringan, password login dan bearer token melintas tanpa enkripsi dan dapat dibaca pihak di jalur jaringan. Docker memasang aturan NAT sendiri, sehingga firewall seperti ufw sering tidak menutup port ini.
- **Mitigasi yang ada:** `SECURITY.md:18` meminta HTTPS dan README hanya mencontohkan `localhost`, tetapi tidak ada peringatan bahwa port terbuka ke jaringan.
- **Standar:** ASVS 4.0.3 V9.1.1, V14.1.
- **Rekomendasi:** `"${HOST_BIND:-127.0.0.1}:${HOST_PORT:-9091}:9091"`, dokumentasikan `HOST_BIND` di `.env.*.example`, dan sebutkan sebagai perubahan default. Kontrak API tidak berubah.

### A08-6 — API terhubung sebagai superuser PostgreSQL pada stack Compose

- **Severity usulan:** LOW (defense in depth). **Confidence:** tinggi.
- **Lokasi:** `compose.yaml:7` dan `:26`; pola sama di `compose.latest.yaml`, `compose.1.0.0.yaml`, dan `compose.postgres.yaml:6`, `:31`
- **Bukti:** `POSTGRES_USER` (oleh image resmi `postgres` dibuat sebagai superuser) dan `PGUSER` API berasal dari variabel yang sama.
- **Dampak & pemicu:** tidak dapat dipicu langsung; tidak ditemukan SQL injection dalam lingkup ini. Bila ada celah injeksi atau kredensial DB bocor, penyerang memperoleh hak superuser, termasuk `COPY … PROGRAM` di container database, bukan sekadar akses tabel aplikasi.
- **Mitigasi yang ada:** nilai SQL di-bind; database tidak dipublikasikan ke jaringan.
- **Standar:** ASVS 4.0.3 V1.2.1, V4.1.3.
- **Rekomendasi:** skrip `docker-entrypoint-initdb.d` yang membuat role aplikasi non-superuser sebagai pemilik database, dipakai sebagai `PGUSER`. Volume lama perlu langkah migrasi manual. Tumpang tindih dengan review Database (Agent 05); gabungkan bila sudah dilaporkan di sana.

### A08-7 — Railway CLI dipasang dari npm tanpa verifikasi integritas, lalu menerima token deploy

- **Severity usulan:** LOW. **Confidence:** sedang.
- **Lokasi:** `.github/workflows/ci.yml:97-102`
- **Bukti:** `npm install --global @railway/cli@5.81.1`, kemudian `railway up` dengan `RAILWAY_TOKEN`. Versi dipatok, tetapi tidak ada checksum atau lockfile, dan skrip instalasi npm diizinkan berjalan. Alat unduhan lain di pipeline diverifikasi SHA-256.
- **Dampak & pemicu:** memerlukan kompromi paket atau binary di hulu. Kode tersebut berjalan di job yang dapat mengubah deployment produksi.
- **Mitigasi yang ada:** versi npm yang sudah terbit tidak dapat ditimpa; dokumentasi meminta project token, bukan account token (`docs/RAILWAY.md:55-56`); langkah instalasi tidak menerima token secara langsung; job hanya berjalan dari `main`.
- **Batas bukti:** isi paket npm tidak diperiksa, sehingga tidak dipastikan apakah instalasinya mengunduh binary tambahan.
- **Standar:** ASVS 4.0.3 V14.2.4, V10.3.2.
- **Rekomendasi:** unduh rilis CLI resmi dengan versi tetap dan verifikasi SHA-256, mengikuti pola cargo-deny pada `ci.yml:49-57`.

### A08-8 — Upload selalu gagal pada Compose yang di-hardening, dan smoke test tidak mendeteksinya

- **Severity usulan:** INFORMATIONAL (fungsional, gagal secara aman). **Confidence:** tinggi dari pembacaan; tidak dijalankan karena daemon Docker tidak tersedia.
- **Lokasi:** `compose.yaml:40-42` (dan lima varian lain), `Dockerfile:41-42`, `src/api/upload.rs:157-159`, `scripts/test-postgres-image.sh:34-38`, `:63-64`
- **Bukti:** `read_only: true` dengan satu-satunya mount tulis `/tmp`, sedangkan target upload `/app/uploads`. `File::create_new` gagal dan menghasilkan 500. Smoke test menjalankan `docker run` tanpa `--read-only`, sehingga lulus dengan 200.
- **Dampak & pemicu:** administrator level 4 mendapat 500. Risiko lanjutannya adalah operator mematikan `read_only` untuk mengatasinya. Tidak ada dampak kerahasiaan.
- **Standar:** ASVS 4.0.3 V14.1.
- **Rekomendasi:** tambahkan volume `uploads:/app/uploads` pada stack yang memakai `Dockerfile` (volume bernama baru mewarisi pemilik 65532 dari image), dan jalankan smoke test dengan flag yang sama seperti Compose (`--read-only --cap-drop ALL --security-opt no-new-privileges --tmpfs /tmp`).

### A08-9 — `SHA256SUMS` tidak lagi cocok dengan source

- **Severity usulan:** INFORMATIONAL. **Confidence:** tinggi (dijalankan).
- **Lokasi:** `SHA256SUMS:1`, `docs/OPEN-SOURCE-RELEASE.md:21`, `docs/RELEASE-VALIDATION.md:19`
- **Bukti:** `sha256sum -c SHA256SUMS` menghasilkan 40 cocok dan 35 gagal, termasuk `Dockerfile`, `Cargo.lock`, dan `src/api/auth_middleware.rs`. Sepuluh file terlacak lain (selain manifest itu sendiri) tidak tercantum, misalnya `scripts/scan-runtime.sh` dan dua migrasi terbaru. Manifest tidak berubah sejak `422974d`.
- **Akar masalah:** manifest snapshot rilis dibiarkan di branch aktif; tidak ada pipeline yang memeriksanya. Ketidakcocokan ini dijelaskan oleh commit sesudah rilis, bukan indikasi perusakan.
- **Dampak:** pengguna yang memverifikasi mendapat kegagalan palsu dan terbiasa mengabaikannya. Manifest dalam repositori yang sama juga bukan bukti keaslian.
- **Standar:** NIST SSDF PS.2.
- **Rekomendasi:** hapus dari branch dan terbitkan sebagai aset rilis (idealnya bertanda tangan), atau buat ulang saat rilis dan periksa di CI.

## 4. Diperiksa dan dinyatakan memadai

- **Injeksi pada workflow:** `github.ref_name` hanya masuk lewat `env` dan dikutip di skrip; tidak ada `pull_request_target`.
- **Urutan deploy:** `needs: test` tanpa `always()`, sehingga test gagal menghentikan deploy; `concurrency` mencegah run lama menimpa run baru.
- **Perbedaan artefak yang diuji dan yang dideploy (Railway):** keputusan terdokumentasi di `SECURITY.md:68` dan `docs/RAILWAY.md:7`.
- **Kebocoran rahasia ke image:** `COPY` di kedua Dockerfile eksplisit; `.env*` dikecualikan oleh `.dockerignore`, `.railwayignore`, dan `.gitignore`.
- **Password di CI** (`isolated_ci_password`, `isolated_smoke_password`): hanya untuk database sekali pakai.
- **Cache GitLab:** job image memakai `cache: []` dan membangun di dind, sehingga cache Cargo dari job test tidak masuk ke image.
- **Trivy hanya memblokir HIGH/CRITICAL yang sudah ada perbaikannya:** terdokumentasi di `SECURITY.md:72-74`; crate Rust ditangani cargo-deny di GitHub.
- **Bootstrap administrator lewat environment** dan **satu replica karena kunci JWT per proses:** keputusan desain terdokumentasi.
- **Baris `VERSION=$(…)` berulang di `.gitlab-ci.yml:64-67`:** redundan, tanpa dampak keamanan.

## 5. Cakupan & keterbatasan

- Semua file dalam lingkup dibaca penuh. Daemon Docker tidak tersedia: tidak ada build, smoke test, `docker compose config`, atau Trivy yang dijalankan.
- Registry, GitLab, GitHub, dan Railway tidak dihubungi. Belum diketahui: isi tag `1.0.0`/`latest`, protected tag/branch, required reviewers pada environment `production`, cakupan variabel CI, dan jenis `RAILWAY_TOKEN`.
- cargo-deny dan Trivy tidak dijalankan; laporan ini tidak menyatakan ada atau tidaknya advisory aktif.
- Perilaku kode rilis 1.0.0 pada A08-1 disimpulkan dari pembacaan `422974d`, bukan dari menjalankannya.
