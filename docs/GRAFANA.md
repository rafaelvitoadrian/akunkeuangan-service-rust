# Menghubungkan backend ke Grafana

Opsional. Selama `OTEL_EXPORTER_OTLP_ENDPOINT` kosong, backend tidak mengirim apa pun dan berjalan seperti biasa.

Bila sudah diisi tetapi Grafana mati, lambat, atau menolak datanya, backend tetap melayani permintaan seperti biasa. Data dikirim di latar belakang, dan yang gagal terkirim dibuang. Log hanya mencatat satu baris saat gangguan mulai dan satu baris saat pulih.

## 1. Ambil alamat dan kuncinya

**Grafana Cloud** (ada paket gratis):

1. Masuk ke [grafana.com](https://grafana.com), lalu buka stack Anda.
2. Pada kartu **OpenTelemetry**, pilih **Configure**, lalu buat token.
3. Salin nilai `OTEL_EXPORTER_OTLP_ENDPOINT` dan `OTEL_EXPORTER_OTLP_HEADERS` yang ditampilkan.

**Grafana di server sendiri** memerlukan penerima OTLP yang menyimpan metrik ke Prometheus atau Mimir dan log ke Loki, misalnya Grafana Alloy atau OpenTelemetry Collector. Isi alamat dasarnya, misalnya `http://alloy:4318`; backend menambahkan `/v1/metrics` dan `/v1/logs` sendiri. Pakai HTTPS bila datanya melewati internet.

## 2. Isi variabel

| Nama | Isi |
| --- | --- |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | Alamat dari langkah 1 |
| `OTEL_EXPORTER_OTLP_HEADERS` | Diawali `Authorization=Basic%20`. Kosongkan bila penerimanya tanpa kunci |

- **Railway:** **Variables** pada service API. Railway men-deploy ulang setelah disimpan.
- **Docker:** `.env` di folder Compose, lalu `docker compose up -d`.

Nilai kedua adalah kunci rahasia. Jangan memasukkannya ke Git atau chat.

Untuk mematikan, kosongkan `OTEL_EXPORTER_OTLP_ENDPOINT` atau isi `OTEL_SDK_DISABLED=true`.

## 3. Impor dasbor

Di Grafana buka **Dashboards → New → Import**, lalu unggah [`grafana/backend-dashboard.json`](grafana/backend-dashboard.json). Pilih sumber data Prometheus dan Loki Anda di bagian atas dasbor. Data pertama muncul sekitar satu menit setelah backend menyala.

Jika tetap kosong, cari `Grafana` di log backend:

| Isi log | Artinya |
| --- | --- |
| Tidak ada baris itu | Datanya diterima, atau `OTEL_EXPORTER_OTLP_ENDPOINT` belum terisi |
| `Grafana export is off` | Alamat atau header salah format |
| `problem="HTTP 401"` atau `403` | Kunci salah, atau tokennya tanpa izin menulis metrik dan log |
| `problem="HTTP 404"` | Alamatnya salah; biasanya kurang `/otlp` |
| `problem="no connection"` | Alamat tidak dapat dihubungi dari server |

## Peringatan yang disarankan

Buat di **Alerting → Alert rules**. Untuk aturan pertama, atur **No data** menjadi **Alerting**.

| Kapan | Query |
| --- | --- |
| Backend berhenti melapor | `count(last_over_time(process_uptime_seconds{job="akunkeuangan-service-rust"}[5m])) < 1` |
| Lebih dari 5% permintaan gagal | `sum(rate(http_server_responses_total{job="akunkeuangan-service-rust",outcome="server_error"}[10m])) / sum(rate(http_server_responses_total{job="akunkeuangan-service-rust"}[10m])) > 0.05` |
| Koneksi database hampir habis | `sum(db_client_connection_count{job="akunkeuangan-service-rust",db_client_connection_state="used"}) / sum(db_client_connection_max{job="akunkeuangan-service-rust"}) > 0.9` |

Grafana tidak dapat melapor bila Grafana sendiri mati, dan data yang dikirim backend tidak membuktikan bahwa alamat publiknya terbuka. Untuk itu periksa `/health/ready` dari luar.

## Yang dikirim

- **Metrik**, tiap 60 detik: jumlah dan lama permintaan menurut pola alamat (`/api/v1/akunkeuangan/:id`, bukan ID-nya), metode dan kode status; koneksi database; lama server menyala.
- **Log:** baris log backend, kecuali satu baris per permintaan yang berhasil. `request_id` sama dengan header `x-request-id`, log server, dan Audit Trail.

Email, token, password, nama, nominal, isi permintaan, dan query string tidak dikirim. Yang juga tidak dikirim adalah ID pengguna; cocokkan lewat `request_id` di log server.
