# Audit trail

Setiap perubahan data dan percobaan login dicatat di PostgreSQL dengan format yang
sama seperti `akunkeuangan-service-v2`: satu baris `auditevent` per permintaan dan
satu baris `auditevententry` per data yang berubah.

## Yang dicatat

| Kejadian | `name` pada entri | `entityName` |
| --- | --- | --- |
| Buat kantong | `CREATED` 2x: data utama dan revisinya | `AkunKeuangan` |
| Ubah kantong | `CREATED` revisi baru, `UPDATED` revisi lama, `UPDATED` data utama | `AkunKeuangan` |
| Buat, ubah pengguna; ganti password | Sama seperti kantong | `User` |
| Buat, ubah kategori | `CREATED`, `UPDATED` | `Category` |
| Buat, ubah transaksi | `CREATED`, `UPDATED` | `TransaksiKeuangan` |
| Transfer antar kantong | `CREATED` untuk tiap sisi dan biayanya | `TransaksiKeuangan` |
| Buat, ubah anggaran | `CREATED`, `UPDATED` | `Budget` |
| Buat, ubah role | `CREATED`, `UPDATED` | `UserRole` |
| Buat, ubah, nonaktifkan profil izin | `CREATED`, `UPDATED` | `PermissionProfile` |
| Hapus data apa pun | `DELETED`, isi `data` juga `DELETED` | sesuai data |
| Login berhasil | `RESULT` | `User` |
| Login gagal | `ERROR` | `User` |
| Logout | `RESULT`, isi `data` `Logout` | `User` |

Entri ditulis dalam transaksi database yang sama dengan perubahannya. Perubahan
yang dibatalkan tidak meninggalkan catatan. Login yang ditolak karena terlalu
sering mencoba (429) tidak dicatat.

## Membaca audit

Semua endpoint memerlukan token administrator (`UserAccount`, level 4); pengguna
lain mendapat 406.

| Endpoint | Hasil |
| --- | --- |
| `GET /event/events` | Daftar kejadian, terbaru dahulu |
| `GET /event/evententries?eventId=…` | Rincian satu kejadian, terbaru dahulu |
| `GET /event/evententrynames` | Nilai `entryName` yang sah |
| `GET /event/eventtypes` | Nilai `eventType` yang sah |

Filter `/event/events`, semuanya opsional:

| Parameter | Arti |
| --- | --- |
| `userId`, `participantMainId` | Bagian dari `AKN/EMAIL` |
| `eventName` | Bagian dari path, misalnya `/api/v1/user/login` |
| `eventId` | Bagian dari ID kejadian |
| `eventType` | Satu atau beberapa, dipisah koma |
| `from`, `to` | Waktu dengan offset: `2026-12-29T00:00:00+07:00` |
| `entryName` | `CREATED`, `UPDATED`, `DELETED`, `RESULT`, `ERROR`, dan lainnya, dipisah koma |
| `entityType` | Bagian dari `entityName`, misalnya `AkunKeuangan` |
| `entryBusinessId` | Bagian dari `businessIdentifier`, misalnya nama kantong |
| `limit` | Bawaan 1.000, maksimal 100.000 |

Contoh:

```text
Siapa yang menghapus data hari ini   /event/events?entryName=DELETED&from=2026-12-29T00:00:00+07:00
Login gagal                          /event/events?entryName=ERROR&eventName=/api/v1/user/login
Semua kegiatan satu pengguna         /event/events?userId=budi@example.com
Perubahan pada kantong               /event/events?entityType=AkunKeuangan
```

```json
[{ "id": "0f6c…", "name": "/api/v1/akunkeuangan", "type": "WEB_REQUEST",
   "userName": "AKN/BUDI@EXAMPLE.COM", "participantMainId": "AKN/BUDI@EXAMPLE.COM",
   "timeStamp": "2026-12-29T15:04:05+07:00", "nanoSecondsOnTimestamp": 123456000,
   "remoteHost": "203.0.113.7" }]
```

`id` sama dengan header `x-request-id` dan `request_id` di log. Seperti Gson di
Java, field kosong tidak ditulis dan `entityId`, `masterId`, `revisionId` yang
kosong bernilai 0. Isi `data` di atas 90 karakter disimpan terkompresi (zlib);
API tetap mengembalikannya sebagai teks.

## Perbedaan dari Java

- **Password tidak pernah masuk audit.** `businessIdentifier` pengguna di Java ikut
  memuat hash password dan salt. Di sini hanya nama, email, username, dan ID.
- **Login dicatat.** Java hanya menulis baris log untuk login. Email yang tidak
  cocok dengan akun mana pun tidak disimpan, karena orang kadang mengetik password
  di kolom email.
- **Hanya administrator yang bisa membaca.** Di Java semua pengguna yang login bisa.
- **Hapus dicatat sebagai `DELETED`.** Java tidak punya endpoint hapus kantong,
  kategori, dan transaksi, dan mencatat hapus pengguna sebagai `UPDATED`.
- **Tidak ada antrean JMS.** Catatan yang satu transaksi dengan datanya tidak perlu
  dikirim ulang.
- **Parameter opsional.** Java mewajibkan semua parameter ada walaupun kosong.

## Catatan operasional

- Tabel `auditevent` dibuat oleh migrasi `202612290001`. Kegiatan sebelum migrasi
  itu tidak tercatat.
- Di belakang proxy, `remoteHost` berisi alamat proxy kecuali
  `LOGIN_CLIENT_IP_HEADER` diatur. Untuk website, alamat pengunjung dicatat bila
  `AKUN_GATEWAY_SECRET` diatur; lihat [RAILWAY.md](RAILWAY.md#batas-percobaan-login).
- Waktu mengikuti `APP_UTC_OFFSET_MINUTES`.
- Catatan tidak dihapus otomatis dan memuat email serta data keuangan. Tentukan
  masa simpan, dan batasi akses ke kedua tabel ini di database.
- Hanya tersedia pada backend PostgreSQL.
