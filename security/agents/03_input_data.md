# AGENT 03 — Input & Data Handling

## 1. Ruang lingkup & file yang direview

Dibaca penuh: `src/util/jackson_serde.rs`, `src/util/mod.rs`, `src/security.rs`, `src/lifecycle.rs`, `src/models.rs`,
`src/api/{upload,routes,security,errors,auth_middleware,http_contract,request_log,login_limit}.rs`,
`src/db/{json_shape,audit_gson,finance,postgres_finance,postgres_impl,postgres_lifecycle,postgres_security,postgres_security_graph}.rs`,
`src/lib.rs`, `src/main.rs`, `migrations/postgres/*.sql`, `tests/request_compatibility.rs`, `SECURITY.md`.

Pengukuran dilakukan secara lokal: fungsi library dipanggil langsung (tanpa HTTP) dari harness di scratchpad, memakai
PostgreSQL 16 sekali pakai dan schema `a03` yang sudah di-drop. Build release, 4 core. Angka bersifat indikatif.

## 2. Kontrol yang sudah ada

| Kontrol | Lokasi |
| --- | --- |
| Semua nilai SQL memakai bind; nama tabel/kolom hanya dari konstanta | `src/db/postgres_lifecycle.rs:31,41,70-74` |
| Decimal tidak pernah melewati `f64`; string divalidasi regex | `src/util/jackson_serde.rs:33-53` |
| Body harus objek JSON; relasi bersarang divalidasi tipenya | `src/util/jackson_serde.rs:117-119,124-140`; `src/lifecycle.rs:43-54` |
| Field server-side dari klien diabaikan (`actor_ident` `serde(skip)`, `saldo`, `idUser`, `pwdHash`, `salt`, `internalreference`) | `src/models.rs:214-216,261-263`; `src/db/postgres_impl.rs:605-615,697-708,870` |
| Binding form: allowlist field, maksimum 8 token, indeks < 256 | `src/security.rs:259-280,293` |
| Upload: nama divalidasi, `create_new` + `hard_link`, panjang nama <= 255 byte | `src/api/upload.rs:133-160` |
| Batas body bawaan axum 2 MiB untuk extractor `String`, `Form`, `Multipart` | tidak ada override `DefaultBodyLimit` di `src/` |

## 3. Temuan

### A03-1 — Binding form mengalokasikan memori ~900x ukuran body, sebelum pemeriksaan hak

- **Severity usulan:** MEDIUM
- **Confidence:** Tinggi (diukur)
- **Lokasi:** `src/security.rs:293-302` (auto-grow), `src/security.rs:280`; urutan pemeriksaan di `src/api/security.rs:106-122`
- **Bukti:**

  ```rust
  anyhow::ensure!(index < 256, "bean index exceeds auto-grow limit");
  ...
  while array.len() <= index { array.push(Value::Null); }
  ```

  Batas 256 berlaku per array, bukan per request. Indeks boleh ditumpuk sampai 7 tingkat, dan boleh dipakai pada field
  skalar (misalnya `ident`), sehingga satu key sekitar 20 byte membuat satu array baru berisi 256 `Value`.

  | Body | Puncak RSS proses | Waktu |
  | --- | --- | --- |
  | 100 KB | 97 MB | 0,06 detik |
  | 400 KB | 368 MB | 0,25 detik |
  | 1,32 MB | 1.163 MB | 0,75 detik |

  Body 1,32 MB masih di bawah batas 2 MiB. `bind_form` bahkan mengembalikan `Ok` untuk input ini.
- **Akar masalah:** tidak ada anggaran total elemen; handler `write` melakukan binding sebelum `security_write` memanggil
  `require_function(UserAccount, 4)`.
- **Dampak & pemicu:** setiap pengguna dengan sesi sah, termasuk yang tidak punya hak `UserAccount`, pada enam path
  role/profile. Beberapa request paralel dapat menghabiskan memori container; hanya satu replica yang didukung, dan
  restart membatalkan semua sesi (kunci JWT per proses).
- **Mitigasi yang ada:** autentikasi wajib dan tidak ada pendaftaran mandiri; batas body 2 MiB; memori dilepas setelah request.
- **Standar:** ASVS 4.0.3 V5.1.3, V11.1.4; OWASP API4:2023.
- **Rekomendasi:** (1) panggil `require_function` di `api/security.rs::write` sebelum `bind_form`, dan pertahankan
  pemeriksaan di dalam transaksi; (2) hitung total elemen yang ditumbuhkan per request dan tolak dengan 400 bila melewati
  anggaran, misalnya 16.384. Kontrak form yang sah tidak berubah.

### A03-2 — Eksponen decimal tidak dibatasi: request 87 byte menambah ~394 KB pada setiap respons daftar

- **Severity usulan:** MEDIUM
- **Confidence:** Tinggi (diukur)
- **Lokasi:** `src/util/jackson_serde.rs:33-51`; kolom `NUMERIC` tanpa presisi di `migrations/postgres/0001_initial.sql:79,92,93`;
  pembacaan `::text` di `src/db/postgres_impl.rs:249,255`; `fetch_all` di `src/db/postgres_impl.rs:432`
- **Bukti:** `Value::Number(v)=>Ok(Some(ExactDecimal(v)))` menerima `1e131071` apa adanya. PostgreSQL menyimpannya dalam
  sekitar 10 byte, tetapi `::text` menghasilkan 131.072 karakter. Field `jenis`, `nominal`, dan `category_type` terkena;
  `saldo` tidak, karena nilai dari klien diabaikan.

  | 100 transaksi | Body per request | Ukuran JSON `/transaksikeuangan/lists` |
  | --- | --- | --- |
  | nilai `1` | 73 byte | 150 KB |
  | nilai `1e131071` | 87 byte | 39,5 MB |

- **Akar masalah:** format decimal divalidasi, besarannya tidak.
- **Dampak & pemicu:** pengguna terautentikasi biasa, pada akunnya sendiri. Efeknya **persisten**: 1.000 baris (diekstrapolasi)
  menghasilkan sekitar 394 MB per GET, disusun penuh di memori lalu dikompresi. Beberapa GET paralel dapat menghentikan
  satu-satunya replica.
- **Mitigasi yang ada:** filter pemilik; encoding di `spawn_blocking`; PostgreSQL menolak nilai di atas 131.072 digit.
- **Standar:** ASVS 4.0.3 V5.1.3, V5.1.4, V13.2.2; OWASP API4:2023.
- **Rekomendasi:** di `exact_decimal::deserialize`, untuk cabang `Number` dan `String`, hitung digit integer dan skala setelah
  eksponen diterapkan **tanpa** mengekspansi nilainya, lalu tolak bila salah satu > 38 (NUMBER Oracle maksimum 38 digit).
  Hasilnya 400 yang sudah ada. Nilai 30 digit pada `tests/request_compatibility.rs` tetap lolos. Opsional: migrasi
  `CHECK (...) NOT VALID`; periksa data lama terlebih dahulu.

### A03-3 — Panjang string tidak dibatasi, dan relasi berukuran besar disalin ke setiap baris daftar

- **Severity usulan:** MEDIUM
- **Confidence:** Tinggi (diukur)
- **Lokasi:** `src/models.rs:90-96,123-125,147-152,169-170` (tanpa batas panjang); `src/db/postgres_impl.rs:473-489`
  (kategori disalin per transaksi); `src/db/postgres_impl.rs:1171` (`account.clone()` per kategori)
- **Bukti:** `output.extend_from_slice(category.map(Vec::as_slice).unwrap_or(b"null"));` menulis kategori lengkap, beserta
  akunnya, untuk setiap transaksi. Satu kategori dengan `category_name` 1 MB dan 100 transaksi berbody 73 byte menghasilkan
  respons **100 MB**. Ukuran respons = ukuran relasi x jumlah transaksi.
- **Akar masalah:** kolom `TEXT` dan DTO tanpa panjang maksimum; satu-satunya batas adalah body 2 MiB.
- **Dampak & pemicu:** sama dengan A03-2, dengan jalur dan perbaikan yang berbeda: membatasi decimal tidak menutup temuan ini.
- **Mitigasi yang ada:** batas body 2 MiB; hanya data milik sendiri; kategori di-encode sekali, tetapi tetap disalin ke output.
- **Standar:** ASVS 4.0.3 V5.1.3, V5.1.4; OWASP API4:2023.
- **Rekomendasi:** validasi panjang di batas API (400) untuk `name`, `category_name`, `description`, dan `externalreference`,
  disesuaikan dengan panjang kolom Oracle lama. Batas itu tidak tercatat di repositori, jadi **pemilik perlu menetapkannya**;
  titik awal yang wajar 255 untuk nama/referensi dan 4.000 untuk deskripsi. Pagination opsional adalah tindak lanjut terpisah.

### A03-4 — `id` bersarang disalin berulang di `parse_request` dan memblokir worker async

- **Severity usulan:** MEDIUM
- **Confidence:** Tinggi (diukur)
- **Lokasi:** `src/util/jackson_serde.rs:104-111` (salinan di baris 107); dipanggil sinkron dari handler, termasuk sebelum
  pemeriksaan hak di `src/api/routes.rs:194` dan `src/api/routes.rs:241`
- **Bukti:** `if key=="id" || key=="entityIdent" {identity=Some(value.clone());}` menyalin seluruh subtree pada setiap tingkat.
  Untuk `{"id":{"id":{...[0,0,...]}}}` biayanya kedalaman x ukuran (kedalaman dibatasi `serde_json` sekitar 127).

  | Body | Kedalaman | Waktu CPU |
  | --- | --- | --- |
  | 2,0 MB | 1 | 0,24 detik |
  | 2,0 MB | 120 | **8,45 detik** |

- **Akar masalah:** `clone` nilai yang belum diketahui skalar, di dalam rekursi, pada thread runtime Tokio.
- **Dampak & pemicu:** setiap pengguna terautentikasi, pada semua POST/PUT JSON. Request paralel sebanyak jumlah worker
  menahan seluruh API, termasuk `/health/ready`, selama beberapa detik, lalu dapat diulang.
- **Mitigasi yang ada:** autentikasi; batas body 2 MiB; batas rekursi `serde_json`.
- **Standar:** ASVS 4.0.3 V11.1.4, V13.2.2; OWASP API4:2023.
- **Rekomendasi:** catat hanya key terakhir yang cocok selama loop, lalu pindahkan nilainya satu kali setelah loop dengan
  `Value::take`. Semantik "properti terakhir menang" dan clamp negatif tetap sama.

### A03-5 — Input tidak valid tertentu menghasilkan 500, bukan 400

- **Severity usulan:** INFORMATIONAL
- **Confidence:** Tinggi (diuji pada fungsi repository dan `failure`)
- **Lokasi:** `src/api/security.rs:36-43`; login di `src/api/routes.rs:57-61,119-125`
- **Bukti:** status 500 untuk `name` berisi `\u0000`, `nominal` `1e200000`, `transactionDate` tahun 0 atau negatif. Email login
  berisi NUL juga gagal di database; jalur ini dapat dipicu tanpa autentikasi, dalam batas 300 login per menit.
- **Akar masalah:** SQLSTATE kelas 22 (data exception) tidak dipetakan, dan byte NUL tidak ditolak di batas API.
- **Dampak:** log error palsu yang menyamarkan gangguan nyata. Transaksi di-rollback; tidak ada kebocoran detail atau korupsi data.
- **Mitigasi yang ada:** respons generik; PostgreSQL menolak nilainya.
- **Standar:** ASVS 4.0.3 V5.1.4, V7.4.1.
- **Rekomendasi:** di `failure`, petakan SQLSTATE berawalan `22` ke 400; pada login, perlakukan email berisi NUL sebagai
  kredensial salah.

## 4. Diperiksa dan dinyatakan memadai

- **SQL injection:** tidak ditemukan. Semua `format!` SQL memakai konstanta; pola pencarian role juga di-bind.
- **Panic dari input:** tidak ditemukan. `unwrap/expect/unreachable!` non-test hanya bergantung pada konstanta, token
  base64url, route terdaftar, atau kolom database. `timestamp_to_sql` diuji pada batas atas dan bawah dengan offset 0 dan
  +/-1439 menit tanpa overflow. `accountType` negatif menghasilkan 400.
- **Mass assignment:** tidak ditemukan field yang menaikkan hak atau mengubah saldo/pemilik. `updatedDate` saat create masih
  diterima dari klien (`postgres_impl.rs:811,868`); hanya metadata milik sendiri dan mengikuti kontrak lama.
- **JSON rakitan tangan:** aman. Upload menolak kontrol, `"`, dan `\` (`upload.rs:133-134`); daftar transaksi memakai
  `serde_json::to_writer` untuk setiap key dan nilai (`postgres_impl.rs:484-492`).
- **Path traversal/overwrite upload:** `/`, `\`, `:`, `.`, `..`, dan karakter kontrol ditolak pada nama dan postfix; pembuatan
  eksklusif. Jenis file tidak divalidasi, tetapi aplikasi tidak menyajikan kembali file dan endpoint memerlukan level 4.
- **Regex decimal:** crate `regex` berjalan linear; digit Unicode yang lolos `\d` ditolak oleh parser `serde_json`.
- **Dekompresi audit:** `inflate` (`audit_gson.rs:84-90`) tidak membatasi output, tetapi aplikasi tidak pernah menulis
  `auditevententry` dan pembacaan memerlukan level 4. Bukan temuan karena tidak ada jalur dari input HTTP. Tambahkan
  `Read::take` sebelum penulisan audit diimplementasikan.

## 5. Cakupan & keterbatasan

- Pengukuran memanggil fungsi langsung, bukan server HTTP; overhead kompresi dan beban paralel tidak diukur. Angka 1.000
  transaksi pada A03-2 adalah ekstrapolasi linear dari 100 transaksi.
- Pengujian memakai PostgreSQL 16; target produksi adalah PostgreSQL 17.
- Batas memori deployment Railway tidak diketahui; ambang kehabisan memori bergantung padanya.
- Aturan bisnis (misalnya `nominal` negatif atau null) tidak dinilai karena tidak didefinisikan di repositori.
- Backend Oracle dan memory tidak direview (di luar lingkup produksi).
