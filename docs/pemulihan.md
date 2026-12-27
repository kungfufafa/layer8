# Memulihkan Layer8

Layer8 bisa mem-backup database-nya sendiri ke salah satu penyimpanan di halaman Backup, terjadwal atau kapan saja. Halaman ini menjelaskan apa yang perlu disimpan di tempat lain, cara mem-backup, cara memulihkan di server baru, cara berlatih memulihkan, dan cara mengganti `APP_KEY`.

Perintah di bawah ditulis `layer8 <perintah>`. Sesuaikan dengan cara Layer8 dipasang:

| Dipasang dengan | Jalankan sebagai |
| --- | --- |
| Docker | `docker compose exec web layer8 <perintah>` |
| systemd | `cd /opt/layer8 && sudo -u layer8 ./layer8 <perintah>` |
| Kode sumber | `cargo run -- <perintah>` |

Selama web berhenti, `docker compose exec web` tidak bisa dipakai. Ganti dengan `docker compose run --rm --no-deps web`.

Untuk menghentikan dan menyalakan Layer8:

| | Docker | systemd |
| --- | --- | --- |
| Hentikan | `docker compose stop web queue copies scheduler` | `sudo systemctl stop layer8-web layer8-queue layer8-copies layer8-scheduler` |
| Nyalakan | `docker compose up -d` | `sudo systemctl start layer8-web layer8-queue layer8-copies layer8-scheduler` |
| Nyalakan ulang | `docker compose up -d` | `sudo systemctl restart layer8-web layer8-queue layer8-copies layer8-scheduler` |

Saat menyala, web lebih dulu menambahkan tabel Layer8 yang lebih baru kalau ada. Dengan Docker, `docker compose stop` membiarkan database tetap jalan.

## Yang perlu disimpan di tempat lain

Backup database tidak berisi `APP_KEY`. Tanpa kunci itu, akun dan inventaris tetap kembali, tetapi token, kunci SSH, pengaturan rclone, dan login dua langkah di dalamnya tidak bisa dibuka lagi. Simpan ini di luar server Layer8, misalnya di password manager:

- **`APP_KEY`** dari `.env`.
- **Login ke penyimpanannya**, misalnya akun Google Drive atau kunci R2. Pengaturan penyimpanan di Layer8 ikut terkunci di dalam backup, jadi di server baru Anda mengambil backup-nya sendiri. Kalau backup Layer8 juga disalin ke penyimpanan kedua, simpan login keduanya. Untuk backup Layer8 yang terenkripsi tidak ada kunci lain yang perlu disimpan: kunci tiap backup Layer8 ada di sebelahnya, terenkripsi dengan `APP_KEY`.
- **Kunci enkripsi backup database server**, kalau ada penyimpanan yang mengenkripsinya. Kunci itu hanya ada di database Layer8, jadi backup itu terbuka lagi setelah Layer8 dipulihkan dari backup-nya sendiri. Tanpa backup Layer8, hanya kunci yang disimpan dari **Tampilkan kunci** yang bisa membukanya. Lihat [penyimpanan.md](penyimpanan.md#enkripsi).
- **Client ID dan client secret Google**, kalau penyimpanannya Google Drive dengan mode **Hanya backup**. Di mode itu Google hanya memperlihatkan file yang dibuat lewat client ID yang sama, jadi Layer8 atau rclone di server baru hanya melihat backup lama kalau memakai client ID server yang hilang. Lewat drive.google.com, backup-nya tetap bisa diunduh.
- **Sidik jari `APP_KEY`**, 12 huruf dan angka yang tampil di bagian Layer8 halaman Backup. Setiap nama backup Layer8 memuat sidik jari `APP_KEY` yang membukanya, jadi kalau `APP_KEY` pernah diganti, Anda tahu yang mana untuk backup mana. Sidik jari itu tidak bisa dipakai untuk menebak kuncinya.

## Mem-backup

Di halaman Backup, bagian Layer8, pilih **Atur jadwal**: penyimpanan, seberapa sering, jam berapa, berapa hari backup disimpan, dan kalau mau, penyimpanan kedua di **Salinan kedua di**. Jamnya menurut zona waktu browser saat jadwal pertama kali disimpan, dan zona itu tertulis di sebelah jamnya. Backup pertama langsung jalan, dan **Backup sekarang** di menu bagian itu mem-backup kapan saja. Riwayatnya menunjukkan status, ukuran, lama, dan alasannya kalau gagal. Backup yang gagal atau terlambat muncul di halaman Masalah dan dikabarkan lewat Telegram, sama seperti backup database di server. Hanya admin yang bisa melihat dan mengubahnya.

Dari baris perintah:

```shell
layer8 db:backup
```

Kalau belum ada jadwal, atau untuk penyimpanan lain, sebutkan namanya, misalnya `layer8 db:backup --storage=R2`.

Hanya satu backup Layer8 yang berjalan pada satu waktu. `db:backup` yang dihentikan dengan Ctrl+C, SIGTERM, atau karena sesi SSH-nya tertutup langsung tercatat gagal. Kalau berhentinya saat menyalin ke penyimpanan kedua, backup-nya tetap berhasil. Hanya salinannya yang terhenti, dan queue mencobanya lagi. Kalau prosesnya mati tanpa sempat mencatat, misalnya karena `kill -9` atau listrik padam, backup itu tetap tercatat berjalan sampai 12 jam setelah mulai, lalu dianggap gagal. Sampai saat itu backup berikutnya, terjadwal maupun dari halaman Backup, menunggu. `db:backup` menyebut sejak kapan backup itu berjalan dan kapan backup berikutnya bisa dimulai. Tunggu sampai jam itu, lalu jalankan lagi. Backup yang sudah ada tetap aman di penyimpanannya.

Backup disimpan di folder `layer8` di dalam folder yang diketik saat penyimpanan itu ditambahkan, misalnya `cadangan/layer8/layer8-20261226T190000Z-1a2b3c4d5e6f-k3x9q2.sql.gz` kalau foldernya `cadangan`. Backup database server ada di sebelahnya, di `<server>/<data store>/<database>/`, misalnya `cadangan/vps-1/PostgreSQL-vps-1/toko/`. Nama backup Layer8 memuat waktunya dalam UTC, sidik jari `APP_KEY`, lalu enam huruf acak supaya dua server yang berbagi folder tidak pernah menulis file yang sama. Isinya hasil `pg_dump`, `mysqldump`, atau `mariadb-dump` yang dipadatkan dengan gzip, atau salinan berkas SQLite untuk `.sqlite.gz`, jadi bisa juga dipulihkan tanpa Layer8. Sebelum dipadatkan, hasilnya ditulis utuh di folder sementara sistem yang hanya bisa dibuka oleh pengguna yang menjalankan Layer8. Sediakan ruang kosong di sana sebesar database-nya, atau pindahkan foldernya lewat variabel `TMPDIR`.

Kalau penyimpanannya mengenkripsi backup baru, berkasnya dienkripsi dengan rclone crypt dan namanya diberi akhiran `.bin`, misalnya `layer8-20261226T190000Z-1a2b3c4d5e6f-k3x9q2.sql.gz.bin`. Namanya tetap terbaca. Di sebelahnya ada berkas kecil dengan nama yang sama tanpa `.bin` dan dengan `.key` di akhir, misalnya `layer8-20261226T190000Z-1a2b3c4d5e6f-k3x9q2.sql.gz.key`. Isinya kunci backup itu, terenkripsi dengan `APP_KEY`, jadi `APP_KEY` dan login penyimpanannya sudah cukup untuk memulihkan. `credentials:reencrypt` menulis ulang berkas `.key` itu setelah `APP_KEY` diganti. Cara mengenkripsi ada di [penyimpanan.md](penyimpanan.md#enkripsi).

Kalau jadwalnya punya salinan kedua, tiap backup yang berhasil disalin ke folder `layer8` di penyimpanan kedua, dengan nama yang sama, tanpa membuat dump baru. Salinan di penyimpanan kedua dienkripsi kalau penyimpanan kedua mengenkripsi backup baru, terlepas dari penyimpanan pertama. Salinan yang gagal dicoba lagi 15 menit dan satu jam kemudian. Kalau tetap gagal, muncul di halaman Masalah dan dikabarkan lewat Telegram. `db:backup` langsung menyalinnya dan menyebut hasilnya.

Setelah backup baru berhasil, backup buatan Layer8 ini yang lebih tua dari jumlah hari di jadwal dihapus dari kedua penyimpanan, tetapi tiga terbaru yang berhasil di tiap penyimpanan tidak pernah, begitu juga yang salinannya belum selesai. File lain di folder itu tidak disentuh, baik buatan server lain maupun buatan Layer8 ini sebelum database-nya dipulihkan. File seperti itu tetap ada sampai Anda menghapusnya sendiri. Di riwayat, yang dibuat sebelum pemulihan bertanda **Sebelum pemulihan**.

Untuk melihat yang tersimpan, yang terbaru di atas:

```shell
layer8 db:backups --storage=R2
```

Layer8 memakai program database-nya sendiri: `pg_dump` dan `psql` untuk PostgreSQL, `mysqldump` dan `mysql` untuk MySQL, serta `mariadb-dump` dan `mariadb` untuk MariaDB. MariaDB dikenali dari jawaban servernya, juga kalau `DATABASE_URL` diawali `mysql://`. SQLite tidak butuh apa-apa. Image Docker sudah berisi semuanya. Dengan systemd, pasang program yang versinya sama dengan server database atau lebih baru.

## Memulihkan di server baru

1. Pasang Layer8 seperti di [README](../README.md#memasang-di-server), dengan jenis database yang sama, tetapi isi `APP_KEY` dengan kunci yang lama. Jangan nyalakan web, queue, dan scheduler dulu, dan jangan jalankan `migrate`: `db:restore` mengisi database yang kosong, dan tabelnya disesuaikan saat web menyala. Backup yang terenkripsi butuh rclone. Image Docker sudah berisi rclone. Dengan systemd atau dari kode sumber, pasang dengan `layer8 rclone:install` kalau belum ada.

   Database-nya harus sudah ada sebelum `db:restore`, walau masih kosong. Dengan Docker, container `db` membuatnya sendiri. Dengan systemd, buat seperti di [README](../README.md#memasang-di-komputer-sendiri), misalnya `createdb layer8` atau `CREATE DATABASE layer8`, karena biasanya `layer8-web` yang membuatnya saat pertama menyala. SQLite membuat berkasnya sendiri.

2. Ambil backup terbaru dari folder `layer8` di penyimpanannya, misalnya dengan mengunduhnya dari Google Drive atau dengan `rclone copy`. Pilih yang sidik jari `APP_KEY` di namanya cocok dengan `APP_KEY` Anda. Kalau namanya berakhiran `.bin`, ambil juga berkas `.key` dengan nama yang sama. Dengan rclone, buat dulu remote untuk penyimpanannya saja dengan `rclone config` dan login yang sama, misalnya akun Google Drive atau kunci R2, lalu ambil keduanya sekaligus, misalnya `rclone copy r2:nama-bucket/cadangan/layer8 . --include "layer8-20261226T190000Z-1a2b3c4d5e6f-k3x9q2.sql.gz*"`. Ambil lewat remote biasa, bukan remote crypt: `db:restore` yang mendekripsinya.

   Kalau penyimpanan pertama tidak bisa dibuka, ambil dari folder `layer8` di penyimpanan kedua. Namanya sama kecuali akhirannya, karena salinan dienkripsi menurut penyimpanan kedua, terlepas dari penyimpanan pertama: berakhiran `.bin` dengan berkas `.key` di sebelahnya hanya kalau penyimpanan kedua mengenkripsi backup baru. Ambil nama yang memang ada di sana.

3. Pulihkan. Dengan Docker, nyalakan database-nya saja, pulihkan, lalu nyalakan sisanya. Backup-nya dikirim lewat input, jadi berkasnya tidak perlu dibuka untuk pengguna lain:

   ```shell
   docker compose create
   docker compose up -d --wait db
   docker compose run --rm --no-deps -T web layer8 db:restore - < layer8-20261226T190000Z-1a2b3c4d5e6f-k3x9q2.sql.gz
   docker compose up -d
   ```

   Untuk backup terenkripsi, berikan juga isi berkas `.key`-nya:

   ```shell
   docker compose run --rm --no-deps -T web layer8 db:restore - --key="$(cat layer8-20261226T190000Z-1a2b3c4d5e6f-k3x9q2.sql.gz.key)" < layer8-20261226T190000Z-1a2b3c4d5e6f-k3x9q2.sql.gz.bin
   ```

   Dengan systemd, pasang keempat unit dengan `sudo systemctl enable`, tanpa `--now`, lalu:

   ```shell
   sudo install -o layer8 -g layer8 -m 600 layer8-20261226T190000Z-1a2b3c4d5e6f-k3x9q2.sql.gz /opt/layer8/storage/app/
   cd /opt/layer8
   sudo -u layer8 ./layer8 db:restore storage/app/layer8-20261226T190000Z-1a2b3c4d5e6f-k3x9q2.sql.gz
   sudo systemctl start layer8-web layer8-queue layer8-copies layer8-scheduler
   ```

   Untuk backup terenkripsi, salin berkas `.bin` dan `.key`-nya bersama, lalu pulihkan berkas `.bin`-nya. Kuncinya diambil dari sebelahnya:

   ```shell
   sudo install -o layer8 -g layer8 -m 600 layer8-20261226T190000Z-1a2b3c4d5e6f-k3x9q2.sql.gz.bin layer8-20261226T190000Z-1a2b3c4d5e6f-k3x9q2.sql.gz.key /opt/layer8/storage/app/
   cd /opt/layer8
   sudo -u layer8 ./layer8 db:restore storage/app/layer8-20261226T190000Z-1a2b3c4d5e6f-k3x9q2.sql.gz.bin
   sudo systemctl start layer8-web layer8-queue layer8-copies layer8-scheduler
   ```

   Dari kode sumber, jalankan `cargo run -- db:restore` dengan nama berkasnya, misalnya `cargo run -- db:restore layer8-20261226T190000Z-1a2b3c4d5e6f-k3x9q2.sql.gz.bin` dengan berkas `.key`-nya di folder yang sama, lalu `npm run dev`.

4. Layer8 menyebut berapa akun yang kembali. Saat web menyala, tabelnya disesuaikan kalau Layer8 lebih baru dari backup-nya, dan data master tidak diisi lagi.

5. Setelah Layer8 berjalan baik, hapus berkas backup yang diunduh, juga salinannya di `/opt/layer8/storage/app` kalau memakai systemd. Isinya seluruh database, termasuk login dan kunci yang terenkripsi dengan `APP_KEY`.

Kalau berkas `.key` tidak ada di sebelah backup terenkripsi atau kosong, `db:restore` menyebutnya dan tidak menyentuh database. Begitu juga kalau kuncinya tidak membuka backup itu atau berkasnya terpotong.

Kalau database-nya belum ada atau server database-nya tidak menjawab, `db:restore` menyebut yang mana. Sebelum mengganti apa pun, `db:restore` memeriksa berkasnya: harus utuh, berisi database Layer8, dari jenis database yang sama, dan dari Layer8 yang sama atau lebih lama. Berkas yang rusak, terpotong, atau dari aplikasi lain ditolak tanpa menyentuh database. Backup dari Layer8 yang lebih baru juga ditolak: perbarui Layer8 dulu, lalu pulihkan lagi. `db:restore` juga menolak jalan selama web, queue, copies, atau scheduler masih memberi tanda hidup dalam lima menit terakhir, karena yang mereka tulis selama itu bisa hilang atau tercampur. Hentikan dulu, lalu tunggu lima menit. Kalau semuanya pasti sudah berhenti tetapi `db:restore` tetap menolak, misalnya karena jam server baru dimundurkan, tambahkan `--ignore-heartbeats`. Kalau gagal di tengah jalan, SQLite dan PostgreSQL tetap seperti semula, sedangkan MySQL dan MariaDB dikembalikan dari salinan yang dibuat tepat sebelumnya.

### Kalau database-nya sudah berisi akun

`db:restore` menolak mengganti database yang sudah punya akun, misalnya karena halaman penyiapan sudah diisi. Tambahkan `--force` kalau memang ingin menggantinya. Database yang lama disalin dulu ke `storage/app/restore/layer8-before-restore-<waktu>.sql.gz`, atau `.sqlite.gz` untuk SQLite, yang bisa dipulihkan dengan `db:restore` juga. `--force` tidak melewati pemeriksaan web, queue, dan scheduler.

Salinan di `storage/app/restore` berisi seluruh database, termasuk login dan kunci yang terenkripsi dengan `APP_KEY`, jadi jaga seperti backup lainnya. Tidak ada yang menghapusnya otomatis. Hapus sendiri setelah Layer8 yang dipulihkan berjalan baik dan Anda tidak perlu kembali ke database sebelumnya.

### Memulihkan langsung dari penyimpanan

Kalau Layer8 masih jalan dan penyimpanannya masih terdaftar, misalnya untuk kembali ke kemarin, tidak perlu mengunduh apa-apa. Dengan Docker:

```shell
docker compose stop web queue copies scheduler
sleep 300
docker compose run --rm --no-deps web layer8 db:backups --storage=R2
docker compose run --rm --no-deps web layer8 db:restore layer8-20261226T190000Z-1a2b3c4d5e6f-k3x9q2.sql.gz --storage=R2 --force
docker compose up -d
```

Dengan systemd:

```shell
sudo systemctl stop layer8-web layer8-queue layer8-copies layer8-scheduler
sleep 300
cd /opt/layer8
sudo -u layer8 ./layer8 db:backups --storage=R2
sudo -u layer8 ./layer8 db:restore layer8-20261226T190000Z-1a2b3c4d5e6f-k3x9q2.sql.gz --storage=R2 --force
sudo systemctl start layer8-web layer8-queue layer8-copies layer8-scheduler
```

`sleep 300` menunggu lima menit sampai tanda hidup semuanya kedaluwarsa, karena sebelum itu `db:restore` menolak. `--force` di sini hanya mengizinkan database yang sudah berisi akun diganti.

Backup terenkripsi dipulihkan dengan perintah yang sama, dengan nama yang berakhiran `.bin` seperti di `db:backups`. Kuncinya diambil dari sebelahnya. Kalau penyimpanan pertama tidak bisa dihubungi, sebut penyimpanan kedua di `--storage`, dengan nama dari `db:backups --storage=<penyimpanan kedua>`: akhirannya bisa berbeda dari di penyimpanan pertama kalau hanya satu dari keduanya yang mengenkripsi. Nama yang tidak ada di penyimpanan itu ditolak dengan menyebutnya.

### Kalau ada kunci yang tidak terbuka

Kalau `APP_KEY` berbeda dari kunci saat backup dibuat, `db:restore` menyebut berapa login dan kunci yang tidak terbuka, berapa perubahan di riwayat yang nilai tersembunyinya tidak terbuka, dan sidik jari kunci yang dibutuhkan. Isi `APP_PREVIOUS_KEYS` di `.env` dengan kunci lama itu, nyalakan ulang seperti di [atas](#memulihkan-layer8), lalu jalankan `layer8 credentials:reencrypt` seperti di bawah. Kalau kunci lamanya hilang, isi ulang token dan kuncinya di Layer8, dan matikan login dua langkah dengan `layer8 user:reset-two-factor`.

## Berlatih memulihkan di server kedua

Cara paling pasti untuk tahu bahwa backup bisa dipakai adalah memulihkannya di server lain, seperti di atas. Server latihan itu memakai `APP_KEY`, penyimpanan, dan saluran Telegram yang sama dengan server asli, jadi matikan dulu yang bisa mengganggu:

1. Setelah `db:restore`, sebelum web menyala, jeda semua saluran Telegram. Web langsung mengabari kalau scheduler tidak berjalan, dan tim tidak perlu kabar dari server latihan. Dengan Docker:

   ```shell
   docker compose exec -T db psql -U layer8 -d layer8 -c 'UPDATE notification_channels SET is_paused = true'
   ```

   Dengan systemd, jalankan perintah SQL yang sama dengan program database-nya.

2. Nyalakan web saja, tanpa queue dan scheduler, dengan `docker compose up -d web` atau `sudo systemctl start layer8-web`. Tanpa keduanya, server latihan tidak mem-backup apa pun dan tidak memeriksa apa pun. Jangan pilih **Backup sekarang** di sana.

3. Periksa akun, inventaris, dan pengaturannya. Kalau ada kunci yang tidak terbuka, `db:restore` sudah menyebutnya.

4. Setelah selesai, buang server latihan, misalnya dengan `docker compose down -v`.

Server latihan tidak pernah menghapus backup buatan server asli. Setelah dipulihkan, Layer8 hanya menghapus backup yang dibuatnya sendiri, dan namanya tidak pernah sama dengan nama buatan server lain.

## Mengganti `APP_KEY`

Ganti `APP_KEY` kalau kunci itu mungkin bocor. Layer8 tetap membuka nilai lama dengan kunci di `APP_PREVIOUS_KEYS`, jadi tidak ada yang hilang selama penggantian.

1. Salin `APP_KEY` yang sekarang ke `APP_PREVIOUS_KEYS` di `.env`. Kalau sudah ada isinya, pisahkan dengan koma.

2. Buat kunci baru. Dengan Docker, ganti baris `APP_KEY` di `.env` dengan `APP_KEY=base64:` diikuti hasil `openssl rand -base64 32`. Dengan systemd:

   ```shell
   cd /opt/layer8 && sudo ./layer8 key:generate --force
   sudo chown root:layer8 /opt/layer8/.env && sudo chmod 640 /opt/layer8/.env
   ```

   Dari kode sumber, cukup `cargo run -- key:generate --force`.

3. Nyalakan ulang web, queue, copies, dan scheduler, dengan `docker compose up -d` atau `sudo systemctl restart layer8-web layer8-queue layer8-copies layer8-scheduler`.

4. Enkripsi ulang semua yang tersimpan dengan kunci baru:

   ```shell
   layer8 credentials:reencrypt
   ```

   Semuanya diubah dalam satu transaksi, dan aman dijalankan lagi. Perintah ini menyebut berapa nilai yang diubah, dan nilai mana yang tidak terbuka oleh kunci mana pun. Riwayat perubahan dihitung terpisah dari login dan kunci.

5. Kalau perintah itu tidak menyebut nilai yang tidak terbuka, hapus kunci lama dari `APP_PREVIOUS_KEYS`, lalu nyalakan ulang lagi. Simpan kunci lama di password manager selama backup yang dibuat dengannya masih ada, sesuai jumlah hari di jadwal backup. Backup sesudahnya memakai sidik jari kunci yang baru.

   Kalau masih ada yang disebut, nilai itu dienkripsi dengan kunci yang tidak ada di `.env`. Kalau kunci itu masih Anda simpan, tambahkan ke `APP_PREVIOUS_KEYS`, lalu ulangi langkah 3 dan 4. Kalau kuncinya benar-benar hilang, isi ulang login dan kunci yang disebut seperti di [Kalau ada kunci yang tidak terbuka](#kalau-ada-kunci-yang-tidak-terbuka). Perubahan di riwayat tidak bisa diisi ulang, jadi perintah ini terus menyebut jumlahnya. Isi lain dari perubahan itu tetap terbaca, hanya nilai tersembunyinya yang hilang. Setelah itu hapus kunci lama seperti di atas, karena yang tersisa juga tidak terbuka olehnya.
