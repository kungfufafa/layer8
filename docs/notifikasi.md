# Notifikasi

Layer8 mengabari saat ada yang mati, nyala lagi, atau SSL-nya hampir habis, juga saat langganan hampir habis, backup gagal atau terlambat, penyimpanan hampir penuh atau tidak bisa dihubungi, tunnel terputus, akun atau server tidak bisa dibaca, atau Layer8 sendiri berhenti. Semuanya diatur di halaman **Status**, bagian **Notifikasi**, dan hanya admin yang bisa menambah, mengubah, atau menghapusnya.

Ada tiga jenis saluran: Telegram, webhook, dan email. Semuanya menerima kabar yang sama.

## Kalau pengirimannya gagal

Tiap kabar untuk tiap saluran dicatat dulu, baru dikirim lewat queue. Jadi:

- Satu saluran yang gagal atau lambat tidak menahan saluran lain, dan saluran yang sudah menerima tidak dikirimi lagi.
- Yang gagal dicoba lagi 1, 5, dan 15 menit kemudian. Sesudah 4 kali gagal, kabar itu dianggap gagal terkirim.
- Saluran yang gagal ditandai **Gagal terkirim** di halaman Status, dengan sebab dan waktunya. Tandanya hilang begitu ada kabar yang sampai lagi.
- Kalau worker queue mati atau sedang sibuk dengan backup, penjadwal mengirimnya sendiri setelah 2 menit.
- Kalau Layer8 mati saat sedang mengirim, kabar itu dikirim ulang 10 menit kemudian. Karena itu, sesekali satu kabar bisa sampai dua kali. Webhook bisa mengenalinya dari `X-Layer8-Delivery` yang sama. Kalau yang terputus itu percobaan keempat, kabarnya ditandai gagal dan tidak dikirim ulang.
- Saluran yang dijeda tidak menerima apa pun, termasuk yang sedang menunggu dicoba lagi.

Tiap saluran punya **Kirim tes** di menunya, dan form webhook dan email punya tombol yang sama sebelum disimpan.

## Webhook

Webhook mengirim `POST` berisi JSON ke alamat yang Anda pilih, misalnya n8n, Zapier, atau server sendiri. Alamatnya harus diawali `http://` atau `https://`. Alamat di jaringan lokal boleh, karena hanya admin yang bisa menambah saluran. Pengalihan (status 3xx) tidak diikuti dan dianggap gagal. Jawaban dianggap berhasil kalau statusnya 2xx, dan isi jawabannya tidak dibaca atau disimpan. Alamat yang tidak menjawab dalam 10 detik dianggap gagal.

Alamat dan secret-nya disimpan terenkripsi dengan `APP_KEY`. Halaman Status hanya menampilkan skema, host, dan port-nya, karena path atau query alamat webhook sering berisi kunci.

### Header

| Header | Isi |
| --- | --- |
| `Content-Type` | `application/json` |
| `User-Agent` | `Layer8` |
| `X-Layer8-Event` | `down`, `up`, `certificate`, `problem`, atau `test` dari **Kirim tes** |
| `X-Layer8-Delivery` | Nomor kabar untuk saluran ini. Sama setiap kali kabar yang sama dicoba lagi |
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
| `items` | Semua yang dikabarkan. `subject` berbentuk `jenis:id` dan tetap sama untuk item yang sama. `clients` berisi nama klien item itu, kosong kalau tidak ada |
| `place` | Untuk `down`, `up`, dan `certificate`: server tempat semuanya berada, kalau ada |
| `since`, `until` | Untuk `down` dan `up`: kapan mati dan kapan nyala lagi, dalam RFC 3339 UTC |
| `link` | Halaman di Layer8 tempat masalahnya dibereskan |

### Memeriksa tanda tangan

Dengan secret, Layer8 menandatangani waktu kirim, titik, lalu isi apa adanya: `HMAC-SHA256(secret, timestamp + "." + body)`. Periksa dengan isi mentah sebelum di-parse, karena JSON yang di-parse lalu ditulis ulang bisa berbeda satu byte saja. Tolak juga waktu yang terlalu jauh, supaya kiriman lama tidak bisa diulang.

Di Node.js, dengan `timestamp` dan `signature` dari header dan `body` berupa isi mentah:

```js
const { createHmac, timingSafeEqual } = require('node:crypto');

const expected = 'sha256=' + createHmac('sha256', secret).update(`${timestamp}.${body}`).digest('hex');
const isFresh = Math.abs(Date.now() / 1000 - Number(timestamp)) < 300;
const isGenuine = isFresh && signature.length === expected.length && timingSafeEqual(Buffer.from(signature), Buffer.from(expected));
```

Di Python, dengan `body` berupa bytes:

```python
import hashlib, hmac, time

expected = "sha256=" + hmac.new(secret.encode(), timestamp.encode() + b"." + body, hashlib.sha256).hexdigest()
is_genuine = abs(time.time() - int(timestamp)) < 300 and hmac.compare_digest(expected, signature)
```

Di form webhook, tombol **Buat baru** membuat secret acak. Salin sebelum menyimpan, karena secret tidak ditampilkan lagi. Saat mengubah webhook, kosongkan alamat atau secret untuk memakai yang lama, atau centang **Kirim tanpa tanda tangan** untuk menghapus secret-nya.

## Email

Email dikirim lewat server SMTP yang sama dengan link ganti password, jadi `MAIL_MAILER` dan pengaturan `MAIL_` lainnya harus diisi di `.env` dulu, seperti di [README](../README.md#pengguna-dan-hak-akses). Selama belum diisi, form email menyebut apa yang perlu diisi, dan tidak bisa disimpan.

Satu saluran email boleh berisi sampai 10 alamat. Tiap alamat dicek dan disimpan dalam huruf kecil. Beberapa kabar yang muncul bersamaan dikirim dalam satu email berjudul "Layer8: 3 peringatan". Satu kabar saja memakai judul berisi namanya. Judulnya selalu satu baris, jadi nama yang berisi baris baru tidak bisa menambah header.

Server email yang tidak menjawab dalam 20 detik dianggap gagal. Kalau server menolak, halaman Status menyebut perintah dan kodenya, misalnya `RCPT` dan 550, tanpa mengulang jawaban server.

## Kalender perpanjangan

Siapa pun yang bisa masuk ke Layer8 bisa membuat alamat kalender untuk dirinya sendiri, lewat tombol **Kalender** di halaman **Segera habis**. Alamat itu dibaca Google Calendar, Outlook, Apple Calendar, atau Thunderbird tanpa login:

- Google Calendar: **Setelan**, **Tambahkan kalender**, **Dari URL**.
- Outlook: **Tambah kalender**, **Berlangganan dari web**.
- Apple Calendar: **File**, **Langganan Kalender Baru**.

Isinya acara seharian di tanggal habisnya langganan, domain, dan sertifikat yang masih dipakai, dengan link ke halaman **Segera habis**. Biaya, link perpanjangan, dan login tidak ikut. Tiap item punya ID acara yang tetap, jadi kalau tanggalnya berubah, acaranya pindah dan tidak dobel.

Isinya selalu sesuai apa yang boleh dilihat orang itu saat kalendernya dibaca. Kalau aksesnya dibatasi ke klien tertentu, kalendernya ikut menyempit di pembacaan berikutnya.

Alamatnya hanya ditampilkan sekali. Layer8 hanya menyimpan hash-nya, jadi alamat yang hilang tidak bisa dilihat lagi, hanya diganti. **Ganti alamat** membuat yang baru dan langsung mematikan yang lama. **Hapus alamat** mematikannya. Admin melihat siapa saja yang punya alamat di dialog yang sama, dan bisa mencabutnya. Alamat orang yang dihapus dari Layer8 ikut mati.

Alamat yang salah, yang sudah diganti atau dicabut, dan milik orang yang sudah dihapus dijawab sama persis: `404`. Alamat kalender tidak memakai session atau cookie, dan tiap alamat IP hanya boleh membaca 30 kali per menit.

Alamatnya berbentuk `/calendar.ics?token=…`. Token-nya ada di query, bukan di path, karena log Layer8 mencatat path tiap permintaan tanpa query-nya. Reverse proxy di depan Layer8 biasanya mencatat alamat lengkap di log aksesnya, jadi jaga log itu sama seperti alamatnya.
