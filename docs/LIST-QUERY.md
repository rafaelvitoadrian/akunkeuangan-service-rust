# Filter, sorting, dan pagination pada endpoint daftar

Semua parameter opsional. Tanpa parameter di bawah ini, respons sama persis
dengan sebelumnya: seluruh data, format dan urutan lama.

## Parameter

| Parameter | `/api/v1/transaksikeuangan/lists` | `/api/v1/category/lists` | `/api/v1/akunkeuangan` | `/api/v2/user` |
| --- | --- | --- | --- | --- |
| `search` (maks. 200 karakter) | `name`, `description`, `internalreference`, `externalreference`, `nominal`, nama kategori | `category_name` | `name`, `accountNumber`, `description` | `name`, `email`, `username` |
| Arah: `1` masuk, `2` keluar | `jenis` | `category_type` | - | - |
| `category_id` | ya | - | - | - |
| `date_from`, `date_to` (`YYYY-MM-DD`, inklusif) | ya | - | - | - |
| `sort_by` (yang pertama = default) | `transactionDate`, `nominal`, `name` | `createdDate`, `category_name`, `category_type` | `id`, `name`, `accountNumber`, `saldo` | `id`, `name`, `email`, `username` |
| `sort_order` | `asc` / `desc`; default `desc` untuk tanggal, `asc` untuk lainnya | sama | sama | sama |
| `page` (mulai 1), `limit` (1-200, default 25) | ya | ya | ya | ya |

- Semua filter digabung dengan AND. `search` tidak membedakan huruf besar/kecil,
  dan `%` atau `_` dicari sebagai teks biasa.
- `date_from`/`date_to` dicocokkan dengan nilai `transactionDate` di respons.
  Transaksi tanpa tanggal tidak ikut bila filter tanggal dipakai.
- Nilai kosong selalu di urutan terakhir. ID dipakai sebagai pembeda, sehingga
  baris bernilai sama tidak berpindah halaman.
- Parameter kosong, tidak dikenal, atau bertanda `-` pada tabel diabaikan.
- Filter tanpa `page`/`limit` mengembalikan semua baris yang cocok.

## Respons

`page` atau `limit` menambahkan `pagination`. Transaksi dan kantong juga mendapat
`summary`: total semua baris yang cocok, bukan hanya halaman itu. Isinya `income`
dan `expense` untuk transaksi, dan `saldo` untuk kantong (`null` bila totalnya
melebihi 28 digit). `GET /api/v1/akunkeuangan?limit=1` cukup untuk total saldo.

```
GET /api/v1/transaksikeuangan/lists?idAkun=1&jenis=2&date_from=2026-12-01&date_to=2026-12-31&page=1&limit=25
```

```json
{
  "data": [],
  "IdAkun": 1,
  "pagination": { "page": 1, "limit": 25, "total": 0, "total_pages": 0 },
  "summary": { "income": 0, "expense": 0 }
}
```

`/api/v2/user` tetap berupa array. Hanya dengan `page`/`limit` bentuknya menjadi
`{"data": [...], "pagination": {...}}`.

Parameter tidak valid menghasilkan 400 dengan format error biasa ditambah
`message`, misalnya `"limit must be an integer between 1 and 200"`.

## Saldo kantong

`saldo` dihitung saat dibaca: saldo tersimpan + pemasukan - pengeluaran dari
transaksi aktif. Mencatat, mengubah, memindahkan, atau menghapus transaksi
langsung terlihat di saldo.

Saldo tersimpan hanya berisi hasil settlement sistem lama. Transaksi yang
`internalreference`-nya ada di `csv_settlementinstruction_akunkeuangan` sudah
termasuk di dalamnya dan tidak dihitung lagi. Akibatnya, mengubah atau menghapus
transaksi yang sudah di-settle tidak mengubah saldo.

Untuk database hasil impor, pastikan tabel settlement itu ikut diimpor. Query ini
menampilkan kantong yang perlu dicek; hasil kosong berarti aman:

```sql
SELECT a.id, a.saldo AS saldo_tersimpan, count(*) AS transaksi_belum_settle
FROM akunkeuangan a JOIN transaksikeuangan t ON t.id_akuntransaksi = a.id
WHERE a.ident_master IS NULL AND a.saldo <> 0 AND t.archived_at IS NULL
  AND NOT EXISTS (SELECT 1 FROM csv_settlementinstruction_akunkeuangan s
                  WHERE s.instructionreference = t.internalreference)
GROUP BY a.id, a.saldo;
```

## Laporan

```
GET /api/v1/transaksikeuangan/report?idAkun=1&date_from=2026-12-01&date_to=2026-12-31
```

Filter opsional: `date_from`, `date_to`, `jenis`, `category_id`. Contoh isi
(`buckets` dipotong):

```json
{
  "data": {
    "date_from": "2026-12-01", "date_to": "2026-12-31", "days": 31,
    "count": 3, "income": 1000.50, "expense": 200.25, "net": 800.25,
    "opening_balance": 500.00, "closing_balance": 1300.25, "transfer_net": 0,
    "previous_three_month_average": { "income": 900.00, "expense": 150.00 },
    "categories": [
      { "category_id": 2, "category_name": "Gaji", "category_type": 1, "amount": 1000.50,
        "count": 1, "previous_three_month_average": 900.00 },
      { "category_id": null, "category_name": null, "category_type": 2, "amount": 200.25,
        "count": 2, "previous_three_month_average": 150.00 }
    ],
    "interval": "day",
    "buckets": [{ "date": "2026-12-01", "income": 0, "expense": 200.25, "balance": 299.75 }],
    "mismatched": 0, "undated": 0, "invalid": 0
  },
  "IdAkun": 1
}
```

- Aturannya sama dengan `ReportDataset` di aplikasi: arah mengikuti
  `category_type` bila valid, selain itu `jenis`. `mismatched` menghitung
  transaksi yang keduanya berbeda.
- `interval` untuk grafik: `day` sampai 31 hari, `month` sampai 120 bulan,
  selebihnya `year`. Periode tanpa transaksi tetap ada dengan nilai 0.
- Rata-rata memakai tiga bulan kalender penuh sebelum bulan `date_from` (atau
  bulan ini bila kosong), dibulatkan dua desimal.
- `categories` diurutkan dari nominal terbesar; `category_id` `null` berarti tanpa
  kategori. Rata-rata per hari = `income` atau `expense` dibagi `days`.
- `opening_balance` dan `closing_balance` adalah saldo kantong tepat sebelum
  `date_from` dan pada akhir `date_to`: saldo sekarang dikurangi transaksi
  sesudahnya. Dihitung menurut `jenis`, sama seperti `saldo` kantong, jadi
  selisihnya bisa berbeda dari `net` bila `mismatched` tidak 0.
- `transfer_net` adalah uang yang masuk dari kantong lain dikurangi yang keluar.
  Transfer mengubah saldo, tetapi tidak dihitung sebagai `income` atau `expense`.
- `buckets[].balance` adalah saldo pada akhir titik grafik itu, termasuk transfer.
  Ketiga data saldo ini `null` bila `jenis` atau `category_id` dipakai.
- `invalid` adalah transaksi tanpa nominal atau `jenis` yang valid; tidak ikut
  total. `undated` ikut total tetapi tidak masuk grafik.
- Hanya tersedia pada backend PostgreSQL.

## Ringkasan beranda

```
GET /api/v1/transaksikeuangan/overview?idAkun=1&date_to=2026-12-31
```

Satu permintaan untuk layar beranda; `date_to` opsional (bawaan: hari ini).

```json
{
  "data": {
    "date": "2026-12-31",
    "daily": [{ "date": "2026-09-01", "income": 0, "expense": 200.25 }],
    "week": { "date_from": "2026-12-28", "date_to": "2026-12-31", "categories": [] },
    "month": { "date_from": "2026-12-01", "date_to": "2026-12-31", "categories": [
      { "category_id": 7, "category_name": "Kuliner", "category_type": 2, "amount": 200.25, "count": 2 }
    ] }
  },
  "IdAkun": 1
}
```

- `daily` memuat setiap hari sejak tiga bulan kalender penuh sebelum bulan
  `date_to`, cukup untuk membandingkan bulan ini dengan rata-rata tiga bulan dan
  minggu ini dengan minggu lalu.
- `week` dimulai hari Senin. Aturan arah dan `invalid` sama dengan laporan.

## Transfer antar kantong

`POST /api/v1/transfer` memindahkan uang antara dua kantong milik pengguna yang
sama. Perlu izin Transaction tingkat Initiate.

```json
{"requestId":"6f1c…-uuid","fromAccount":1,"toAccount":2,"nominal":500000,
 "fee":2500,"description":"opsional","transactionDate":"2026-12-31T10:00:00"}
```

- Responsnya `{"id","from","to","fee"}`: satu pengeluaran di kantong asal dan satu
  pemasukan di kantong tujuan. Saldo keduanya langsung berubah.
- Kedua sisi **tidak dihitung** dalam laporan, ringkasan beranda, anggaran, dan
  `summary` daftar transaksi. Biaya (`fee`, opsional) dicatat sebagai pengeluaran
  biasa, jadi tetap dihitung.
- `requestId` dibuat aplikasi sekali per formulir. Mengirimnya lagi menghasilkan
  409, sehingga percobaan ulang tidak mencatat transfer dua kali.
- Di daftar dan detail, kedua sisi membawa
  `"transfer":{"id":"…","account":{"id":2,"name":"Tabungan"}}` dengan kantong
  lawannya. Transaksi lain tidak punya field ini.
- Transfer tidak bisa diedit (409). Menghapus salah satu sisi menghapus keduanya;
  biayanya dihapus terpisah.

## Anggaran

Batas pengeluaran per kategori, atau seluruh pengeluaran kantong bila
`category_id` kosong. Pengguna hanya membaca anggaran kantongnya sendiri; menulis
perlu izin Transaction tingkat Initiate.

| Method | Path | Isi |
| --- | --- | --- |
| `GET` | `/api/v1/budget?idAkun=1&date=2026-12-31` | Semua anggaran untuk periode yang memuat `date` (default hari ini) |
| `POST` | `/api/v1/budget` | `{"idAkun":1,"category_id":12,"period":"month","amount":1500000}` |
| `PUT` | `/api/v1/budget` | Sama, ditambah `id` |
| `DELETE` | `/api/v1/budget/{id}` | `true` |

`period` bernilai `month` atau `week` (Senin–Minggu). Satu kategori hanya boleh
punya satu anggaran per jenis periode; yang kedua ditolak dengan 409. Kategori
harus kategori pengeluaran milik kantong itu. Menghapus kategori mengakhiri
anggarannya.

Setiap baris berisi `spent`, `remaining` (negatif bila lewat batas),
`daily_average`, `projected`, dan `recommended_daily`. `projected` meneruskan
rata-rata harian sampai akhir periode, jadi pada hari-hari awal angkanya masih
kasar. `recommended_daily` membagi sisa anggaran dengan `days_left`, termasuk
hari ini.

## Pemakaian untuk aplikasi Android (`ifintrack-android/flutter_app`)

| Layar | Permintaan |
| --- | --- |
| Transaksi | `page`, `limit=25`, `search`, `jenis`, `date_from`, `date_to`, `sort_order`; ringkasan dari `summary` |
| Dashboard | `limit=4`: transaksi terbaru sekaligus total masuk/keluar |
| Laporan | `/report` dengan `date_from` dan `date_to`; rincian memakai `jenis` dan `category_id` |
| Total saldo kantong | `/api/v1/akunkeuangan?limit=1`, lalu `summary.saldo` |
| Notifikasi bank | `search=[IFINBANK:<id>]&limit=2` untuk memeriksa transaksi ganda |
| Kategori, kantong, pengguna | `search`, `page`, `limit` |

Pencarian sebaiknya diberi jeda sekitar 300 ms setelah pengguna berhenti mengetik.
