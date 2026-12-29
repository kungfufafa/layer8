# Notifikasi

Layer8 mengabari saat ada yang mati, nyala lagi, atau SSL-nya hampir habis, juga saat langganan hampir habis, backup gagal atau terlambat, penyimpanan hampir penuh atau tidak bisa dihubungi, tunnel terputus, akun atau server tidak bisa dibaca, atau Layer8 sendiri berhenti. Semuanya diatur di halaman **Status**, bagian **Notifikasi**, dan hanya admin yang bisa menambah, mengubah, atau menghapusnya.

Ada tiga jenis saluran: Telegram, webhook, dan email. Semuanya menerima kabar yang sama.

## Kalau pengirimannya gagal

Tiap kabar untuk tiap saluran dicatat dulu, baru dikirim lewat queue. Kabar hidup selama isinya masih benar. Jadi:

- Satu saluran yang gagal atau lambat tidak menahan saluran lain, dan saluran yang sudah menerima tidak dikirimi lagi.
- Yang gagal dicoba lagi 1, 5, dan 15 menit kemudian, lalu tiap jam selama isinya masih benar: situsnya masih mati, masalahnya belum beres, atau SSL-nya belum diperbarui. Saluran yang tidak bisa dihubungi seharian tetap dikabari begitu bisa dihubungi lagi.
- Kabar yang isinya sudah tidak benar dibuang tanpa dikirim, misalnya "mati" untuk situs yang sudah nyala lagi, atau masalah yang sudah beres. Kalau masalahnya muncul lagi, itu kabar baru yang dikirim sekali.
- "Nyala lagi" hanya dikirim ke saluran yang terakhir dikabari bahwa situsnya mati, berapa lama pun jaraknya, dan hanya menyebut situs yang saluran itu terakhir dengar mati. Saluran yang tidak pernah mendengar "mati" juga tidak mendengar "nyala lagi", jadi saluran baru hanya menerima yang terjadi setelah ditambahkan. Saluran yang terakhir mendengar "mati" lalu tertinggal satu kali mati dan nyala lagi tetap dikabari "nyala lagi".
- Hanya kabar dari sebelum versi ini, yang tidak menyebut apa yang masih berlangsung, dicoba 4 kali lalu ditandai gagal.
- Saluran yang gagal ditandai **Gagal terkirim** di halaman Status selama masih ada kabar yang menunggu, dengan sejak kapan gagal, kapan dicoba lagi, dan sebab terakhirnya, misalnya "Gagal sejak 24 Des 2026 10.00, dicoba lagi pukul 12.21". Selama gagal, saluran itu dicoba dengan kabar yang paling lama saja, jadi kabar baru tidak membuatnya dicoba tiap menit.
- Begitu ada kabar atau **Kirim tes** yang sampai, semua yang menunggu langsung dikirim, berurutan dari yang paling lama. Mengubah pengaturannya juga membuat yang menunggu langsung dicoba lagi.
- Kalau worker queue mati atau sedang sibuk dengan backup, penjadwal mengirimnya sendiri 2 menit setelah kabar yang paling lama menunggu diserahkan ke queue, juga kalau kabar baru terus berdatangan. Pengiriman ini terpisah dari pemeriksaan situs, jadi saluran yang tidak menjawab tidak menunda pemeriksaan menit berikutnya.
- Kalau Layer8 mati saat sedang mengirim, kabar itu dikirim ulang 10 menit kemudian. Webhook yang menjawab lebih dari 10 detik juga dianggap gagal dan menerima kabar yang sama lagi. Karena itu, sesekali satu kabar sampai dua kali: buang kiriman yang `X-Layer8-Delivery`-nya sudah pernah diterima.
- Saluran yang dijeda tidak menerima apa pun. Begitu dilanjutkan, saluran itu langsung menerima sekali apa yang masih benar, termasuk yang mulai selama dijeda, dan "nyala lagi" untuk situs yang terakhir dikabarkan mati tapi sudah nyala. Yang sudah beres selama dijeda tidak dikirim. Saluran yang dijeda sebelum versi ini tidak menerima apa yang mulai selama jeda itu. Saluran yang dihapus membawa semua catatannya.

Menambah, mengubah, menjeda, melanjutkan, dan menghapus saluran tercatat di **Riwayat** bersama nama yang melakukannya.

Tiap saluran punya **Kirim tes** di menunya, dan form webhook dan email punya tombol yang sama sebelum disimpan. Form Telegram tidak punya, karena tes-nya butuh saluran yang sudah tersimpan. Pesan tes berjudul "Tes dari Layer8", berisi "Ini cuma tes.", dan tidak menyebut item apa pun. Kalau tesnya ditolak, sebabnya muncul di baris saluran itu.

## Pemeliharaan

Saat mengerjakan server, misalnya malam hari, buat pemeliharaan di halaman **Pemeliharaan** supaya peringatannya diam. Pemeliharaan berlaku untuk satu klien, satu project, satu server, atau semuanya, dengan waktu mulai, waktu selesai, dan alasan. Bisa mulai sekarang atau dijadwalkan sampai setahun ke depan, paling lama 30 hari menurut kalender di zona waktu pembuatnya, dan tidak berulang. Satu situs atau satu database tidak bisa dibisukan sendiri: bisukan server, project, atau kliennya.

- Jamnya ditulis dan ditampilkan dalam zona waktu pembacanya, dan halamannya menyebut zona itu. Di zona yang memakai jam musim panas, jam yang tidak ada digeser dan form menyebutkannya, dan jam yang terjadi dua kali memakai yang pertama.
- Selama pemeliharaan, tidak ada peringatan tentang apa pun yang dicakupnya. Pemeliharaan server mencakup yang ikut mati bersamanya: situs yang pengunjungnya lewat server itu, baik karena DNS-nya mengarah ke sana, proxy-nya berjalan di sana, maupun aplikasinya; workload dan database yang berjalan di sana; database yang di-backup dari sana; dan server yang berjalan di atasnya. Yang di luar inventaris, seperti penyimpanan backup, akun penyedia, dan Layer8 sendiri, hanya dibisukan oleh pemeliharaan untuk semuanya.
- Pemeliharaan hanya membisukan yang boleh diubah orang yang bertanggung jawab atasnya, yaitu pembuatnya atau orang yang terakhir mengubahnya. Pemeliharaan admin membisukan semua yang dicakupnya, juga milik klien lain di server yang sama. Pemeliharaan editor tidak membisukan milik klien lain di servernya, dan halaman Pemeliharaan menyebutnya tanpa menyebut namanya. Kalau orang itu dihapus atau aksesnya berkurang, yang dibisukan ikut berkurang: lebih baik satu peringatan kelebihan daripada satu yang tidak sampai ke siapa pun.
- Yang dicakup dihitung saat Layer8 akan mengabari, jadi server yang pindah klien selama pemeliharaan ikut klien barunya. Menghapus server, project, atau klien ikut menghapus pemeliharaannya.
- Masalah yang dibisukan tetap dihitung dan tampil di **Masalah** dan **Beranda**. Yang biasanya dikabarkan diberi tanda "Dibisukan sampai …". Situs yang mati tetap dicatat, dan di riwayat matinya ditandai "Saat pemeliharaan" kalau matinya mulai di dalam pemeliharaan.
- Saluran yang gagal dan kabarnya ditahan pemeliharaan menyebut jam selesainya pemeliharaan sebagai jam coba lagi, misalnya "dicoba lagi pukul 01.14", bukan jadwal coba lagi yang biasa.
- Begitu pemeliharaan selesai, yang masih bermasalah dikabarkan sekali, juga kalau penjadwal sedang mati saat itu dan baru jalan lagi nanti. Yang sudah beres di dalam pemeliharaan tidak disebut, dan masalah yang sudah dikabarkan sebelumnya tidak dikirim lagi. Situs yang dikabarkan mati sebelum pemeliharaan lalu nyala di dalamnya dikabari "nyala lagi" setelah selesai, berapa lama pun pemeliharaannya, juga kalau sempat mati lagi di dalamnya. Pemeliharaan yang bersambung atau bertumpuk dihitung satu, sampai yang terakhir selesai.
- Kabar yang sudah menunggu sebelum pemeliharaan mulai dan menyebut beberapa item tetap dikirim kalau salah satunya tidak dibisukan, dengan semua namanya.
- Pemeliharaan yang sedang berjalan bisa diperpanjang atau diakhiri lebih awal. Yang belum mulai bisa diubah atau dibatalkan.
- Admin boleh membisukan apa saja. Editor boleh membisukan klien, project, dan server yang boleh diubahnya, dan hanya admin yang boleh membisukan semuanya.
- Orang yang hanya melihat sebagian klien melihat pemeliharaan yang membisukan sesuatu yang dilihatnya, di Pemeliharaan dan Beranda: sampai kapan, dan "Server yang dipakai bersama" atau semacamnya sebagai ganti nama, pembuat, dan alasan yang tidak boleh dilihatnya. Alasan hanya dibaca orang yang melihat semua klien dan orang yang bertanggung jawab atas pemeliharaannya.
- Membuat, mengubah, mengakhiri, dan membatalkan pemeliharaan tercatat di **Riwayat** bersama nama yang melakukannya dan jamnya. Alasannya disimpan seperti catatan, tidak masuk ke kalimat riwayat.

## Webhook

Webhook mengirim `POST` berisi JSON ke alamat yang Anda pilih, misalnya n8n, Zapier, atau server sendiri. Alamatnya harus diawali `http://` atau `https://`. Alamat di jaringan lokal boleh, karena hanya admin yang bisa menambah saluran. Pengalihan (status 3xx) tidak diikuti dan dianggap gagal. Jawaban dianggap berhasil kalau statusnya 2xx, dan isi jawabannya tidak dibaca atau disimpan. Alamat yang tidak menjawab dalam 10 detik dianggap gagal.

Alamat dan secret-nya disimpan terenkripsi dengan `APP_KEY`. Halaman Status hanya menampilkan skema, host, dan port-nya, karena path atau query alamat webhook sering berisi kunci.

### Header

| Header | Isi |
| --- | --- |
| `Content-Type` | `application/json` |
| `User-Agent` | `Layer8` |
| `X-Layer8-Event` | `down`, `up`, `certificate`, `problem`, atau `test` dari **Kirim tes** |
| `X-Layer8-Delivery` | Nomor kabar untuk saluran ini, atau `test` dari **Kirim tes**. Sama setiap kali kabar yang sama dicoba lagi, jadi pakai untuk membuang kiriman ganda |
| `X-Layer8-Timestamp` | Waktu kirim, dalam detik sejak 1970 (Unix time) |
| `X-Layer8-Signature` | `sha256=` lalu HMAC-SHA256 dalam hex, hanya kalau ada secret |

### Isi

```json
{
  "version": 1,
  "id": "42",
  "event": "problem",
  "title": "toko.example",
  "reason": "Langganannya habis 10/01/2027, 17 hari lagi.",
  "text": "toko.example\n\nLangganannya habis 10/01/2027, 17 hari lagi.\n\nhttps://layer8.example.com/renewals",
  "items": [
    {
      "subject": "subscription:5",
      "name": "toko.example",
      "detail": "Langganannya habis 10/01/2027, 17 hari lagi.",
      "clients": ["Toko Maju"]
    }
  ],
  "place": null,
  "since": null,
  "until": null,
  "link": "https://layer8.example.com/renewals"
}
```

| Field | Isi |
| --- | --- |
| `version` | Versi bentuk isi ini. Naik hanya kalau ada field yang berubah arti atau dihapus. Field baru bisa muncul tanpa versi baru |
| `id` | Sama dengan `X-Layer8-Delivery` |
| `event` | Sama dengan `X-Layer8-Event` |
| `title` | Yang dikabarkan, misalnya nama subdomain, atau "3 langganan hampir habis" kalau isinya beberapa |
| `reason` | Sebabnya. Kosong kalau isinya beberapa, karena tiap item punya `detail` sendiri |
| `text` | Kabarnya dalam kalimat biasa, siap diteruskan apa adanya |
| `items` | Semua yang dikabarkan. `subject` berbentuk `jenis:id` dan tetap sama untuk item yang sama. `clients` berisi nama klien item itu, kosong kalau tidak ada. `runbook_url` dan `incident_url` ikut dikirim kalau diisi pada item tersebut |
| `place` | Untuk `down`, `up`, dan `certificate`: server tempat semuanya berada, kalau ada |
| `since`, `until` | Untuk `down` dan `up`: kapan mati dan kapan nyala lagi, dalam RFC 3339 UTC |
| `link` | Halaman di Layer8 tempat masalahnya dibereskan |

### Memeriksa tanda tangan

Dengan secret, Layer8 menandatangani waktu kirim, titik, lalu isi apa adanya: `HMAC-SHA256(secret, timestamp + "." + body)`. Periksa dengan isi mentah sebelum di-parse, karena JSON yang di-parse lalu ditulis ulang bisa berbeda satu byte saja. Tolak juga waktu yang terlalu jauh, supaya kiriman lama tidak bisa diulang.

Di Node.js, dengan `headers` dari permintaannya dan `body` berupa isi mentah. Header yang tidak ada ditolak, tanpa error:

```js
const { createHmac, timingSafeEqual } = require('node:crypto');

const timestamp = String(headers['x-layer8-timestamp'] ?? '');
const signature = String(headers['x-layer8-signature'] ?? '');
const expected = 'sha256=' + createHmac('sha256', secret).update(`${timestamp}.${body}`).digest('hex');
const isFresh = Math.abs(Date.now() / 1000 - Number(timestamp)) < 300;
const isGenuine = isFresh && signature.length === expected.length && timingSafeEqual(Buffer.from(signature), Buffer.from(expected));
```

Di Python, dengan `headers` dari permintaannya dan `body` berupa bytes:

```python
import hashlib, hmac, time

timestamp = headers.get("X-Layer8-Timestamp", "")
signature = headers.get("X-Layer8-Signature", "")
expected = "sha256=" + hmac.new(secret.encode(), timestamp.encode() + b"." + body, hashlib.sha256).hexdigest()
is_genuine = timestamp.isdigit() and abs(time.time() - int(timestamp)) < 300 and hmac.compare_digest(expected, signature)
```

Di form webhook, tombol **Buat baru** membuat secret acak. Salin sebelum menyimpan, karena secret tidak ditampilkan lagi. Saat mengubah webhook, kosongkan alamat atau secret untuk memakai yang lama, atau centang **Kirim tanpa tanda tangan** untuk menghapus secret-nya.

## Email

Email dikirim lewat server SMTP yang sama dengan link ganti password, jadi `MAIL_MAILER` dan pengaturan `MAIL_` lainnya harus diisi di `.env` dulu, seperti di [README](../README.md#pengguna-dan-hak-akses). Selama belum diisi, form email menyebut apa yang perlu diisi, dan tidak bisa disimpan.

Satu saluran email boleh berisi sampai 10 alamat. Tiap alamat dicek dan disimpan dalam huruf kecil. Semua kabar yang sedang menunggu dikirim dalam satu email berjudul "Layer8: 3 peringatan". Satu kabar saja memakai judul berisi namanya. Judulnya selalu satu baris, jadi nama yang berisi baris baru tidak bisa menambah header.

Server email yang tidak menjawab dalam 20 detik dianggap gagal. Kalau server menolak, halaman Status menyebut perintah dan kodenya, misalnya `RCPT` dan 550, tanpa mengulang jawaban server.

## Kalender perpanjangan

Siapa pun yang bisa masuk ke Layer8 bisa membuat alamat kalender untuk dirinya sendiri, lewat tombol **Kalender** di halaman **Segera habis**. Alamat itu dibaca Google Calendar, Outlook, Apple Calendar, atau Thunderbird tanpa login:

- Google Calendar: **Setelan**, **Tambahkan kalender**, **Dari URL**.
- Outlook: **Tambah kalender**, **Berlangganan dari web**.
- Apple Calendar: **File**, **Langganan Kalender Baru**.

Isinya acara seharian di tanggal habisnya langganan, domain, dan sertifikat yang masih dipakai, dengan link ke halaman **Segera habis**. Biaya, link perpanjangan, dan login tidak ikut. Tiap item punya ID acara yang tetap, jadi kalau tanggalnya berubah, acaranya pindah dan tidak dobel.

Isinya selalu sesuai apa yang boleh dilihat orang itu saat kalendernya dibaca. Kalau aksesnya dibatasi ke klien tertentu, kalendernya ikut menyempit di pembacaan berikutnya.

Alamatnya hanya ditampilkan sekali, sebagai jawaban saat dibuat, dan tidak pernah lewat session. Layer8 hanya menyimpan hash-nya, jadi alamat yang hilang tidak bisa dilihat lagi, hanya diganti. **Ganti alamat** membuat yang baru dan langsung mematikan yang lama. **Hapus alamat** mematikannya. Admin melihat siapa saja yang punya alamat di dialog yang sama, dan bisa mencabutnya. Alamat orang yang dihapus dari Layer8 ikut mati. Membuat, mengganti, dan mencabut alamat tercatat di **Riwayat** bersama nama yang melakukannya.

Alamat yang salah, yang sudah diganti atau dicabut, dan milik orang yang sudah dihapus dijawab sama persis: `404`. Alamat kalender tidak memakai session atau cookie, dan tiap alamat IP hanya boleh membaca 30 kali per menit.

Alamatnya berbentuk `/calendar.ics?token=…`. Token-nya ada di query, bukan di path, karena log Layer8 mencatat path tiap permintaan tanpa query-nya. Reverse proxy di depan Layer8 biasanya mencatat alamat lengkap di log aksesnya, jadi jaga log itu sama seperti alamatnya.
