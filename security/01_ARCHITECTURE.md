# 01 — Arsitektur Proyek

> Asesmen defensif `akunkeuangan-service-rust` v1.0.0, commit `562307e`, tanggal 2026-12-29.
> Sumber: pembacaan langsung kode, migrasi, konfigurasi, dan dokumentasi pada repositori.

## 1. Ringkasan

HTTP API keuangan (akun, kategori, transaksi, pengguna, role, permission profile) yang ditulis dalam Rust dan
mempertahankan kontrak JSON sistem lama Java/Spring Boot. Repositori **tidak memiliki frontend**; hanya API,
migrasi SQL, container, dan pipeline CI/CD.

## 2. Bahasa dan framework

| Area | Teknologi | Bukti |
| --- | --- | --- |
| Bahasa | Rust edition 2021; CI memakai toolchain 1.99.1 | `Cargo.toml`, `.github/workflows/ci.yml:49-52` |
| HTTP | axum 0.7, tokio, tower-http 0.6 | `Cargo.toml` |
| Database | PostgreSQL 17 melalui SQLx 0.8.6 (default); Oracle opsional (feature `oracle`); in-memory untuk fixture | `src/main.rs:63-126` |
| Token | jsonwebtoken 9 (HS512) | `src/auth.rs` |
| Password | Argon2id (`argon2` 0.5); SHA-1/SHA-256 hanya untuk migrasi akun lama | `src/db/password.rs`, `src/db/postgres_impl.rs:28-66` |
| Container | Alpine 3.24 (digest dipin), Debian bookworm-slim (varian) | `Dockerfile`, `Dockerfile.postgres` |

## 3. Struktur direktori

| Path | Isi |
| --- | --- |
| `src/main.rs`, `src/lib.rs` | Bootstrap server; definisi router dan urutan middleware |
| `src/api/` | Middleware autentikasi, pembatas login, handler, upload, header keamanan, request log |
| `src/auth.rs`, `src/security.rs` | JWT dan hash lama; DTO role/profile serta binding form |
| `src/db/` | Trait `Repository`, implementasi PostgreSQL/Oracle/memory, pembentuk JSON |
| `src/config*`, `src/util/` | Environment, CORS, logging, serde kompatibel Jackson |
| `migrations/postgres/` | 4 migrasi yang ditanam ke binary dan dijalankan saat startup |
| `tests/` | Contract test, kompatibilitas request, integration test PostgreSQL |
| `.github/`, `.gitlab-ci.yml`, `scripts/` | CI, deploy Railway, publikasi image, smoke test, pemindaian Trivy |
| `compose*.yaml`, `railway.toml` | Deployment |

## 4. Diagram arsitektur

```mermaid
flowchart LR
    client["Klien / frontend eksternal"] -->|HTTPS| edge["Edge TLS (Railway atau reverse proxy)"]
    edge -->|HTTP 9091| api
    subgraph api["Container API (UID 65532)"]
        mw["request_log -> security_headers -> authenticate -> request_media"]
        h["Handler axum"]
        up["/app/uploads"]
        mw --> h
        h --> up
    end
    h -->|SQLx| pg[("PostgreSQL 17")]
    ops["Operator"] -->|environment variables| api
    gh["GitHub Actions"] -->|railway up| edge
    gl["GitLab CI"] -->|push image| reg["GitLab Container Registry"]
    reg -->|docker compose pull| api
```

## 5. Alur autentikasi dan data

```mermaid
sequenceDiagram
    participant C as Klien
    participant A as API
    participant D as PostgreSQL
    C->>A: POST /api/v1/user/login(v2) email+password (query atau form)
    A->>A: login_limit (10 per email, 300 total per 60 detik)
    A->>D: SELECT hash, session_version (akun aktif)
    A->>A: verifikasi Argon2id (2 slot) atau hash lama lalu upgrade
    A-->>C: JWT HS512, exp 120 menit, kid = session_version
    C->>A: Request + Authorization: Bearer
    A->>A: verifikasi tanda tangan dan exp
    A->>D: session_version saat ini == kid?
    A->>D: require_function(UserAccount, level) bila endpoint admin
    A->>D: query dengan filter pemilik
    A-->>C: JSON kontrak lama
```

## 6. Autentikasi dan otorisasi

- Middleware `authenticate` berlaku global. Publik: dua path login (`src/api/auth_middleware.rs:18-20`) dan
  `/health/ready` yang dipasang terpisah (`src/lib.rs:124`).
- Kunci JWT acak 64 byte per proses (`src/main.rs:45`), sehingga hanya satu replica yang didukung.
- `session_version` dirotasi trigger database saat email, kredensial, aktivasi, atau revision state berubah
  (`migrations/postgres/202610200003_session_version.sql`).
- Otorisasi fungsi: `UserAccount` level 2 (View), 3 (Initiate), 4 (Approve) melalui profile dan role
  (`src/db/postgres_security.rs:9-32`). Level 4 diperlukan untuk administrasi, audit, integrasi, dan upload.
- Isolasi data keuangan: kepemilikan baris (`akunkeuangan.id_user`), bukan tenant. Penulisan mengunci akun induk
  dengan syarat pemilik (`src/db/postgres_finance.rs:5-17`).

## 7. Arsitektur database

| Kelompok | Tabel |
| --- | --- |
| Identitas | `users` (master/revision, hash, `session_version`) |
| Keuangan | `akunkeuangan`, `category`, `transaksikeuangan` (`archived_at` untuk pengarsipan) |
| Hak akses | `userrole`, `userrolefunction`, `security_function`, `permissionprofile`, `permissionprofile_userrole`, `useraccountpermissionprofile` |
| Lainnya | `systemprop`, `auditevententry` (hanya dibaca), `csv_settlementinstruction_akunkeuangan` |

Aplikasi memakai satu user database untuk migrasi (DDL) dan runtime (DML). Pool maksimum 15 koneksi.

## 8. Data sensitif

| Data | Lokasi | Penanganan saat ini |
| --- | --- | --- |
| Hash password dan salt | `users.pwd/password/salt`, termasuk baris revisi | Argon2id untuk data baru; field respons selalu `null` |
| Token sesi | Header `Authorization` dan body login | Tidak dicatat di log |
| Saldo dan transaksi | tabel keuangan | Filter pemilik; `Cache-Control: no-store` |
| Kredensial DB, bootstrap | environment variable | File `.env*` diabaikan Git; image tidak memuat password |

## 9. Integrasi pihak ketiga

Railway (hosting), GitHub Actions, GitLab CI/Registry, Docker Hub. JMS/ActiveMQ **belum** diimplementasikan.

## 10. Kontrol keamanan yang sudah ada

- Semua nilai SQL memakai bind; identifier dinamis hanya berasal dari konstanta kode.
- Argon2id, upgrade otomatis hash lama, pencabutan sesi melalui `session_version`.
- Header keamanan pada route API, CORS allowlist persis tanpa wildcard.
- Log request tanpa query string, token, atau body; error generik ke klien.
- Upload: validasi nama file, `create_new`, tanpa overwrite, batas body bawaan axum 2 MiB.
- Container non-root, `read_only`, `cap_drop: ALL`, `no-new-privileges`.
- GitHub Actions: action dipin SHA, `permissions: contents: read`, `persist-credentials: false`, RustSec dan Trivy.

## 11. Trust boundary

| ID | Batas | Kontrol |
| --- | --- | --- |
| TB1 | Internet → API | JWT, pembatas login, batas ukuran body |
| TB2 | Pengguna biasa → fungsi admin | `require_function` |
| TB3 | Pengguna A → data pengguna B | Filter pemilik pada query |
| TB4 | API → PostgreSQL | Kredensial env; TLS bergantung `sslmode` pada URL |
| TB5 | API → filesystem upload | Validasi nama, hak level 4 |
| TB6 | CI/CD → produksi dan registry | Secret CI, urutan job, pin SHA |
| TB7 | Operator → konfigurasi | Validasi startup |
