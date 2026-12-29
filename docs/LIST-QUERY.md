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

`page` atau `limit` menambahkan `pagination`. Khusus transaksi ada juga
`summary`: total semua baris yang cocok, bukan hanya halaman itu.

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

## Pemakaian untuk aplikasi Android (`ifintrack-android/flutter_app`)

| Layar | Permintaan |
| --- | --- |
| Transaksi | `page`, `limit=25`, `search`, `jenis`, `date_from`, `date_to`, `sort_order`; ringkasan dari `summary` |
| Dashboard | `limit=4`: transaksi terbaru sekaligus total masuk/keluar |
| Laporan | `date_from` dan `date_to` sesuai periode |
| Notifikasi bank | `search=[IFINBANK:<id>]&limit=2` untuk memeriksa transaksi ganda |
| Kategori, kantong, pengguna | `search`, `page`, `limit` |

Pencarian sebaiknya diberi jeda sekitar 300 ms setelah pengguna berhenti mengetik.
