# Penyimpanan

Penyimpanan adalah tempat Layer8 menaruh backup: Google Drive, OneDrive, Cloudflare R2, S3 lain, SFTP, FTP, atau tempat lain yang dikenal rclone. Semuanya diatur di halaman **Backup**, bagian **Penyimpanan**, dan hanya admin yang bisa menambah atau mengubahnya.

Login, kunci, token, dan pengaturan rclone disimpan terenkripsi dengan `APP_KEY`. Isinya tidak pernah tampil di halaman, log, atau riwayat perubahan.

## rclone

Layer8 menyimpan dan membaca file lewat [rclone](https://rclone.org). Layer8 mencarinya di tiga tempat, berurutan:

1. `RCLONE_PATH`, kalau diisi, misalnya `RCLONE_PATH=/usr/local/bin/rclone`.
2. `rclone` di `PATH`.
3. Salinan milik Layer8 sendiri di `storage/app/rclone/rclone` (`rclone.exe` di Windows).

Salinan ketiga dipasang dengan salah satu cara ini:

- Tombol **Pasang rclone** di halaman Backup, yang muncul untuk admin kalau rclone belum ada. Pemasangannya berjalan sebagai job di queue, jadi `queue:work` harus jalan. Halaman Backup mengikutinya sampai selesai atau gagal, lalu menampilkan sebabnya kalau gagal. Selama job-nya belum diambil worker, halaman itu menyebut bahwa pemasangannya menunggu queue. Kalau worker mati di tengah pemasangan, worker berikutnya menandainya berhenti, dan pemasangan bisa langsung dicoba lagi.
- Perintah `laravel rclone:install`, atau `./layer8 rclone:install` dengan binary Layer8 di server.

Image Docker Layer8 sudah berisi rclone di `PATH`, jadi tidak perlu dipasang lagi.

Keduanya mengunduh rclone v1.76.1 dari `downloads.rclone.org` untuk Linux, macOS, atau Windows, di prosesor amd64 atau arm64. Hasil unduhan dicocokkan dulu dengan SHA-256 yang tercatat di kode Layer8. Kalau tidak sama, tidak ada yang dipasang. File baru ditulis di sebelahnya lalu dipindahkan sekaligus, jadi kalau terputus di tengah jalan, salinan lama tetap utuh. Menjalankannya lagi tidak mengunduh ulang kalau versinya sudah sama. Di Windows, rclone yang sedang berjalan, misalnya untuk backup, tidak bisa diganti. Pesannya menyebut itu dan izin folder sebagai dua kemungkinan sebabnya.

Kalau `RCLONE_PATH` diisi tapi tidak ada rclone yang bisa dijalankan di sana, pemasangan berhenti sebelum mengunduh dan menyebut apa yang perlu diubah: arahkan `RCLONE_PATH` ke rclone yang bisa dijalankan, atau hapus supaya Layer8 memakai salinannya sendiri.

## Mode izin

Saat menghubungkan penyimpanan, admin memilih satu dari dua mode:

- **Hanya backup**: Layer8 hanya memakai folder backup-nya. Ini pilihan awal, dan semua penyimpanan yang sudah ada sebelum fitur ini memakai mode ini.
- **Semua file**: isi penyimpanan boleh dibuka dari Layer8, setelah penyimpanan itu berhasil dicek. Di Google Drive dan OneDrive, artinya setelah login berhasil.

Hanya Google Drive yang membatasi izinnya di sisi penyedia. Di tempat lain, login atau kuncinya tetap membuka lebih banyak, dan Layer8 sendiri yang menjaga batasnya. Form penyimpanan menjelaskan ini untuk tiap jenis.

| Jenis | Hanya backup | Semua file |
| --- | --- | --- |
| Google Drive | Izin `drive.file`: Google hanya memberi file buatan Layer8 | Izin `drive` |
| OneDrive | Izin `Files.ReadWrite`: seluruh OneDrive akun itu | Ditambah `Files.Read.All` dan `Files.ReadWrite.All`, termasuk file yang dibagikan ke akun itu |
| Cloudflare R2, S3 | Sesuai izin kuncinya | Sama |
| SFTP, FTP | Sesuai izin user-nya | Sama |

OneDrive punya izin `Files.ReadWrite.AppFolder` yang hanya membuka satu folder aplikasi. Layer8 tidak memakainya. Dokumentasi Microsoft sendiri tidak sepakat apakah izin itu berlaku untuk akun kerja dan sekolah, dan izin itu masih berlabel preview. rclone juga tidak punya mode folder aplikasi: ia memakai satu drive utuh lewat ID-nya. Karena itu, mode **Hanya backup** di OneDrive tidak bisa dijamin oleh Microsoft, dan form-nya mengatakan begitu.

Mengubah mode, client ID, client secret, atau folder Google Drive dan OneDrive meminta login ulang. Kalau hanya mode yang diganti, client secret tidak perlu diisi lagi. Sampai login baru berhasil, semua pengaturan, mode, dan login lama tetap dipakai, termasuk kalau client secret diisi ulang. Membatalkan login di tengah jalan tidak memutus backup. Hanya nama yang langsung berubah. Penyimpanan yang belum pernah berhasil login tidak punya login lama untuk dijaga, jadi mode barunya langsung disimpan dan dipakai saat login berikutnya, juga kalau login itu dimulai belakangan dari barisnya.

## Mendaftarkan aplikasi Google

Google meminta tiap pemakai punya client ID sendiri. Gratis, dan cukup sekali.

1. Buka [Google Cloud console](https://console.cloud.google.com/), lalu buat project baru.
2. Aktifkan [Google Drive API](https://console.cloud.google.com/apis/library/drive.googleapis.com) di project itu.
3. Di [Audience](https://console.cloud.google.com/auth/audience), pilih **External**, lalu **Publish app**. Tanpa ini, login hanya berlaku 7 hari.
4. Di [Data Access](https://console.cloud.google.com/auth/scopes), tambahkan izin `.../auth/drive.file`. Kalau ada penyimpanan dengan mode **Semua file**, tambahkan juga `.../auth/drive`. Izin `drive` perlu diverifikasi Google kalau aplikasinya dipakai orang di luar organisasi Anda. Selama belum diverifikasi, Google menampilkan peringatan saat login.
5. Di [Clients](https://console.cloud.google.com/auth/clients), buat client jenis **Web application** dengan redirect URI `APP_URL/auth/google/callback`, misalnya `https://layer8.example.com/auth/google/callback`. Alamat persisnya juga tampil di form penyimpanan.
6. Salin client ID dan client secret ke form **Tambah penyimpanan**, jenis **Google Drive**, lalu masuk di Google.

## Mendaftarkan aplikasi Microsoft

1. Buka [Microsoft Entra admin center](https://entra.microsoft.com/), lalu **App registrations** dan **New registration**.
2. Di **Supported account types**, pilih **Any Entra ID Tenant + Personal Microsoft accounts**. Layer8 dan rclone masuk lewat alamat `common` milik Microsoft, yang menerima akun kerja, sekolah, dan pribadi. Kalau aplikasinya hanya untuk satu organisasi, isi `MICROSOFT_TENANT` dengan tenant ID-nya. Layer8 lalu login dan memperbarui token lewat tenant itu.
3. Di **Redirect URI**, pilih **Web** dan isi `APP_URL/auth/microsoft/callback`, misalnya `https://layer8.example.com/auth/microsoft/callback`. Alamat persisnya juga tampil di form penyimpanan.
4. Setelah terdaftar, salin **Application (client) ID**.
5. Di **Certificates & secrets**, buat **New client secret**, lalu salin kolom **Value**, bukan **Secret ID**. Secret ini kedaluwarsa paling lama 24 bulan. Buat yang baru sebelum habis, lalu isikan di form penyimpanan itu.
6. Di **API permissions**, tambahkan **Microsoft Graph**, **Delegated permissions**: `Files.ReadWrite` dan `offline_access`, ditambah `Files.Read`, `Files.Read.All`, dan `Files.ReadWrite.All` kalau ada penyimpanan dengan mode **Semua file**. Layer8 juga meminta `openid`, `email`, dan `profile` untuk mengenali akunnya. Di akun organisasi yang tidak mengizinkan pengguna memberi izin sendiri, admin organisasinya harus menekan **Grant admin consent**.
7. Salin client ID dan secret ke form **Tambah penyimpanan**, jenis **OneDrive**, lalu masuk di Microsoft.

Setelah login, Layer8 menanyakan drive milik akun itu ke Microsoft Graph, lalu menyimpan ID dan jenisnya (`personal`, `business`, atau `documentLibrary`) di pengaturan rclone.

## Cloudflare R2

Pilih jenis **Cloudflare R2**, lalu isi:

- **Account ID** dari halaman R2 di dashboard Cloudflare.
- **Bucket**, yang harus sudah ada. Boleh ditambah folder, misalnya `nama-bucket/layer8`.
- **Access key ID** dan **secret access key** dari token R2 dengan izin **Object Read & Write** untuk bucket itu.

Layer8 menyimpannya sebagai penyimpanan S3 dengan alamat `https://ACCOUNT_ID.r2.cloudflarestorage.com`.

## Enkripsi

Admin bisa mengenkripsi backup baru di satu penyimpanan lewat **Enkripsi backup baru** di menu penyimpanan itu. Layer8 membuat kunci acak untuk penyimpanan itu dan menyimpannya terenkripsi dengan `APP_KEY`. Kunci itu hanya ada di database Layer8, jadi backup terenkripsi hanya terbuka dengan database itu atau dengan kunci yang disimpan dari **Tampilkan kunci**. Backup juga Layer8 sendiri, seperti di [pemulihan.md](pemulihan.md#mem-backup), atau simpan kuncinya di tempat lain, misalnya di password manager. Dialog enkripsinya menyebut ini, dan menautkan ke jadwal backup Layer8 kalau belum ada. Kalau penyimpanan itu sudah pernah berhasil dicek, kuncinya dicoba dulu dengan satu pemeriksaan lewat enkripsi. Kalau gagal, enkripsinya tidak dinyalakan dan alasannya disebut.

- Backup dienkripsi dengan [rclone crypt](https://rclone.org/crypt/). Isinya terenkripsi, tetapi nama file dan folder tetap terbaca, supaya daftar backup dan penghapusan otomatis tetap jalan. File terenkripsi berakhiran `.bin`.
- Hanya backup baru yang dienkripsi. Tiap backup mengingat kuncinya, jadi backup lama tetap bisa dipulihkan setelah enkripsi dimatikan dengan **Berhenti mengenkripsi**, dinyalakan lagi, atau diberi kunci baru dengan **Ganti kunci enkripsi**. Kunci tidak pernah dihapus, karena file yang tidak lagi diketahui Layer8, misalnya dari jadwal yang dihentikan, mungkin masih membutuhkannya.
- Memulihkan dan mencoba memulihkan backup terenkripsi tidak butuh langkah tambahan. Unduhan dari halaman Backup sudah didekripsi.
- Backup Layer8 sendiri menyimpan kuncinya di sebelahnya, dalam berkas `.key` yang terenkripsi dengan `APP_KEY`, jadi `APP_KEY` dan login penyimpanannya cukup untuk memulihkan Layer8 di server baru. Caranya ada di [pemulihan.md](pemulihan.md#memulihkan-di-server-baru).
- **Tampilkan kunci** menampilkan semua kunci penyimpanan itu setelah admin mengetik password-nya, juga yang tidak lagi dipakai backup mana pun. Tiap kunci datang dengan password dan salt-nya, ditambah pengaturan rclone yang siap ditempel ke file pengaturan rclone untuk membuka backup tanpa Layer8, tanpa password di baris perintah. Lewat remote itu, rclone menulis `Skipping undecryptable file name` untuk berkas yang tidak terenkripsi di folder yang sama, seperti berkas `.key` backup Layer8. Itu wajar. Kuncinya hanya ada di jawaban permintaan itu, tidak di sesi atau di halaman. Siapa yang membukanya tercatat di riwayat perubahan.
- Menghapus penyimpanan tidak menghapus kuncinya. Kunci penyimpanan yang sudah dihapus tetap bisa ditampilkan admin dengan nama penyimpanan itu, lewat tombol di bawah daftar penyimpanan.
- Halaman Backup menyebut di tiap penyimpanan, jadwal, dan backup apakah terenkripsi. Admin juga melihat kunci enkripsi mana yang membuka tiap backup, dengan sidik jari yang sama seperti di **Tampilkan kunci**. Sidik jari `APP_KEY` di backup Layer8 ditulis sebagai `APP_KEY`, bukan kunci.

Menyalakan, mengganti, dan mematikan enkripsi menunggu pemeriksaan penyimpanan itu yang sedang berjalan, seperti menyimpan pengaturan.

## Salinan kedua

Tiap jadwal backup, termasuk jadwal Layer8, boleh punya penyimpanan kedua di **Salinan kedua di**, yang harus berbeda dari penyimpanan pertama. Setelah backup berhasil, file-nya disalin dari penyimpanan pertama ke penyimpanan kedua sebagai job tersendiri, tanpa backup ulang dari sumbernya. Salinannya dienkripsi kalau penyimpanan kedua mengenkripsi backup baru. Ukurannya dicocokkan, begitu juga checksum-nya kalau kedua sisi tidak terenkripsi dan punya jenis checksum yang sama. Salinan yang tidak cocok dihapus dan dianggap gagal.

- Tiap backup menunjukkan salinannya: menunggu, sedang disalin, selesai, atau gagal dengan alasannya.
- Salinan yang gagal dicoba lagi 15 menit kemudian, lalu satu jam kemudian. Kalau percobaan ketiga juga gagal, masalah **salinan kedua backup terakhir gagal** muncul di halaman Masalah dan dikabarkan seperti backup yang gagal. Salinan yang worker-nya mati di tengah jalan dihitung sebagai satu percobaan yang gagal, dan yang tercatat berjalan lebih dari 12 jam dianggap terputus.
- Penghapusan otomatis berlaku di kedua penyimpanan, dan backup baru dilupakan setelah file-nya hilang dari keduanya. Tiga backup terbaru yang berhasil di tiap penyimpanan tidak pernah dihapus, begitu juga backup yang salinannya belum selesai. Di Google Drive dan OneDrive, backup yang dihapus masuk sampah dan tetap memakai ruang sampai dikosongkan: Google Drive paling lama 30 hari, OneDrive 30 hari untuk akun pribadi dan 93 hari untuk akun kantor atau sekolah. Halaman Backup menyebutnya di penyimpanan itu.
- Kalau penyimpanan pertama sedang gagal dicek, backup yang salinannya selesai bisa dicoba dipulihkan dari salinan kedua. Unduhan bisa diambil dari salinan kedua kapan saja. Uji yang gagal dari salinan menyebut bahwa ia membaca salinan kedua. Untuk Layer8, `db:restore --storage` menerima penyimpanan kedua.
- Penyimpanan yang dipakai jadwal, sebagai penyimpanan pertama atau kedua, termasuk jadwal Layer8, tidak bisa dihapus sebelum jadwal itu memilih penyimpanan lain. Dialog **Hapus** menyebut jadwal mana yang masih memakainya, dan alasan lain kalau penghapusan ditolak.
- Menghapus penyimpanan pertama yang sudah mati tidak membuat Layer8 lupa salinannya. Backup yang salinannya sudah sampai pindah tercatat di penyimpanan kedua bersama kuncinya: tetap tampil, bisa dipulihkan dan dicoba, dan ikut penghapusan otomatis di sana. Hanya backup tanpa salinan yang dilupakan, file-nya tetap ada di penyimpanan itu. Dialog **Hapus** menyebut kedua jumlahnya sebelum dikonfirmasi. Ini berlaku juga untuk backup Layer8.
- Jadwal yang berhenti menyalin menyisakan backup terakhirnya yang sudah tersalin di kedua penyimpanan.

## Folder, file, dan volume Docker

Selain database, **Tambah folder atau volume** di halaman Backup mem-backup isi server yang terhubung lewat SSH: satu atau beberapa path dengan pola yang dikecualikan, atau satu volume Docker. Jadwal, penghapusan otomatis, salinan kedua, enkripsi, masalah, dan notifikasinya sama seperti backup database. Servernya butuh GNU `tar` dan `gzip`, yang biasanya sudah ada. Server dengan tar lain, misalnya tar BusyBox di Alpine, ditolak dengan pesan yang menyebut paket yang perlu dipasang, karena tar lain bisa menghasilkan arsip yang tampak utuh padahal kosong.

- Tiap backup menjadi satu arsip yang dialirkan dari server lewat SSH langsung ke penyimpanan, tanpa disimpan dulu di server atau di Layer8. Arsip baru mendapat namanya setelah utuh: `<server>/<data store>-<nomor>/<data store>-<waktu>.tar.gz`, di folder teratas yang sama dengan dump database server itu. Nomornya nomor data store, jadi jadwal yang namanya mirip, misalnya `/srv/app` dan volume `srv-app`, tidak berbagi folder. Yang terenkripsi berakhiran `.bin`.
- Backup tidak pernah menimpa file yang sudah ada di penyimpanan. Kalau namanya sudah terpakai, backup itu gagal dan file lamanya tetap utuh.
- Jadwal kedua untuk path yang sama mendapat nomor di namanya, misalnya `/srv/app (vps-1) #2`.
- `/srv//app/` sama dengan `/srv/app`. `/`, `/proc`, `/sys`, dan `/dev` ditolak, karena isinya seluruh disk atau dibuat kernel saat dibaca.
- Path yang berupa link diikuti, ke folder maupun ke file, dan isinya disimpan dengan nama path yang ditulis. Pola yang dikecualikan di bawah path itu tetap berlaku. Link di dalamnya tetap disimpan sebagai link.
- Kalau boleh, Layer8 membaca file sebagai root, langsung atau lewat `sudo` tanpa password, karena file di server dimiliki banyak user. Kalau tidak, ia memakai user login-nya.
- Volume dibaca dari folder yang disebut `docker volume inspect`, tanpa menjalankan container atau mengunduh image. Volume dengan driver lain, atau dengan opsi seperti NFS atau bind, hanya terpasang selama ada container yang memakainya. Kalau sedang tidak terpasang, backup gagal dan meminta container itu dijalankan.
- File yang berubah saat dibaca tetap ikut, dan backup-nya berhasil dengan catatan yang menyebut file itu. File program yang sedang berjalan bisa tersalin setengah jadi, jadi database lebih baik di-backup sebagai database.
- Path yang tidak ada, file yang tidak boleh dibaca, ruang yang habis, dan koneksi yang terputus menggagalkan backup dengan pesan yang menyebut file itu dan apa yang perlu dilakukan. Backup yang tidak berisi apa pun, karena path-nya kosong atau semua isinya dikecualikan, juga gagal. Arsip yang belum utuh dihapus.
- Penghapusan otomatis menunggu backup yang sedang dipulihkan atau dicoba sampai selesai. Riwayat pemulihan sebuah backup ikut terhapus bersama backup itu.
- Kabar di Telegram, email, dan webhook menyebut jenisnya, misalnya **Folder server /srv/app (vps-1)** atau **Volume Docker app-data (vps-1)**. Kabar backup yang gagal berlaku sampai ada backup berikutnya yang berhasil, dan kabar salinan kedua yang gagal sampai ada salinan yang sampai. Yang belum terkirim saat itu dibuang.
- **Coba restore** membaca ulang seluruh arsip di Layer8 dan mencocokkan jumlah isinya dengan yang tercatat saat backup. Servernya tidak disentuh.
- **Pulihkan ke folder baru** membuka arsip di folder yang belum ada, di server yang dipilih admin. Folder yang sudah ada tidak ditimpa. Layer8 masuk ke folder itu tepat setelah membuatnya, dan berhenti tanpa membuka apa pun kalau folder itu sudah diubah pihak lain. Arsip yang memuat nama dengan `..`, atau satu nama dua kali, tidak dipulihkan sama sekali. Link dibuka apa adanya, juga yang menunjuk ke luar folder, tapi tidak ada file yang ditulis lewat link. Path absolut dibuka di dalam folder itu, dan folder yang gagal dibuka sampai habis dihapus lagi. Pemulihan yang worker-nya berhenti dicatat terhenti. Arsip path menyimpan path lengkapnya, jadi `/srv/app` yang dipulihkan ke `/srv/pulihan` ada di `/srv/pulihan/srv/app`.
- Jadwal backup file ikut server-nya: orang yang tidak boleh melihat server itu juga tidak melihat jadwalnya, path-nya, backup-nya, atau masalahnya, juga setelah server pindah ke klien lain.
- Menghentikan backup atau menghapus server tidak menghapus arsip yang sudah tersimpan.

## Cek berkala

Tiap jam, Layer8 memeriksa tiap penyimpanan yang pernah berhasil dicek. Pemeriksaan ini berjalan sebagai job di queue, jadi `queue:work` harus jalan. Job untuk satu penyimpanan tidak bisa menumpuk: selama yang sebelumnya masih menunggu atau berjalan, yang baru dilewati.

Tiap pemeriksaan:

1. Menyimpan, membaca, lalu menghapus satu file kecil, `.layer8-check`, di folder Layer8. Ini cara yang sama seperti saat penyimpanan pertama kali dihubungkan. Di Google Drive dan OneDrive, file itu dihapus permanen, tidak masuk sampah, juga dengan mode **Hanya backup**, karena file itu buatan Layer8 sendiri. Menurut rclone 1.76.1, hapus permanen di OneDrive berlaku untuk akun kerja, sekolah, dan pribadi. Hanya file ini yang begitu: backup lama yang dihapus tetap masuk sampah seperti biasa.
2. Menanyakan ruang yang terpakai, yang tersisa, dan totalnya lewat `rclone about`. Google Drive, OneDrive, dan SFTP biasanya menjawab. R2, S3, dan FTP tidak, jadi sisa ruangnya tertulis **tidak diketahui**, bukan 0. Sisa ruang di bawah nol, misalnya Drive yang melewati kuotanya, dihitung penuh. Kalau `rclone about` gagal padahal langkah pertama berhasil, sisa ruang terakhir yang diketahui tetap dipakai, dengan waktu bacanya.
3. Menyimpan hasilnya dan waktunya. Login yang diperbarui rclone juga ikut disimpan, tapi hanya kalau pengaturannya belum diganti sejak pemeriksaan dimulai, misalnya oleh login baru. Kalau sudah diganti, hasilnya dibuang dan pengaturan yang baru dicek sekali lagi.

Satu pemeriksaan paling lama 30 detik. Tiap langkah menunggu koneksi paling lama 10 detik dan tidak diulang, jadi penyimpanan yang tidak menjawab tidak menahan backup lain di queue. Backup memakai batasnya sendiri yang lebih longgar.

Kunci server SFTP diingat hanya saat penyimpanan pertama kali dihubungkan. Pemeriksaan berikutnya hanya menerima kunci itu, begitu juga menyimpan ulang pengaturan untuk host dan port yang sama. Server yang mengenalkan diri dengan kunci lain, termasuk kunci jenis lain, gagal dicek dengan pesan **Kunci servernya berbeda dari sebelumnya.**, dan tidak ada yang disimpan.

Kalau servernya memang dipasang ulang atau diganti, admin menekan **Terima kunci baru** di baris penyimpanan itu, lalu mengonfirmasinya. Tombol itu hanya berlaku selama cek terakhirnya gagal karena kunci yang berbeda. Layer8 melupakan kunci lama, langsung mengecek, dan mengingat kunci yang dikenalkan server saat itu. Ini berlaku untuk login dengan password maupun dengan kunci SSH Layer8. Kalau pengecekan itu gagal, kunci lama tetap dipakai. Kalau tidak ada yang tahu soal perubahan servernya, jangan diterima: bisa jadi server lain yang menjawab.

Admin juga bisa menekan **Cek sekarang** di menu penyimpanan. Satu penyimpanan hanya dicek satu kali dalam satu waktu. Kalau pemeriksaan tiap jam sedang berjalan, **Cek sekarang** menunggu hasilnya. Menyimpan pengaturan, menyelesaikan login, dan **Terima kunci baru** juga menunggu pemeriksaan itu selesai, paling lama satu menit. Di halaman Backup, tiap penyimpanan menunjukkan modenya, waktu cek terakhir, dan sisa ruangnya. Penyimpanan yang cek terakhirnya gagal bertanda **Gagal dicek**, dengan alasan dan sejak kapan.

Dua masalah bisa muncul:

- **Penyimpanan tidak bisa dihubungi**: pemeriksaannya gagal terus selama setidaknya 3 jam, jadi paling sedikit dua kali berturut-turut, biasanya empat. Satu kali gagal belum dianggap putus, dan scheduler yang berhenti tidak membuat masalah ini muncul.
- **Penyimpanan hampir penuh**: 90% atau lebih sudah terpakai, menurut jawaban terakhir penyedianya, dengan waktu jawabannya. Penyimpanan yang tidak memberi tahu total ruangnya tidak pernah dianggap hampir penuh. Penyimpanan yang tidak bisa dihubungi tetap hampir penuh menurut ruang terakhir yang diketahui, jadi saat kembali dengan isi yang sama, tidak ada notifikasi baru.

Penyimpanan bukan bagian dari inventaris, jadi masalahnya tampil di bagian tersendiri di halaman **Masalah**, tapi ikut dihitung dan disaring bersama masalah lain. Di halaman itu dan saat bertanya ke AI, masalah penyimpanan hanya terlihat oleh admin. Evaluasi mingguan tidak memuatnya, karena hasil evaluasi terlihat oleh semua peran. Notifikasinya dikirim ke saluran notifikasi yang diatur admin.

Notifikasi untuk satu masalah hanya dikirim sekali, dan baru dikirim lagi kalau masalahnya sempat selesai lalu muncul kembali.

## Pembaruan dari versi sebelumnya

- Migrasi menambahkan mode izin, kesehatan, dan pemakaian ruang ke tabel `backup_destinations`, serta jenis `onedrive`. Penyimpanan yang sudah ada memakai mode **Hanya backup**, sesuai izin `drive.file` yang memang sudah dipakai Google Drive.
- Migrasi juga menambahkan `usage_read_at`, waktu sisa ruang terakhir dibaca. Penyimpanan yang sudah punya data ruang memakai waktu cek terakhirnya.
- Pemeriksaan pertama berjalan di jam berikutnya. Penyimpanan yang 90% atau lebih sudah terpakai diberitahukan sekali setelah pemeriksaan itu, jadi dalam jam pertama setelah pembaruan. Ini disengaja. Masalah "tidak bisa dihubungi" baru muncul setelah gagal selama 3 jam.
- Penyimpanan SFTP yang sebelum pembaruan sudah gagal karena kuncinya berbeda juga mendapat **Terima kunci baru**.
- Migrasi menambahkan tabel `backup_keys` dan `backup_copies`, serta kolom kunci enkripsi dan penyimpanan kedua yang kosong. Penyimpanan, jadwal, dan backup yang sudah ada tidak berubah: tidak terenkripsi dan tanpa salinan kedua sampai admin memilihnya.
- Penghapusan otomatis backup database server kini menyisakan tiga backup terbaru yang berhasil, sama seperti backup Layer8, bukan hanya yang terakhir.
- Migrasi mengganti kolom `engine` dan `container` di `backup_plans` dengan `source`, yang menyebut apa yang di-backup, dan menambahkan tabel `file_restores`. Jadwal yang sudah ada tetap mem-backup database yang sama, ke tempat yang sama.
- Variabel lingkungan baru: `RCLONE_PATH`, opsional. `MICROSOFT_TENANT` dari Laravel for Rust ikut dipakai untuk OneDrive, dan defaultnya `common`. Docker Compose meneruskan keduanya dari `.env`.
