# AGENT 09 — Frontend Security

## 1. Ruang lingkup & file yang direview

**Repositori ini tidak memiliki kode frontend.** `git ls-files` tidak memuat HTML, CSS, JavaScript/TypeScript, template,
atau `package.json`, dan API tidak menyajikan file statis, HTML, atau redirect.

| Area | Status |
| --- | --- |
| Penyimpanan token di browser (localStorage, sessionStorage) | NOT APPLICABLE |
| Bundle, source map, secret di kode klien, dependency npm, SRI | NOT APPLICABLE |
| XSS DOM, sanitasi template, postMessage | NOT APPLICABLE |
| Permukaan API yang dihadapi browser | Direview |

Frontend eksternal yang memakai API ini perlu direview terpisah.

File yang dibaca penuh: `src/lib.rs`, `src/main.rs`, `src/api/http_contract.rs`, `src/config/cors.rs`,
`src/api/auth_middleware.rs`, `src/api/errors.rs`, `src/api/health.rs`, `src/api/request_log.rs`, `src/api/upload.rs`,
`src/api/security.rs`, `src/api/login_limit.rs`, `src/auth.rs`, `SECURITY.md`. Dibaca sebagian: `src/api/routes.rs`
(login, user, `/test`, transaksi, audit, fallback), `README.md`, `docs/RAILWAY.md`, `.env*.example`, `compose*.yaml`,
`tests/contract.rs`. Juga dibaca: `axum` 0.7.9 (`layer`, `merge`) dan `tower-http` 0.6.11 (`cors`), sesuai `Cargo.lock`.

Klaim perilaku di bawah juga diperiksa dengan memanggil router secara in-process (backend memory, tanpa jaringan) dari
crate sementara di luar repositori.

## 2. Kontrol yang sudah ada

- Delapan header keamanan ditulis oleh `security_headers` (`src/api/http_contract.rs:23-37`): `Referrer-Policy: no-referrer`,
  HSTS satu tahun, `nosniff`, `X-XSS-Protection`, `Cache-Control: no-cache, no-store, ...`, `Pragma`, `Expires`,
  `X-Frame-Options: DENY`.
- Layer ini berada di luar `authenticate` dan `request_media` (`src/lib.rs:115-121`), sehingga penolakan 401/403/415 ikut
  mendapat header. `Router::layer` juga membungkus fallback, sehingga 404 dan 405 tercakup.
- CORS nonaktif secara default (`src/config/cors.rs:8-10`). Bila aktif: origin persis, tanpa wildcard, `null`, path, atau
  userinfo (`src/config/cors.rs:16-28`); konfigurasi salah menggagalkan startup (`src/main.rs:44`).
- Tidak ada cookie. Sesi hanya dibaca dari `Authorization: Bearer` (`src/api/auth_middleware.rs:28-43`).

### Cakupan header menurut jenis respons

| Respons | Header keamanan | `X-Request-ID` | Alasan |
| --- | --- | --- | --- |
| Route API, 2xx dan 4xx (diamati: 200, 400, 401, 403, 404, 405) | 8 dari 8 | Ya | Di dalam `security_headers` |
| `GET`/`HEAD /health/ready` | Hanya `Cache-Control: no-store` | Tidak | Di-merge setelah layer (`src/lib.rs:126`) |
| Metode lain pada `/health/ready` (405) | 0 dari 8 | Tidak | Sama |
| Semua `OPTIONS` saat CORS aktif | 0 dari 8 | Tidak | `CorsLayer` terluar (`src/main.rs:44-47`) menjawab langsung |
| `OPTIONS` saat CORS nonaktif | 8 dari 8 | Ya | Melewati `authenticate`; 403 tanpa token |

## 3. Temuan

### A09-1 — Kredensial login diterima melalui query string

- **Severity usulan:** INFORMATIONAL (keputusan desain yang terdokumentasi)
- **Confidence:** Tinggi
- **Lokasi:** `src/api/routes.rs:28`, `src/api/routes.rs:34-36` (`login`); `src/api/routes.rs:95`, `src/api/routes.rs:101-103` (`loginv2`)
- **Bukti:**
  ```rust
  Query(mut params): Query<HashMap<String, String>>,
  ...
  for (key, value) in form { params.entry(key).or_insert(value); }
  ```
  Query dibaca lebih dahulu dan mengalahkan form. Saat keduanya dikirim, nilai query yang dipakai.
- **Akar masalah:** kompatibilitas dengan kontrak `@RequestParam` sistem lama.
- **Dampak & pemicu:** hanya klien sah yang memilih format ini. Email dan password dapat tersimpan di access log proxy atau
  gateway. Pihak yang dapat membaca log itu memperoleh kredensial. Penyerang anonim tidak dapat memaksanya.
- **Mitigasi yang ada:** `SECURITY.md:18-19` meminta form body; contoh README memakai form; log aplikasi tidak memuat query
  (`src/api/request_log.rs:7-8`); query tidak masuk ke klaim token (`src/api/routes.rs:69-71`); `Referrer-Policy: no-referrer`;
  route hanya menerima POST.
- **Standar:** OWASP ASVS 4.0.3 V8.3.1.
- **Rekomendasi:** pertahankan kontrak. Catat peringatan tanpa nilai ketika `password` berasal dari query, agar operator dapat
  menemukan klien yang perlu dipindahkan, lalu tetapkan jadwal penghentian. Pastikan proxy tidak mencatat query string.

### A09-2 — Allowlist CORS menerima origin `http://` non-loopback tanpa peringatan

- **Severity usulan:** INFORMATIONAL
- **Confidence:** Tinggi untuk perilaku; dampak bergantung pada konfigurasi operator
- **Lokasi:** `src/config/cors.rs:21`
- **Bukti:**
  ```rust
  matches!(scheme, "http" | "https")
  ```
  `http://frontend.example.com` diterima. Log startup hanya menyatakan allowlist aktif (`src/main.rs:45`).
- **Akar masalah:** `http` diizinkan untuk pengembangan lokal, tetapi tidak dibatasi ke loopback.
- **Dampak & pemicu:** memerlukan operator yang mendaftarkan origin HTTP publik. Pihak di jalur jaringan pengguna kemudian
  dapat mengubah halaman frontend dan mengambil token. Halaman HTTP sudah rentan dengan sendirinya; CORS hanya membuat
  penyebaran itu berfungsi tanpa tanda bahaya.
- **Mitigasi yang ada:** CORS nonaktif secara default; contoh `.env.postgres.example` memakai HTTPS untuk origin publik;
  `SECURITY.md:19` meminta hanya origin tepercaya.
- **Standar:** OWASP ASVS 4.0.3 V14.5.3, V9.1.1.
- **Rekomendasi:** catat peringatan startup bila ada origin `http` selain `localhost`, `127.0.0.1`, atau `[::1]`. Penolakan
  langsung dapat menghentikan deployment yang sudah berjalan, jadi peringatan lebih aman sebagai langkah pertama.

## 4. Diperiksa dan dinyatakan memadai

- **CSRF:** browser tidak melampirkan `Authorization: Bearer` secara otomatis, dan tidak ada cookie. Route form
  (`src/api/security.rs:95-107`) tetap memerlukan header itu. Login dapat dikirim lintas origin sebagai form sederhana,
  tetapi respons tidak menyetel sesi browser dan tidak terbaca oleh origin yang tidak terdaftar.
- **`allow_credentials(true)`** (`src/config/cors.rs:31`): tidak memberi akses tambahan selama API tidak memakai cookie.
  Origin tidak terdaftar tidak menerima `Access-Control-Allow-Origin`, walaupun `Access-Control-Allow-Credentials: true`
  tetap terkirim. Menghapusnya dapat merusak frontend yang memakai `credentials: "include"`. Tinjau ulang bila cookie
  kelak dipakai.
- **Header pada `/health/ready` dan preflight:** tidak lengkap (tabel bagian 2), tetapi isinya hanya status `UP`/`DOWN` atau
  body kosong. Tidak ada dampak yang ditemukan. Ini penyimpangan dari ASVS V14.4 yang meminta header di semua respons;
  melengkapinya bersifat opsional.
- **`OPTIONS` tanpa autentikasi saat CORS aktif:** handler tidak dijalankan dan body kosong. Efek sampingnya, `OPTIONS /admin`
  tidak lagi mengembalikan `Allow` dari `admin_options`, dan permintaan `OPTIONS` tidak tercatat di request log.
- **CSP:** tidak dikirim. API tidak menyajikan HTML, dan `nosniff` serta `X-Frame-Options: DENY` sudah ada. Nilainya kecil di
  sini; CSP utama harus dipasang pada host frontend.
- **`GET /api/v1/akunkeuangan/test`** (`src/api/routes.rs:311-319`): email dikirim tanpa escaping sebagai `application/xml`.
  Navigasi browser biasa tidak membawa header Bearer sehingga berakhir 403, dan email hanya dapat dibuat atau diubah oleh
  `UserAccount` level 4. Tidak ada jalur XSS yang ditemukan. Content type ini bagian dari kontrak yang diuji.
- **Pengiriman token:** token ada di body dan header `Authorization` respons login (`src/api/routes.rs:76-83`), dan header itu
  diekspos lewat CORS (`src/config/cors.rs:39`). Penerimanya sama, `no-store` berlaku, dan ini kontrak lama.
- **Path pada error JSON:** `path` dikodekan oleh `serde_json` dan dikirim sebagai `application/json` dengan `nosniff`.
- **Kompresi `transaksikeuangan/lists`:** penyerang lintas situs tidak dapat memicu permintaan terautentikasi, sehingga
  prasyarat serangan bergaya BREACH tidak terpenuhi.
- **Upload:** tidak ada route yang menyajikan kembali file, sehingga upload tidak menjadi stored XSS pada origin API.
- **`X-XSS-Protection: 1; mode=block`:** header usang dari default Spring; browser modern mengabaikannya.

Catatan untuk frontend eksternal: API mengembalikan teks pengguna (nama akun, kategori) apa adanya dalam JSON. Frontend wajib
melakukan output encoding saat menampilkannya.

## 5. Cakupan & keterbatasan

- Frontend eksternal, konfigurasi TLS, header, dan log pada edge Railway atau reverse proxy tidak tersedia untuk direview.
  Nilai `CORS_ALLOWED_ORIGINS` produksi tidak diketahui.
- Pemeriksaan in-process memakai backend memory. Middleware dan router sama dengan produksi, tetapi header yang ditambah
  atau dihapus oleh proxy tidak teramati. Respons 415, 429, 5xx, dan 503 dinilai dari kode, tidak dijalankan.
- Error yang dibuat oleh server HTTP sebelum router (misalnya request cacat) tidak melewati middleware aplikasi; tidak diuji.
- Kuota login, masa berlaku token, dan ketiadaan endpoint logout berada dalam cakupan agen autentikasi dan API.
