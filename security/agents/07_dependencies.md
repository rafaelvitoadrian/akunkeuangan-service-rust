# AGENT 07 — Dependency Security

Commit yang direview: `562307e`. Tanggal: 2026-12-29.

## 1. Ruang lingkup & file yang direview

- `Cargo.toml`, `Cargo.lock` (305 package: 304 dari crates.io dengan checksum, 1 package lokal; tidak ada dependency git)
- `THIRD-PARTY-NOTICES.md`, `SECURITY.md`
- `.github/workflows/ci.yml`, `.gitlab-ci.yml`, `scripts/scan-runtime.sh`, `scripts/publish-postgres-image.sh`
- `Dockerfile`, `Dockerfile.postgres`, dan `compose*.yaml`, hanya sejauh menyangkut dependency dan asal image

| Item | Nilai |
| --- | --- |
| Alat | cargo-audit 0.23.0, `--no-fetch` (offline) |
| Advisory DB | RustSec/advisory-db commit `488409539a41dad06af92ce9b896740d80d25e19`, 2026-12-28T23:38:23+01:00, 1698 advisory |
| Hasil mentah | 2 vulnerability, 2 warning unmaintained, exit code 1 |

Reachability diperiksa dengan tiga cara:

1. `cargo tree --locked --no-default-features --features postgres --target x86_64-unknown-linux-musl -i <crate>`
2. `cargo tree --locked --all-features --target all -i <crate>`
3. Daftar `compiler-artifact` dari `cargo build --locked --no-default-features --features postgres` (profil dev, target host): 208 package, tidak satu pun crate yang terkena advisory.

### Hasil per advisory

| Advisory | Crate | Jenis | Di `Cargo.lock` | Build produksi | Asal |
| --- | --- | --- | --- | --- | --- |
| RUSTSEC-2023-0071 | `rsa` 0.9.10 | Timing side channel (Marvin) | baris 1652 | **Tidak dikompilasi** | `sqlx-mysql` (baris 2030), driver yang tidak diaktifkan |
| RUSTSEC-2026-0459 | `libsqlite3-sys` 0.30.1 | Memory exposure SQLite WAL | baris 1120 | **Tidak dikompilasi** | `sqlx-sqlite` (baris 2108), driver yang tidak diaktifkan |
| RUSTSEC-2026-0543 | `chrono` 0.4.45 | Unmaintained | baris 298 | **Tidak dikompilasi** | `oracle` 0.6.3, hanya feature `oracle` |
| RUSTSEC-2024-0436 | `paste` 1.0.15 | Unmaintained | baris 1384 | **Tidak dikompilasi** | `oracle` 0.6.3, hanya feature `oracle` |

`rsa` dan `libsqlite3-sys` juga tidak muncul pada `--all-features --target all`. Tidak ada advisory RustSec yang
mengenai crate dalam build produksi.

## 2. Kontrol yang sudah ada

- Build dan test memakai `--locked`: `Dockerfile:16`, `.github/workflows/ci.yml:61,63`, `.gitlab-ci.yml:39-40`.
- GitHub Actions menjalankan `cargo deny ... check advisories` sebelum test dan deploy (`ci.yml:49-57`). Binary
  cargo-deny diverifikasi dengan SHA-256 (`ci.yml:55`).
- Trivy untuk paket OS pada image akhir, juga dengan checksum (`ci.yml:66-67`, `scripts/scan-runtime.sh:7-10`).
- Job `deploy` bergantung pada `test` (`ci.yml:73`).
- SQLx memakai `default-features = false` dan hanya driver PostgreSQL (`Cargo.toml:53`); Oracle bersifat opsional (`Cargo.toml:52`).

## 3. Temuan

### A07-1 — Pipeline GitLab menerbitkan image tanpa pemeriksaan dependency

- **Severity usulan:** LOW
- **Confidence:** Tinggi
- **Lokasi:** `.gitlab-ci.yml:37-40` (job test), `.gitlab-ci.yml:62-70` (build dan publish); pembanding `.github/workflows/ci.yml:49-57,66-67`
- **Bukti:**
  ```yaml
  - docker build --pull --platform linux/amd64 ...
  - sh scripts/test-postgres-image.sh "$AKUNKEUANGAN_IMAGE:$CI_COMMIT_SHA"
  - sh scripts/publish-postgres-image.sh
  ```
  Tidak ada `cargo deny`, `cargo audit`, atau `scan-runtime.sh` di file ini. `scripts/publish-postgres-image.sh`
  menerbitkan tag rilis dan `latest`. `compose.yaml:19`, `compose.latest.yaml:19`, `compose.1.0.0.yaml:19`, dan
  `compose.gitlab-postgres.yaml:5` secara default menarik image dari registry GitLab tersebut.
- **Akar masalah:** Gate RustSec dan Trivy hanya ditambahkan ke GitHub Actions.
- **Dampak & pemicu:** Tidak dipicu penyerang secara langsung. Bila advisory baru mengenai crate produksi atau paket
  OS, pipeline GitLab tetap hijau dan image rentan terbit sebagai `latest`. Saat ini tidak ada advisory RustSec pada
  build produksi, jadi ini celah proses, bukan kerentanan aktif.
- **Mitigasi yang ada:** `--locked`, test, smoke test image, dan pemeriksaan di GitHub bila commit yang sama didorong ke sana.
- **Standar:** ASVS 4.0.3 V14.2.1; NIST SSDF PW.4
- **Rekomendasi:** Jalankan `cargo deny` (versi dan checksum sama dengan GitHub) pada `postgres-tests`, dan pemindaian
  image sebelum `publish-postgres-image.sh`. `scan-runtime.sh` memerlukan `curl` dan `python3`, yang perlu dipastikan
  ada di image `docker:28.1.1-cli`. Kontrak API tidak berubah.

### A07-2 — Tidak ada pemindaian advisory terjadwal

- **Severity usulan:** INFORMATIONAL
- **Confidence:** Tinggi
- **Lokasi:** `.github/workflows/ci.yml:3-8`
- **Bukti:** Trigger hanya `push`, `pull_request`, dan `workflow_dispatch`. Tidak ada `schedule`, konfigurasi Dependabot, atau Renovate di repositori.
- **Akar masalah:** Pemeriksaan hanya berjalan ketika ada perubahan kode atau dijalankan manual.
- **Dampak & pemicu:** Advisory yang terbit setelah deploy terakhir tidak diketahui sampai CI berjalan lagi.
- **Mitigasi yang ada:** `SECURITY.md:63` mendokumentasikan langkah manual "rerun CI after new advisories". Ini keputusan operasional yang tercatat.
- **Standar:** ASVS 4.0.3 V14.2.1; NIST SSDF RV.1
- **Rekomendasi:** Tambahkan workflow `schedule` mingguan yang hanya menjalankan langkah RustSec, terpisah dari job deploy.

### A07-3 — Empat advisory hanya ada di lockfile dan belum dicatat sebagai pengecualian

- **Severity usulan:** INFORMATIONAL
- **Confidence:** Tinggi untuk status tidak dikompilasi
- **Lokasi:** `Cargo.lock:298,1120,1384,1652`; `Cargo.toml:52-53`
- **Bukti:** Lihat tabel di bagian 1. `cargo audit` membaca seluruh lockfile sehingga keluar dengan exit code 1.
  Tidak ada `deny.toml` atau `.cargo/audit.toml` yang menjelaskan alasannya.
- **Akar masalah:** Cargo mencatat dependency opsional SQLx (MySQL, SQLite) dan `oracle` di lockfile walaupun tidak dibangun.
- **Dampak & pemicu:** Tidak ada dampak pada binary produksi. Risikonya adalah alarm berulang yang menutupi advisory nyata.
- **Mitigasi yang ada:** Build produksi membatasi feature; Oracle di luar cakupan produksi menurut `SECURITY.md`.
- **Standar:** ASVS 4.0.3 V14.2.1
- **Rekomendasi:** Dokumentasikan keempat ID beserta alasannya. Jangan menambahkan `ignore` untuk `rsa` dan
  `libsqlite3-sys` tanpa pemeriksaan yang memastikan keduanya tetap di luar build. Tinjau lagi saat SQLx di-upgrade:
  `rsa` 0.10 dan `libsqlite3-sys` 0.39 berada di luar rentang semver versi yang terkunci sekarang.

### A07-4 — Dependency langsung yang tidak digunakan

- **Severity usulan:** INFORMATIONAL
- **Confidence:** Tinggi
- **Lokasi:** `Cargo.toml:35` (`rust_decimal_macros`), `Cargo.toml:42` (`hmac`), `Cargo.toml:61` (`once_cell`), `Cargo.toml:62` (`base64`); `src/auth.rs:11,18`
- **Bukti:** Tidak ada pemakaian `rust_decimal_macros`, `once_cell`, atau `base64` di `src`, `tests`, dan `examples`.
  `hmac` hanya dipakai alias mati `type _HmacSha512 = Hmac<Sha256>;`. Pada salinan terpisah, menghapus keempatnya dan
  dua baris di `src/auth.rs` tetap lolos `cargo check --all-targets --no-default-features --features postgres`.
- **Akar masalah:** Sisa implementasi awal.
- **Dampak & pemicu:** Tidak ada dampak keamanan langsung. Hanya `rust_decimal_macros` (proc-macro yang berjalan saat
  build) yang benar-benar hilang dari lockfile; tiga lainnya tetap ada sebagai dependency transitif.
- **Mitigasi yang ada:** Versi dan checksum terkunci.
- **Standar:** ASVS 4.0.3 V14.2.2
- **Rekomendasi:** Hapus keempat deklarasi, import, dan alias tersebut, lalu perbarui `Cargo.lock`. Feature `oracle` belum diuji dengan perubahan ini.

## 4. Diperiksa dan dinyatakan memadai

- **Version pinning:** `Cargo.toml` memakai rentang semver, tetapi versi persis dikunci `Cargo.lock` dan ditegakkan `--locked`.
- **`jsonwebtoken` 9.3.1:** tidak ada advisory di RustSec DB. Perilaku longgar terhadap claim bertipe salah
  (`validation.rs:256-283` pada crate) sudah diperiksa: `sub` dan `exp` diwajibkan (`src/auth.rs:100`), sehingga nilai
  bertipe salah ditolak. `nbf` bertipe salah akan lolos, tetapi token harus ditandatangani kunci server dan server
  tidak menerbitkan `nbf`. Tidak dapat dieksploitasi.
- **TLS dan kripto:** `rustls` 0.23.46, `rustls-webpki` 0.103.17, `ring` 0.17.14; tidak terkena advisory yang ada di DB.
- **Crate dengan advisory lama** (`tokio`, `sqlx`, `rand`, `bytes`, `time`, `idna`, `tracing-subscriber`): versi terkunci tidak ditandai cargo-audit.
- **Lisensi:** metadata crate dalam graph hanya memuat lisensi permisif (MIT, Apache-2.0, BSD, ISC, Zlib, Unicode-3.0,
  CDLA-Permissive-2.0, dan sejenisnya). `THIRD-PARTY-NOTICES.md:8-10` menyatakan bahwa audit lisensi lengkap belum
  dilakukan. Kewajiban atribusi untuk image yang didistribusikan adalah urusan kepatuhan, bukan temuan keamanan.
- **`SHA256SUMS`:** cocok pada commit rilis `422974d`, tidak cocok untuk 35 file pada HEAD. Dokumentasi menyebutnya
  snapshot rilis (`docs/OPEN-SOURCE-RELEASE.md:21`), jadi jangan dipakai untuk memverifikasi HEAD.

## 5. Cakupan & keterbatasan

- Status **yanked** tidak diperiksa karena audit berjalan offline.
- `cargo-deny` tidak tersedia di lingkungan ini, jadi hasil gate GitHub tidak direproduksi. `cargo metadata`
  mencantumkan `rsa` dan `libsqlite3-sys` walaupun `cargo tree` dan build tidak; apakah cargo-deny 0.22.3
  menandainya belum diketahui. Periksa hasil run CI terakhir.
- Build pembuktian memakai target host dan profil dev. Untuk target musl, bukti berasal dari `cargo tree`.
- Paket OS dalam image tidak dipindai oleh agen ini.
- Saat `cargo tree --all-features --target all` dijalankan, Cargo mengunduh source crate dari registry crates.io ke
  cache lokal. `Cargo.lock` dan source repositori tidak berubah.
- Kode sumber crate pihak ketiga tidak diaudit, kecuali validasi claim `jsonwebtoken`.
