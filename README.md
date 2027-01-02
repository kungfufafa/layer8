<h1><img src="public/favicon.svg" width="32" align="center" alt=""> Layer8</h1>

Layer8 mencatat semua infrastruktur Anda di satu tempat: domain, DNS, server, aplikasi, database, langganan, sampai klien pemiliknya. Semuanya saling terhubung, jadi kelihatan sebuah subdomain mengarah ke server mana, dan apa saja yang ikut mati kalau server itu bermasalah.

## Yang bisa dilakukan

- **Beranda:** halaman pertama setelah masuk. Kalimat paling atas merangkum berapa hal yang perlu dibereskan dan di berapa klien. Di bawahnya ada masalah mendesak per jenisnya, kondisi singkat, langganan yang habis setahun ke depan per bulan, peta klien yang menunjukkan bagian mana dari tiap klien yang bermasalah, dan langkah awal atau pelengkap yang belum selesai. Pilih klien atau project untuk melihat semua itu khusus untuknya. Tiap masalah punya tombol ke tempat memperbaikinya, dan sesudah disimpan Anda kembali ke daftarnya.
- **Inventaris:** 24 jenis data yang saling terhubung, dengan pencarian, riwayat perubahan, dan pengembalian data yang terhapus.
- **Impor dan ekspor:** tiap jenis data bisa diunduh sebagai spreadsheet CSV, dan seluruh inventaris sebagai JSON dengan bentuk item yang sama seperti [API](docs/api.md#item). Spreadsheet dan file zona BIND bisa diimpor, sampai 1.000 baris sekali impor. Tautan ditulis dengan nama. Kalau beberapa item bisa memakai nama yang sama, ekspor menambah tempat, jenis, atau kolom lain sampai nama itu hanya menunjuk satu item. Impor menautkan sel hanya jika tepat satu item cocok, dan menolak baris jika tidak. Beberapa tautan dalam satu sel ditulis satu per baris. Tiap baris diperiksa dengan aturan form yang sama, lalu disimpan satu per satu setelah Anda pilih, jadi orang lain tetap bisa bekerja selama impor berjalan. Halaman impor menyarankan urutan jenis data, dan tiap perubahan di riwayat menyebut impor asalnya. Impor tidak menghapus apa pun dan tidak mengubah DNS di penyedia.
- **Topologi:** peta jalur request dari internet sampai ke aplikasi dan database, tersusun sendiri dari data inventaris. Bisa diunduh sebagai PNG, SVG, atau Mermaid.
- **Sinkronisasi:** domain, DNS, server, load balancer, langganan, port forwarding, aturan firewall, dan aplikasi dibaca tiap jam dari [21 penyedia, router, dan panel](#yang-bisa-dihubungkan). DNS-nya bisa diubah langsung dari Layer8. Satu penyedia boleh lebih dari satu akun.
- **Cloudflare:** selain DNS, yang ikut terbaca adalah tunnel, Workers, Pages, R2, D1, KV, dan Queues. Semuanya masuk ke peta: subdomain mana lewat CDN, tunnel mana menuju server dan aplikasi yang mana, dan Worker mana memakai data apa. Tunnel yang putus muncul di Masalah.
- **Server dari dalam:** spesifikasi, aplikasi, database, dan reverse proxy (Nginx, Apache, Caddy, Traefik, atau HAProxy) dibaca lewat SSH.
- **Dari router sampai aplikasi:** port forwarding dibaca dari MikroTik, OPNsense, atau pfSense, jadi jalur dari IP publik ke server di jaringan lokal tersambung sendiri. Aturan firewall-nya ikut tercatat, jadi kelihatan apa saja yang dibolehkan masuk dari internet.
- **Status:** semua subdomain dicek tiap menit, juga server dan database yang bisa dijangkau. Satu di antaranya juga bisa dicek saat itu juga, tanpa menunggu menit berikutnya. Kabar mati, nyala lagi, dan SSL hampir habis dikirim ke Telegram, webhook, atau email, juga domain dan langganan yang hampir habis, backup yang gagal atau terlambat, penyimpanan yang hampir penuh atau tidak bisa dihubungi, tunnel yang terputus seluruhnya atau sebagian, dan akun atau server yang tidak bisa dibaca. Tiap masalah dikabarkan sekali, dan dikabarkan lagi kalau muncul lagi sesudah beres. Saluran yang gagal dicoba lagi tanpa mengulang kabar di saluran lain. Isi pesan Telegram bisa diubah, dan isi webhook-nya ada di [docs/notifikasi.md](docs/notifikasi.md).
- **Data yang mulai basi:** Beranda, Masalah, dan notifikasi memberi tahu kalau Layer8 berhenti memperbarui datanya. Token yang ditolak dan sertifikat atau kunci server yang berganti dikabarkan langsung, sedangkan akun atau server yang tidak menjawab dikabarkan setelah 3 jam.
- **Email:** rute email tiap domain, dari tempat mengatur DNS sampai ke kotak suratnya, dibaca tiap jam dari DNS publik. Kelihatan kalau email mampir dulu di tempat lain, atau SPF, DKIM, dan DMARC-nya bermasalah. Email yang lambat bisa dilacak tertahan di server mana.
- **Rapikan DNS:** semua record tiap domain dijelaskan kegunaannya. Yang bentrok, misalnya sisa email cPanel padahal kotak suratnya sudah di Google Workspace, dan yang sudah tidak dipakai bisa dibereskan sekali klik di penyedia DNS-nya. Setiap perubahan bisa dikembalikan.
- **Backup database dan file:** PostgreSQL, MySQL, dan MariaDB, juga folder, file, dan volume Docker di server, disalin terjadwal ke Google Drive, OneDrive, S3, R2, SFTP, FTP, atau tempat lain yang didukung rclone. Hasilnya dicoba dipulihkan supaya ketahuan kalau rusak. Tiap penyimpanan dicek tiap jam, termasuk sisa ruangnya. Cara menghubungkannya ada di [docs/penyimpanan.md](docs/penyimpanan.md).
- **Tanya AI:** ngobrol dengan AI dari halaman mana saja. Jawabannya dicari di inventaris, atau langsung ke sumbernya: registry domain dan IP, DNS publik, situsnya, dan akun provider serta server yang terhubung. Langkah mencarinya bisa dilihat. AI juga bisa menyiapkan perubahan atau data baru, yang baru disimpan setelah Anda setujui. Admin mengatur API key dan modelnya dari panel yang sama, dengan mengklik nama model di bawah kotak pesan.
- **Evaluasi AI:** Claude, Gemini, atau layanan lain yang cocok dengan OpenAI membaca seluruh inventaris, lalu menunjukkan data yang salah, basi, atau belum terhubung, dan saran untuk susunannya. Usulan perbaikannya baru disimpan setelah Anda menekan **Terapkan**.
- **Masalah dan biaya:** daftar hal yang perlu dibereskan, dikelompokkan per jenis masalah, perpanjangan yang dekat, dan biaya bulanan per proyek. Perpanjangannya bisa dibaca dari kalender sendiri lewat alamat rahasia, seperti di [docs/notifikasi.md](docs/notifikasi.md#kalender-perpanjangan). Yang berisiko ikut ketahuan sendiri: database yang terbuka ke internet, backup di mesin yang sama dengan datanya, dan aplikasi penting yang bergantung pada satu firewall, proxy, atau mesin.
- **API untuk skrip:** skrip, Ansible, dan Terraform membaca inventaris, masalah, topologi, dan perpanjangan lewat `/api/v1` dengan token milik sendiri. Daftar server juga bisa diambil sebagai konfigurasi SSH, dan yang dipantau sebagai target Prometheus. Token hanya bisa membaca dan tidak pernah melihat lebih dari pemiliknya. Caranya ada di [docs/api.md](docs/api.md).
- **Pengguna dan hak akses:** tiap orang jadi admin, editor, atau hanya melihat, dan boleh menyalakan [login dua langkah](#pengguna-dan-hak-akses).

## Yang bisa dihubungkan

| Jenis | Penyedia | Yang dibaca | DNS bisa diubah |
| --- | --- | --- | --- |
| Domain & DNS | Cloudflare | DNS, tunnel, Workers, Pages, R2, D1, KV, Queues | Ya |
| | GoDaddy, Porkbun | Domain, masa berlaku, DNS | Ya |
| | Namecheap | Domain, masa berlaku, DNS | Tidak |
| VPS & cloud | Hostinger | Domain, DNS, server, langganan | Ya |
| | DigitalOcean, Vultr, Linode, Hetzner | DNS, server, load balancer, IP cadangan, harga per bulan | Ya |
| | Contabo | Domain, DNS, server, VIP | Ya |
| | IDCloudHost | Server, load balancer, floating IP | - |
| Hosting & server sendiri | cPanel, WHM | Domain, DNS, rute email | Ya |
| | Proxmox | Node, VM, container, spesifikasinya | - |
| Router | MikroTik, OPNsense, pfSense | IP publik, port forwarding, aturan firewall | - |
| Panel aplikasi | Coolify, Dokploy, Portainer, Kubernetes | Server, aplikasi beserta domainnya, database | - |
| Lewat SSH | Server Linux mana saja | Spesifikasi, reverse proxy, aplikasi, database | - |

Yang perlu diketahui:

- Yang bisa diubah di penyedianya cuma DNS, dan rute email di cPanel dan WHM. Token yang cuma boleh membaca juga cukup, asal DNS-nya tidak perlu diubah dari Layer8.
- DNS di Namecheap cuma dibaca. API-nya hanya bisa mengganti semua record sekaligus, padahal daftarnya tidak lengkap, jadi sebagian bisa hilang.
- Subdomain yang DNS-nya diserahkan ke penyedia lain, misalnya `k8s.example.com` di DigitalOcean sementara `example.com` di Cloudflare, dibaca dan diubah di penyedia yang memegangnya. Hubungkan kedua akunnya supaya semuanya terbaca. Kalau penyedia itu belum dihubungkan, record di bagiannya dibiarkan seperti yang Anda catat, dan tidak bisa diubah dari sini. **Rapikan DNS** cuma mencakup zona domain induknya.
- Satu token WHM berlaku untuk semua akun cPanel di server itu.
- Nama yang dibuat cPanel untuk programnya sendiri, misalnya `autoconfig.api.example.com` atau `cpcalendars.example.com`, tidak dicatat. `www.api.example.com` juga dilewati kalau tujuannya sama dengan `api.example.com`. Yang telanjur tercatat hilang sendiri saat sinkronisasi, kecuali sudah Anda ubah, dan bisa dikembalikan dari **Riwayat**.
- GoDaddy, Porkbun, dan Namecheap memberi tahu apakah sebuah domain diperpanjang otomatis. Langganan yang diperpanjang otomatis baru diperingatkan kalau tanggalnya sudah lewat. Untuk domain di penyedia lain, yang dipakai isian Anda di langganannya.
- Kalau tokennya tidak boleh membaca load balancer, akunnya tetap terbaca dan load balancer yang sudah tercatat dibiarkan. Token DigitalOcean butuh izin baca `load_balancer` dan `reserved_ip`, dan token Linode butuh NodeBalancers dan IPs.
- Aturan firewall yang dicatat cuma yang menentukan permintaan baru dari internet, untuk IPv4 dan IPv6, termasuk aturan floating dan aturan untuk grup antarmuka. Aturan yang dibuat router sendiri dilewati.
- Di OPNsense, aturan firewall terbaca mulai versi 25.1, sedangkan port forwarding dan aturan yang berjadwal mulai versi 26.1.
- Rentang port yang panjang di router, lebih dari 20 port, tidak dicatat satu per satu. Jumlah aturan yang dilewati ditulis di akunnya.
- Database dilaporkan terbuka ke internet kalau router, server, atau panelnya membuka port-nya untuk siapa saja. Untuk server dan panel, Layer8 lebih dulu mencoba tersambung ke port itu, jadi yang ditahan firewall penyedia tidak ikut dilaporkan. Firewall di servernya cuma terbaca kalau penggunanya root atau boleh `sudo` tanpa password.
- Portainer cuma mencatat container yang port-nya dibuka, dan Kubernetes cuma aplikasi yang punya Service.
- Kalau servernya juga dihubungkan lewat SSH, hasil SSH yang dipakai untuk reverse proxy, situs, dan database. Panel melengkapi sisanya.
- Router dan panel harus bisa dijangkau dari Layer8 lewat HTTPS. Sertifikat buatan sendiri boleh, setelah sidik jarinya Anda cocokkan sekali.

## Yang dibutuhkan

- [Rust](https://rustup.rs) 1.99 atau lebih baru
- [Node.js](https://nodejs.org) 24
- Salah satu database: PostgreSQL 17 ke atas, MySQL 8.4 ke atas, MariaDB 11.8 ke atas, atau SQLite yang tidak perlu dipasang
- `ssh`, untuk membaca server dan mem-backup database dan file-nya
- [rclone](https://rclone.org/install/), untuk backup, untuk memulihkan backup yang terenkripsi, dan untuk halaman **Penyimpanan**. Kalau belum ada, admin bisa memasangnya dari halaman **Penyimpanan**, atau dengan `rclone:install`. Untuk rclone yang tidak ada di `PATH`, isi `RCLONE_PATH`. File yang diunggah ke penyimpanan paling besar 1 GB, kecuali diubah dengan `STORAGE_UPLOAD_LIMIT_MB`.

## Memasang di komputer sendiri

```shell
git clone https://github.com/kungfufafa/layer8.git
cd layer8
npm install
cargo run -- key:generate
```

Perintah terakhir membuat file `.env`. Pilih database lewat `DATABASE_URL` di dalamnya:

| Database | `DATABASE_URL` | Buat dulu database-nya |
| --- | --- | --- |
| PostgreSQL | `postgres://postgres@127.0.0.1/layer8` | `createdb layer8` |
| MySQL | `mysql://root@127.0.0.1/layer8` | `mysql -u root -e "CREATE DATABASE layer8"` |
| MariaDB | `mariadb://root@127.0.0.1/layer8` | `mariadb -u root -e "CREATE DATABASE layer8"` |
| SQLite | `sqlite://storage/app/layer8.sqlite?mode=rwc` | Tidak perlu, file-nya dibuat sendiri |

Password ditulis setelah nama pengguna, misalnya `mysql://layer8:password@127.0.0.1/layer8`. SQLite paling gampang dipasang dan cukup untuk satu server. Pilih dari awal, karena isi database tidak ikut pindah kalau alamatnya diganti.

Lalu siapkan tabel dan data master. Seeder tidak membuat akun:

```shell
cargo run -- migrate
cargo run -- db:seed
```

Setelah itu, jalankan semuanya dengan satu perintah dan buka http://localhost:8000:

```shell
npm run dev
```

Kunjungan pertama membuka halaman penyiapan. Buat akun pertama di sana. Setelah akun itu ada, halaman penyiapan tidak bisa dibuka lagi, dan masuk memakai email serta password tadi.

Sesudah itu Layer8 memandu Anda sekali, satu pertanyaan per layar. Pertama, pilih di mana domain atau server Anda: hubungkan akun penyedia, router, atau panel, hubungkan server lewat SSH, catat sendiri, atau impor dari spreadsheet. Menghubungkan akun paling cepat, karena domain, DNS, server, dan langganannya terisi sendiri. Kedua, periksa apa yang ditemukan. Isi akun penyedia baru dicatat setelah Anda bilang benar, atau pada sinkronisasi berikutnya kalau Anda tinggalkan, dan akun yang salah bisa diputuskan sebelum itu tanpa bekas. Ketiga, pilih ke mana Layer8 mengabari kalau ada masalah: Telegram, email, atau webhook, lalu kirim pesan tes. Panduan ini bisa ditinggalkan dan dilanjutkan lewat tombol **Kembali ke panduan**, atau dilewati. Yang belum selesai diingatkan di **Beranda**, juga yang boleh dilewati: isi server lewat SSH, backup, dan AI. Semua token dan kuncinya diisi di Layer8, bukan di `.env`. Formulirnya juga bisa dibuka kapan saja lewat **Cari** (⌘K atau Ctrl+K), misalnya dengan mengetik "hubungkan".

## Pengguna dan hak akses

Admin menambah orang, mengganti perannya, dan menghapusnya di halaman **Pengguna**. Saat pertama masuk, orang itu diajak mengganti password dari admin, lalu diberi tahu apa yang boleh dan tidak boleh dilakukannya. Akun pertama selalu admin, dan Layer8 selalu menyisakan setidaknya satu. Kalau Layer8 Anda sudah punya beberapa akun sebelum ada peran, semuanya menjadi admin.

| Peran | Yang boleh |
| --- | --- |
| Admin | Semuanya, termasuk akun dan server yang terhubung, backup, notifikasi, pengaturan, dan mengubah DNS di penyedianya |
| Editor | Mengubah inventaris, menyinkronkan, menerapkan perbedaan, monitor, dan evaluasi AI. Tidak bisa mengubah apa pun di luar Layer8 |
| Hanya melihat | Membuka semua halaman kecuali **Pengguna**, dan ngobrol dengan AI yang juga cuma bisa melihat |

Login dua langkah dinyalakan masing-masing orang lewat menu akunnya, di **Password dan login dua langkah**. Pindai QR code-nya dengan aplikasi authenticator, lalu simpan 8 kode cadangannya. Begitu menyala, perangkat lain harus masuk lagi.

Kalau HP dan kode cadangannya hilang, atau `APP_KEY` berganti, admin bisa mematikannya di halaman **Pengguna**. Kalau tidak ada admin yang bisa masuk, jalankan `cargo run -- user:reset-two-factor`, atau `./layer8 user:reset-two-factor` di server.

Kalau ada yang lupa password, admin memilih **Buat link ganti password** di menu orang itu di halaman **Pengguna**. Link-nya hanya muncul sekali, berlaku 30 menit, dan hanya bisa dipakai sekali. Kalau admin sendiri yang tidak bisa masuk, jalankan `cargo run -- user:reset-password nama@example.com`, atau `./layer8 user:reset-password nama@example.com` di server, lalu buka link yang ditampilkan.

Link itu juga dikirim lewat email kalau server SMTP diisi di `.env`. Nyalakan ulang Layer8 sesudahnya:

```ini
MAIL_MAILER=smtp
MAIL_HOST=smtp.example.com
MAIL_PORT=587
MAIL_USERNAME=layer8@example.com
MAIL_PASSWORD=password-smtp
MAIL_ENCRYPTION=starttls
MAIL_FROM_ADDRESS=layer8@example.com
```

`MAIL_ENCRYPTION` boleh `starttls`, `tls` (biasanya port 465), atau `none`.

## Memasang di server

Sinkronisasi, backup, dan pemantauan hanya jalan selama Layer8 menyala, jadi pasang di server yang menyala terus. Ada dua cara: Docker, yang paling cepat, atau systemd langsung di servernya.

Apa pun caranya, Layer8 menjalankan empat proses terus-menerus:

| Proses | Tugasnya |
| --- | --- |
| Web | Halaman web, di port 8000 |
| Queue | Backup, evaluasi AI, dan pekerjaan lain di belakang layar |
| Salinan | Salinan file dari satu penyimpanan ke penyimpanan lain, di queue `copies` sendiri, supaya salinan besar tidak menahan backup |
| Scheduler | Pengecekan tiap menit, sinkronisasi, serta jadwal backup dan evaluasi |

Keempatnya saling mengawasi. Yang berhenti lebih dari 5 menit dikabarkan oleh yang masih jalan, di Beranda, Masalah, dan Telegram. Kalau servernya sendiri mati, tidak ada lagi yang bisa mengabari, jadi pantau juga `https://layer8.example.com/up` dari luar, misalnya dengan UptimeRobot.

Untuk memeriksa pemasangannya, jalankan `./layer8 doctor`, atau `docker compose exec web layer8 doctor`. Perintah ini memeriksa database, `ssh`, rclone, folder `storage`, keempat proses, dan pekerjaan yang gagal, tanpa memasang atau mengubah apa pun. Kalau ada yang gagal, kode keluarnya 1. Tambahkan `--json` untuk membacanya dari skrip.

### Dengan Docker

Butuh Docker dengan Compose di server amd64. Image-nya sudah berisi rclone, `ssh`, dan program dump untuk PostgreSQL, MySQL, dan MariaDB, jadi tidak ada lagi yang perlu dipasang. Isi `.env` dengan kunci, alamat, dan password database:

```shell
git clone https://github.com/kungfufafa/layer8.git
cd layer8
(set -o noclobber; cat > .env <<ENV
APP_KEY=base64:$(openssl rand -base64 32)
APP_URL=https://layer8.example.com
DB_PASSWORD=$(openssl rand -hex 24)
ENV
)
docker compose up -d --build
```

`.env` yang sudah ada tidak ditimpa, supaya `APP_KEY` yang lama tidak hilang. Kalau memilih `DB_PASSWORD` sendiri, pakai huruf dan angka saja, karena password itu menjadi bagian dari alamat database.

Membangun image pertama kali butuh beberapa menit. Setelah itu PostgreSQL menyala, tabel dan data master disiapkan, lalu web, queue, salinan (`copies`), dan scheduler berjalan. Kalau `APP_KEY`, `APP_URL`, atau `DB_PASSWORD` kosong, Compose berhenti dan menyebut mana yang belum diisi.

Layer8 lalu terbuka di `http://127.0.0.1:8000`, hanya dari server itu sendiri, dan kunjungan pertama membuka halaman penyiapan. Taruh proxy HTTPS di depannya, seperti di [bawah](#https). Kalau proxy-nya di mesin lain, tambahkan `LAYER8_ADDRESS=0.0.0.0:8000` di `.env`. Untuk OneDrive di satu organisasi saja, tambahkan juga `MICROSOFT_TENANT` dengan tenant ID-nya, seperti di [docs/penyimpanan.md](docs/penyimpanan.md).

- Isi database ada di volume `layer8_database`, dan folder `storage` Layer8 di volume `layer8_storage`. Keduanya tetap ada setelah `docker compose down`, kecuali ditambah `-v`.
- Jangan mengganti `DB_PASSWORD` setelah dijalankan pertama kali. PostgreSQL hanya memakainya saat membuat database-nya.
- Lihat log dengan `docker compose logs -f`, dan jalankan perintah Layer8 dengan `docker compose exec web layer8`, misalnya `docker compose exec web layer8 user:reset-two-factor`.

### Dengan systemd

Butuh salah satu database, `ssh`, dan rclone dari [Yang dibutuhkan](#yang-dibutuhkan). Bangun Layer8, lalu salin ke `/opt/layer8` bersama folder yang dibacanya saat berjalan:

```shell
npm ci && npm run build
cargo build --release

sudo useradd --system --home-dir /var/lib/layer8 --shell /usr/sbin/nologin layer8
sudo install -D -m 755 target/release/layer8 /opt/layer8/layer8
sudo cp -r public lang /opt/layer8/
sudo install -d /opt/layer8/resources && sudo cp -r resources/views /opt/layer8/resources/
sudo install -d -o layer8 -g layer8 -m 750 /opt/layer8/storage /opt/layer8/storage/app /opt/layer8/storage/logs
[ -e /opt/layer8/.env ] || sudo install -o root -g layer8 -m 640 deploy/systemd/layer8.env.example /opt/layer8/.env
```

Sudah pernah memasang Layer8 di folder lain? Hentikan dulu, lalu pakai `.env` dan folder `storage` yang lama di `/opt/layer8`, jangan contohnya. `key:generate` di bawah tidak mengganti kunci yang sudah ada.

Ubah `APP_URL` dan `DATABASE_URL` di `/opt/layer8/.env`, lalu buat kuncinya dan pasang keempat unit-nya:

```shell
(cd /opt/layer8 && sudo ./layer8 key:generate)
sudo chown root:layer8 /opt/layer8/.env && sudo chmod 640 /opt/layer8/.env
sudo cp deploy/systemd/*.service /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now layer8-web layer8-queue layer8-copies layer8-scheduler
```

`layer8-web` menyiapkan tabel setiap kali dinyalakan, sebelum mulai melayani. Data master hanya diisi selama belum ada akun, jadi yang Anda ubah atau hapus tidak kembali lagi. Keempat unit berjalan sebagai pengguna `layer8` dan hanya boleh menulis ke `/opt/layer8/storage`. Lihat log dengan `journalctl -u layer8-web -f`, dan jalankan perintah Layer8 dari `/opt/layer8` dengan `sudo -u layer8 ./layer8`.

### HTTPS

Layer8 sendiri tidak mengurus HTTPS. Taruh Nginx, Caddy, atau cloudflared di depannya, di server yang sama atau di jaringan privatnya. Caddy dan cloudflared langsung cocok. Di Nginx, teruskan alamat aslinya, supaya sesudah menyimpan Anda kembali ke halaman yang tadi:

```nginx
location / {
    proxy_pass http://127.0.0.1:8000;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto https;
}
```

### Pengaturan lain

Semuanya boleh dibiarkan kosong. Dengan Docker, isi di `.env` lalu jalankan `docker compose up -d`. Dengan systemd, isi di `/opt/layer8/.env` lalu nyalakan ulang keempat unit-nya.

| Variabel | Gunanya | Kalau kosong |
| --- | --- | --- |
| `CORS_ALLOWED_ORIGINS` | Situs lain yang boleh membaca API di `/api/v1` dari browser, dipisah koma dan ditulis persis, seperti `https://app.example.com,https://tools.example.com`. `*` ditolak dan Layer8 tidak mau menyala. Halaman Layer8 sendiri tidak pernah bisa dibaca situs lain | Tidak ada situs lain yang boleh |
| `LOG_CHANNEL` | `stdout` menulis log ke stdout, terpisah dari pesan proses untuk orang, seperti tugas yang dijalankan scheduler, yang tetap di stderr. Bersama `LOG_FORMAT=json`, stdout hanya berisi baris JSON | `stderr`, bercampur dengan pesan proses |
| `LOG_FORMAT` | `json` menulis log web, queue, scheduler, dan setiap perintah sebagai satu objek JSON per baris, untuk pengumpul log seperti Loki atau Elasticsearch. Pakai bersama `LOG_CHANNEL=stdout`. Token, password, dan isi permintaan tidak ikut ditulis, di bentuk apa pun | `text`, satu baris yang mudah dibaca |
| `METRICS_TOKEN` | Membuka `/metrics` untuk Prometheus, yang mengirimnya sebagai `Authorization: Bearer`. Buat dengan `openssl rand -hex 32`. Isinya angka tentang Layer8 sendiri, tanpa nama klien atau item: masalah per tingkat, cadangan yang berjalan dan hasil cadangan terakhir tiap rencana, umur cadangan berhasil yang paling lama, penyimpanan per keadaan, job yang menunggu dan yang gagal, proses yang berhenti dan tanda hidup terakhirnya, dan jawaban web per kelas status selain `/up` | `/metrics` menjawab 404 |
| `SERVER_SHUTDOWN_TIMEOUT` | Detik yang diberikan ke permintaan dan unduhan yang masih berjalan saat web dihentikan. Yang belum selesai lalu diputus. Biarkan di bawah 30, karena Compose dan unit systemd hanya menunggu 30 detik | 20 |

Prometheus membaca `/metrics` seperti ini, dengan token yang sama di berkas `credentials_file`. Jumlah masalah dihitung ulang paling sering sekali semenit.

```yaml
scrape_configs:
    - job_name: layer8
      scheme: https
      static_configs:
          - targets: [layer8.example.com]
      authorization:
          credentials_file: /etc/prometheus/layer8-token
```

Untuk peringatan proses yang mati, pakai `layer8_process_stopped == 1`. Scheduler, worker, copier (proses salinan), dan web selalu punya deret ini, juga yang belum pernah menyala, dan isinya 1 saat halaman Masalah menyebut proses itu berhenti. Copier baru dihitung berhenti setelah pernah menyala sekali, supaya pembaruan tidak langsung melaporkan proses yang belum sempat dipasang. `layer8_process_last_beat_age_seconds` tidak punya deret untuk proses yang belum pernah memberi tanda hidup, jadi peringatan atas umurnya tidak akan berbunyi untuk proses itu.

### Memperbarui

Cadangkan database dulu, seperti di [bawah](#yang-perlu-disimpan). Tabel disiapkan sendiri sebelum versi baru melayani.

Dengan Docker:

```shell
git pull
docker compose up -d --build
```

Dengan systemd, bangun lagi seperti saat memasang, lalu ganti berkasnya dan nyalakan ulang semuanya dalam satu perintah, supaya web menyiapkan tabel lebih dulu:

```shell
sudo install -m 755 target/release/layer8 /opt/layer8/layer8
sudo rm -rf /opt/layer8/public /opt/layer8/lang /opt/layer8/resources/views
sudo cp -r public lang /opt/layer8/ && sudo cp -r resources/views /opt/layer8/resources/
sudo systemctl restart layer8-web layer8-queue layer8-copies layer8-scheduler
```

Versi yang membawa salinan antar-penyimpanan menambah unit `layer8-copies`. Pasang sekali, sesudah perintah di atas:

```shell
sudo cp deploy/systemd/layer8-copies.service /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now layer8-copies
```

Selama unit itu belum jalan, salinan menunggu, dan halaman penyimpanannya menyebut sebabnya. Docker Compose menyalakan proses `copies` sendiri.

Saat dihentikan, web tidak menerima permintaan baru dan menyelesaikan yang sedang berjalan, scheduler tidak memulai tugas baru, dan queue tidak mengambil pekerjaan baru. Backup yang sedang berjalan diberi waktu 10 menit untuk selesai. Salinan yang sedang berjalan dihentikan setelah 30 detik, lalu berlanjut sendiri dari file yang belum sampai begitu prosesnya menyala lagi. Yang lebih lama dihentikan dan tercatat gagal begitu queue menyala lagi, lalu jalan lagi di jadwal berikutnya. `db:backup` yang dihentikan dengan Ctrl+C, SIGTERM, atau karena sesi SSH-nya tertutup langsung tercatat gagal, kecuali saat menyalin ke penyimpanan kedua: backup-nya tetap berhasil dan queue mencoba salinannya lagi.

Pembaruan bisa mengubah cara kerja backup. Yang perlu diketahui ada di [docs/penyimpanan.md](docs/penyimpanan.md#pembaruan-dari-versi-sebelumnya), misalnya bahwa penghapusan otomatis kini selalu menyisakan tiga backup terbaru yang berhasil.

### Yang perlu disimpan

Tiga hal ini cukup untuk menghidupkan Layer8 lagi di server lain. Simpan salinannya di luar server Layer8, karena pengaturan backup Layer8 sendiri ikut terkunci di dalamnya.

| Yang disimpan | Kenapa | Cara menyalin |
| --- | --- | --- |
| `APP_KEY` | Semua token, kunci SSH, pengaturan rclone, dan login dua langkah dienkripsi dengannya | Salin dari `.env` ke password manager, juga setiap kali diganti |
| Database | Seluruh inventaris, akun, riwayat, dan pengaturan | Jadwalkan di halaman Backup, bagian Layer8, atau salin sendiri. Docker: `docker compose exec -T db pg_dump -U layer8 -Fc layer8 > layer8.dump`. systemd: `pg_dump -Fc`, `mysqldump`, atau `mariadb-dump` sesuai database-nya, atau salin berkas SQLite-nya saat Layer8 berhenti |
| Folder `storage` | Berkas yang ditulis Layer8 sendiri | Docker: `docker run --rm -v layer8_storage:/data -v "$PWD":/out debian:trixie-slim tar czf /out/storage.tgz -C /data .`. systemd: salin `/opt/layer8/storage` |

> [!IMPORTANT]
> Tanpa `APP_KEY` yang lama, database yang dipulihkan tetap terbaca, tetapi semua token dan kunci di dalamnya harus diisi ulang, dan login dua langkah harus dimatikan dengan `layer8 user:reset-two-factor`.

`APP_KEY` bisa diganti tanpa kehilangan apa pun dengan memindahkan kunci lama ke `APP_PREVIOUS_KEYS` dulu. Langkahnya ada di [docs/pemulihan.md](docs/pemulihan.md#mengganti-app_key).

### Kalau terjadi bencana

Pasang Layer8 di server baru dengan cara yang sama, tetapi pakai `APP_KEY` yang lama, jangan membuat yang baru. Pulihkan database dan folder `storage` sebelum web, queue, dan scheduler menyala.

Dengan Docker, nyalakan database-nya saja, pulihkan, lalu nyalakan sisanya:

```shell
docker compose create
docker compose up -d --wait db
docker compose exec -T db pg_restore -U layer8 -d layer8 --clean --if-exists --no-owner < layer8.dump
docker run --rm -v layer8_storage:/data -v "$PWD":/in debian:trixie-slim tar xzf /in/storage.tgz -C /data
docker compose up -d
```

Dengan systemd, pulihkan database ke `DATABASE_URL` yang baru dan salin `storage` ke `/opt/layer8/storage` milik pengguna `layer8`, baru nyalakan keempat unit-nya.

Sesudah menyala, Layer8 menyesuaikan tabelnya kalau versinya lebih baru dari cadangannya, dan sinkronisasi berikutnya mengejar yang berubah selama Layer8 mati. Cara memulihkan database yang di-backup Layer8 ada di [docs/pemulihan.md](docs/pemulihan.md).

## Mengembangkan

| Perintah | Gunanya |
| --- | --- |
| `cargo test` | Menjalankan semua tes, di database terpisah. Tambahkan `DATABASE_URL=sqlite::memory:` di depannya untuk memakai SQLite |
| `cargo clippy --all-targets` | Memeriksa kode Rust |
| `cargo fmt` | Merapikan kode Rust |
| `npm run types:check` | Memeriksa tipe TypeScript |
| `npm run check:fix` | Memeriksa dan merapikan kode frontend |
| `npm test` | Menjalankan tes frontend dengan Vitest. Berkasnya `*.test.ts` atau `*.test.tsx`, di sebelah kode yang dites |

Layer8 dibuat dengan [Laravel for Rust](https://laravel.com/rust/docs), [Inertia](https://inertiajs.com), React, dan Tailwind CSS. Susunan folder dan aturan penulisan kodenya ada di [AGENTS.md](AGENTS.md).

## Lisensi

Kerangka awalnya dari Laravel, dengan [lisensi MIT](LICENSE.md). Ukuran dan warna tampilannya dari `twenty-ui`, juga dengan [lisensi MIT](licenses/twenty-ui.txt).
