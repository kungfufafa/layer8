# Penyimpanan

Penyimpanan adalah tempat Layer8 menaruh backup: Google Drive, OneDrive, Cloudflare R2, S3 lain, SFTP, FTP, atau tempat lain yang dikenal rclone. Semuanya diatur di halaman **Penyimpanan**, dan hanya admin yang bisa menambah atau mengubahnya. Penyimpanan dengan mode **Semua file** juga bisa dibuka isinya dari halaman itu, lihat [Membuka isi penyimpanan](#membuka-isi-penyimpanan).

Login, kunci, token, dan pengaturan rclone disimpan terenkripsi dengan `APP_KEY`. Isinya tidak pernah tampil di halaman, log, atau riwayat perubahan.

## rclone

Layer8 menyimpan dan membaca file lewat [rclone](https://rclone.org). Layer8 mencarinya di tiga tempat, berurutan:

1. `RCLONE_PATH`, kalau diisi, misalnya `RCLONE_PATH=/usr/local/bin/rclone`.
2. `rclone` di `PATH`.
3. Salinan milik Layer8 sendiri di `storage/app/rclone/rclone` (`rclone.exe` di Windows).

Salinan ketiga dipasang dengan salah satu cara ini:

- Tombol **Pasang rclone** di halaman Penyimpanan, yang muncul untuk admin kalau rclone belum ada. Pemasangannya berjalan sebagai job di queue, jadi `queue:work` harus jalan. Halaman Penyimpanan mengikutinya sampai selesai atau gagal, lalu menampilkan sebabnya kalau gagal. Selama job-nya belum diambil worker, halaman itu menyebut bahwa pemasangannya menunggu queue. Kalau worker mati di tengah pemasangan, worker berikutnya menandainya berhenti, dan pemasangan bisa langsung dicoba lagi.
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

## Membuka isi penyimpanan

Penyimpanan dengan mode **Semua file** yang sudah berhasil dicek bisa dibuka dari halamannya: folder demi folder, 200 isi per halaman, dengan saringan untuk folder yang terbuka dan pencarian di semua subfolder.

- **Admin** membuka semua penyimpanan.
- Pengguna lain hanya membuka penyimpanan yang diberikan admin, di halaman **Pengguna** atau lewat tombol **Akses** di halaman penyimpanan itu. **Lihat** berarti boleh melihat isi dan mengunduh. **Lihat dan tulis** juga boleh mengunggah dan menghapus file, dan hanya untuk peran Editor. Peran Hanya melihat hanya bisa diberi **Lihat**. Tiap pemberian dan pencabutan tercatat di riwayat penyimpanan itu, dari halaman mana pun.
- Menghapus di Google Drive dan OneDrive memindahkan file ke sampah penyedianya. Di S3, R2, SFTP, dan FTP, file langsung hilang. Kalau penghapusan folder gagal di tengah jalan, bagian yang sudah terhapus tetap tercatat di riwayat.
- Unggahan dikirim langsung ke penyimpanan, tidak pernah utuh di server Layer8, dan paling besar `STORAGE_UPLOAD_LIMIT_MB`, default 1024. Sebelum byte pertama dikirim, Layer8 menanyakan nama mana yang sudah dipakai di folder itu, juga yang tidak tampil karena saringan atau halaman lain, lalu menawarkan **Ganti**. Selama dikirim, file bisa dibatalkan, dan yang dibatalkan tidak meninggalkan apa pun. Setelah byte terakhir terkirim, barisnya bertuliskan **Menyimpan...** dan tidak bisa dibatalkan lagi. Unggahan yang 2 menit tidak mengirim apa pun dihentikan.
- Selama diunggah, file sementara bernama `.layer8-upload-...partial` ada di folder tujuan. File itu tidak ditampilkan, dan yang tertinggal lebih dari sehari dihapus saat foldernya dibuka lagi.

### Backup di penyimpanan yang dibuka

Backup tidak pernah tampil untuk selain admin, dari penyimpanan mana pun yang mencapainya, juga kalau pengaturannya ditulis lain, misalnya lewat alias, alamat lain untuk server yang sama, atau jenis **Lainnya**. Yang termasuk backup: folder `layer8` di folder tiap penyimpanan, folder tiap server yang database, file, atau volume Docker-nya di-backup atau disalin ke sana sebagai salinan kedua, folder yang pernah diisi backup atau salinannya walaupun rencana, server, atau database-nya sudah dihapus, dan file yang namanya seperti backup buatan Layer8, termasuk arsip `.tar.gz` di folder `<data store>-<nomor>`, juga yang terenkripsi (`.bin`), yang masih dikirim (`.partial`), dan kunci di sebelah backup Layer8 (`.key`). Admin melihatnya, tapi tidak ada yang bisa mengunggah, mengganti, atau menghapusnya dari sini. Folder yang isinya hanya backup tidak dihapus. Enkripsi penyimpanan hanya berlaku untuk backup. File yang diunggah dan dibuka lewat halaman ini tidak dienkripsi, dan halaman penyimpanan yang mengenkripsi backup menyebut itu. Kalau Layer8 tidak bisa memastikan dua penyimpanan menunjuk ke tempat yang sama, misalnya SFTP dan FTP di satu server, atau dua penyimpanan Google Drive, folder yang jalurnya berakhir dengan jalur folder backup ikut disembunyikan. Folder pengguna yang kebetulan bernama `layer8` atau seperti server yang di-backup, di tempat backup biasa berada, ikut disembunyikan dari selain admin.

Server SFTP dikenali dari kunci server yang diingat Layer8. Kunci yang sama berarti satu server, apa pun nama atau alamatnya, misalnya NAS yang dicapai lewat alamat lokal dan alamat publik. Dua kunci berbeda dari jenis yang sama berarti dua server. Kalau salah satunya belum punya kunci, atau jenis kuncinya berbeda, keduanya dianggap mungkin satu server. Nama host yang sama selalu dianggap satu server.

FTP dan S3 dengan alamat sendiri tidak punya kunci seperti itu, jadi Layer8 membandingkan nama host dan alamat IP-nya. Satu server FTP yang dicapai lewat dua alamat yang tidak sama, misalnya alamat lokal dan alamat publik lewat NAT, dianggap dua server, dan backup di salah satunya bisa terlihat lewat yang lain. Jangan beri mode **Semua file** ke penyimpanan seperti itu kalau backup juga disimpan di server yang sama.

Pengaturan rclone yang membungkus tempat lain bisa mengubah nama file dan folder di server, seperti `crypt`. Hanya `alias`, `hasher`, dan `cache` yang dianggap tidak mengubah nama. Pembungkus lain, juga jenis baru dari rclone, dianggap mengubahnya. Begitu penyimpanan seperti itu dipakai jadwal, salinan kedua, atau jadwal Layer8, atau pernah diisi backup, seluruh folder yang dibungkusnya dianggap backup oleh semua penyimpanan lain yang mencapainya. Penyimpanan yang mengubah nama tidak menampilkan apa pun untuk selain admin kalau foldernya mungkin berisi backup yang tidak dibungkus dengan cara yang sama. Karena itu, `crypt` yang membungkus seluruh folder awal login di sebuah server menutup semua penyimpanan lain di server itu untuk selain admin, sedangkan `crypt` yang membungkus satu folder di bawahnya hanya menutup folder itu. Setelah penyimpanan seperti itu dihapus, backup di baliknya tidak dijaga lagi: penyimpanan lain di tempat yang sama bisa melihat dan menghapusnya. Dialog **Hapus** menyebut itu.

Pengaturan yang menunjuk ke tempat yang ditulis langsung di nilainya, misalnya `remote = :sftp,host=nas.example:`, atau ke nama satu huruf, ditolak saat disimpan. Tulis tempat itu sebagai bagian tersendiri dengan nama minimal dua huruf, lalu tunjuk namanya. Untuk `union` dan `combine`, Layer8 tidak tahu folder mana yang dicapai. Backup di baliknya hanya disembunyikan menurut jalurnya, seperti di antara dua penyimpanan yang tidak bisa dipastikan. Kalau di balik pengaturan seperti itu ada pembungkus yang mengubah nama, admin harus menjaga sendiri agar penyimpanan lain dengan mode **Semua file** tidak mencapai folder backup-nya.

Komputer tempat Layer8 berjalan tidak pernah dibuka dari sini.

### Menyalin ke penyimpanan lain

**Salin ke...** di menu file atau folder menyalinnya ke folder di penyimpanan lain, atau di penyimpanan yang sama. Admin bisa menyalin dari dan ke semua penyimpanan bermode **Semua file**. Pengguna lain menyalin dari penyimpanan yang boleh dibukanya ke penyimpanan tempat ia punya **Lihat dan tulis**.

- Layer8 memakai `rclone copy`, tidak pernah `sync`, jadi tidak ada yang dihapus di tujuan. File yang sudah ada di tujuan dilewati, kecuali **Ganti file bernama sama** dicentang.
- Sebelum mulai, dialognya menyebut jumlah file dan ukurannya, dan memperingatkan kalau ruang kosong di tujuan saat terakhir dicek lebih kecil. Google Docs tidak punya ukuran, jadi dihitung terpisah.
- Salinan dikerjakan satu per satu oleh proses salinan sendiri, `queue:work --queue=copies`, jadi salinan besar tidak menahan backup. Kalau proses itu belum jalan, salinan menunggu, dan setelah 5 menit halamannya menyebut sebabnya.
- Halaman penyimpanan sumber dan tujuan menampilkan 20 salinan terakhir dengan persentase, ukuran, kecepatan, dan file yang tidak ikut, diperbarui tiap 2 detik selama ada yang berjalan. Admin melihat semua salinan dan jawaban penyimpanannya kalau gagal. Pengguna lain hanya melihat salinan yang dimintanya, selama masih boleh membuka kedua penyimpanannya.
- **Hentikan** mengakhiri rclone dalam beberapa detik. File yang sudah sampai tetap di tujuan, dan potongan file yang belum selesai dari salinan itu dihapus. File lain di tujuan, termasuk yang namanya berakhiran `.partial`, tidak disentuh. **Coba lagi** melanjutkan dari situ dan melewati file yang sudah sampai, dengan hak orang yang pertama meminta.
- Kalau proses salinan mati di tengah jalan, salinannya dilanjutkan beberapa menit kemudian, paling banyak tiga kali, lalu tercatat gagal. Potongan file yang tertinggal dihapus saat dilanjutkan.
- Hak orang yang meminta diperiksa saat diminta, saat mulai, dan tiap 2 detik selama berjalan. Salinan berhenti dan menyebut sebabnya kalau aksesnya dicabut, atau salah satu penyimpanannya dihapus atau diubah ke **Hanya backup**. Tempat backup diperiksa lagi tiap 30 detik, dan salinan juga berhenti kalau backup mulai disimpan di bagian yang disalin atau di tempat tujuannya. Login yang diperbarui rclone selama menyalin disimpan, kecuali pengaturan penyimpanan itu diubah sementara itu.
- Tidak ada yang bisa menyalin ke folder backup, juga admin. Admin boleh menyalin isi folder backup keluar, kecuali file yang namanya seperti backup Layer8: file seperti itu tidak pernah ditaruh lewat salinan, sama seperti unggahan, dan disebut sebagai file yang tidak ikut. Untuk pengguna lain, backup di dalam folder yang disalin tidak ikut dan tidak disebut.
- Salinan tidak bisa mendarat di tempat asalnya, di dalamnya, atau melingkupi tempat asalnya, baik di satu penyimpanan maupun lewat dua penyimpanan yang dikenali menunjuk ke tempat yang sama (termasuk jalur relatif dan absolut untuk login SFTP/FTP yang sama). Salinan antar penyimpanan yang berbeda akun, layanan, atau tidak dikenali sebagai tempat yang sama tetap diizinkan.
- File yang tidak ikut disebut dengan sebabnya: namanya tidak bisa disalin, misalnya berisi baris baru, dua file di satu folder bernama sama seperti yang dibolehkan Google Drive, file tidak bisa disalin ke tujuan, misalnya karena OneDrive dan R2 menolak sebagian nama atau penyalinannya berhenti sebelum file itu, file sudah hilang dari sumber, atau tempatnya di tujuan berisi backup. 50 yang pertama disebut namanya, sisanya dihitung.
- Tiap permintaan salinan dan **Coba lagi** tercatat di riwayat penyimpanan tujuan, dengan nama orangnya.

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
- Menghapus penyimpanan tidak menghapus kuncinya. Kunci penyimpanan yang sudah dihapus tetap bisa ditampilkan admin dengan nama penyimpanan itu, lewat tombol di bawah daftar penyimpanan di halaman Penyimpanan.
- Halaman Penyimpanan menyebut di tiap penyimpanan apakah backup barunya terenkripsi, dan halaman Backup menyebutnya di tiap jadwal dan backup. Admin juga melihat kunci enkripsi mana yang membuka tiap backup, dengan sidik jari yang sama seperti di **Tampilkan kunci**. Sidik jari `APP_KEY` di backup Layer8 ditulis sebagai `APP_KEY`, bukan kunci.

Menyalakan, mengganti, dan mematikan enkripsi menunggu pemeriksaan penyimpanan itu yang sedang berjalan, seperti menyimpan pengaturan.

## Salinan kedua

Tiap jadwal backup, termasuk jadwal Layer8, boleh punya penyimpanan kedua di **Salinan kedua di**, yang harus berbeda dari penyimpanan pertama dan tidak memakai folder yang sama dengannya. Penyimpanan yang folder-nya kemudian diubah ke folder penyimpanan pertama tidak menerima salinan, dan salinannya gagal dengan alasan itu. Setelah backup berhasil, file-nya disalin dari penyimpanan pertama ke penyimpanan kedua sebagai job tersendiri, tanpa backup ulang dari sumbernya. Salinannya dienkripsi kalau penyimpanan kedua mengenkripsi backup baru. Ukurannya dicocokkan, begitu juga checksum-nya kalau kedua sisi tidak terenkripsi dan punya jenis checksum yang sama. Salinan diberi nama akhirnya hanya kalau cocok. Yang tidak cocok dihapus dan dianggap gagal. Salinan tidak pernah mengganti atau menghapus file yang sudah ada di penyimpanan kedua: file dengan nama yang sama dibaca utuh dan dibandingkan dengan backup-nya. Kalau isinya sama, misalnya karena percobaan sebelumnya terhenti tepat setelah selesai, salinannya dianggap selesai. Kalau berbeda, salinannya gagal dan file itu tetap ada. Penghapusan otomatis juga hanya menghapus file yang salinan itu sendiri tulis, termasuk berkas `.key` di sebelah backup Layer8.

- Tiap backup menunjukkan salinannya: menunggu, sedang disalin, selesai, atau gagal dengan alasannya.
- Salinan yang gagal dicoba lagi 15 menit kemudian, lalu satu jam kemudian. Kalau percobaan ketiga juga gagal, masalah **salinan kedua backup terakhir gagal** muncul di halaman Masalah dan dikabarkan seperti backup yang gagal. Salinan yang worker-nya mati di tengah jalan dihitung sebagai satu percobaan yang gagal, dan yang tercatat berjalan lebih dari 12 jam dianggap terputus.
- Penghapusan otomatis berlaku di kedua penyimpanan, dan backup baru dilupakan setelah file-nya hilang dari keduanya. Tiga backup terbaru yang berhasil di tiap penyimpanan tidak pernah dihapus, begitu juga backup yang salinannya belum selesai. Di Google Drive dan OneDrive, backup yang dihapus masuk sampah dan tetap memakai ruang sampai dikosongkan: Google Drive paling lama 30 hari, OneDrive 30 hari untuk akun pribadi dan 93 hari untuk akun kantor atau sekolah. Halaman Penyimpanan menyebutnya di penyimpanan itu.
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
- Path yang tidak ada, file yang tidak boleh dibaca, ruang yang habis, dan koneksi yang terputus menggagalkan backup dengan pesan yang menyebut file itu dan apa yang perlu dilakukan. Backup yang tidak berisi file, karena path-nya kosong, hanya berisi folder kosong, atau semua isinya dikecualikan, juga gagal. Pesannya menyebut penyebab yang biasa: disk, share, atau volume yang belum di-mount. Kalau hanya sebagian path yang kosong, backup tetap berhasil tanpa menyebut path itu. Backup yang tar-nya tidak menyebut berapa isinya juga gagal. Backup yang gagal tidak pernah menggeser backup yang berhasil dari yang disimpan. Arsip yang belum utuh dihapus.
- Penghapusan otomatis menunggu backup yang sedang dipulihkan atau dicoba sampai selesai. Riwayat pemulihan sebuah backup ikut terhapus bersama backup itu.
- Kabar di Telegram, email, dan webhook menyebut jenisnya, misalnya **Folder server /srv/app (vps-1)** atau **Volume Docker app-data (vps-1)**. Kabar backup yang gagal berlaku sampai ada backup berikutnya yang berhasil, dan kabar salinan kedua yang gagal sampai ada salinan yang sampai. Yang belum terkirim saat itu dibuang.
- **Coba restore** membaca ulang seluruh arsip di Layer8 dan mencocokkan jumlah isinya dengan yang tercatat saat backup. Servernya tidak disentuh.
- **Pulihkan ke folder baru** membuka arsip di folder yang belum ada, di server yang dipilih admin. Folder yang sudah ada tidak ditimpa. Layer8 masuk ke folder itu tepat setelah membuatnya, dan berhenti tanpa membuka apa pun kalau folder itu sudah diubah pihak lain. Arsip yang memuat nama dengan `..`, atau satu nama dua kali, tidak dipulihkan sama sekali. Link dibuka apa adanya, juga yang menunjuk ke luar folder, tapi tidak ada file yang ditulis lewat link. Path absolut dibuka di dalam folder itu, dan folder yang gagal dibuka sampai habis dihapus lagi. Pemulihan yang worker-nya berhenti dicatat terhenti. Arsip path menyimpan path lengkapnya, jadi `/srv/app` yang dipulihkan ke `/srv/pulihan` ada di `/srv/pulihan/srv/app`, dan riwayatnya menyebut tempat itu.
- Arsip juga bisa dibuka tanpa Layer8, dengan GNU tar: unduh dari halaman Backup, yang sudah didekripsi, lalu jalankan `mkdir folder-baru && tar -xzf <arsip>.tar.gz -C folder-baru`. Arsip terenkripsi yang diambil langsung dari penyimpanan dibuka dulu dengan rclone dan pengaturan dari **Tampilkan kunci**, seperti di [Enkripsi](#enkripsi).
- Jadwal backup file ikut server-nya: orang yang tidak boleh melihat server itu juga tidak melihat jadwalnya, path-nya, backup-nya, atau masalahnya, juga setelah server pindah ke klien lain.
- Path dan volume sebuah jadwal tidak bisa diubah. Untuk menggantinya, pilih **Berhenti backup** di jadwal itu, lalu tambahkan lagi dengan **Tambah folder atau volume**. Pesan backup yang gagal karena path-nya menyebut langkah ini.
- Menghentikan backup atau menghapus server tidak menghapus arsip yang sudah tersimpan.

## Cek berkala

Tiap jam, Layer8 memeriksa tiap penyimpanan yang pernah berhasil dicek. Pemeriksaan ini berjalan sebagai job di queue, jadi `queue:work` harus jalan. Job untuk satu penyimpanan tidak bisa menumpuk: selama yang sebelumnya masih menunggu atau berjalan, yang baru dilewati.

Tiap pemeriksaan:

1. Menyimpan, membaca, lalu menghapus satu file kecil, `.layer8-check`, di folder Layer8. Ini cara yang sama seperti saat penyimpanan pertama kali dihubungkan. Di Google Drive dan OneDrive, file itu dihapus permanen, tidak masuk sampah, juga dengan mode **Hanya backup**, karena file itu buatan Layer8 sendiri. Menurut rclone 1.76.1, hapus permanen di OneDrive berlaku untuk akun kerja, sekolah, dan pribadi. Hanya file ini yang begitu: backup lama yang dihapus tetap masuk sampah seperti biasa.
2. Menanyakan ruang yang terpakai, yang tersisa, dan totalnya lewat `rclone about`. Google Drive, OneDrive, dan SFTP biasanya menjawab. R2, S3, dan FTP tidak, jadi sisa ruangnya tertulis **tidak diketahui**, bukan 0. Sisa ruang di bawah nol, misalnya Drive yang melewati kuotanya, dihitung penuh. Kalau `rclone about` gagal padahal langkah pertama berhasil, sisa ruang terakhir yang diketahui tetap dipakai, dengan waktu bacanya.
3. Menyimpan hasilnya dan waktunya. Login yang diperbarui rclone juga ikut disimpan, tapi hanya kalau pengaturannya belum diganti sejak pemeriksaan dimulai, misalnya oleh login baru. Kalau sudah diganti, hasilnya dibuang dan pengaturan yang baru dicek sekali lagi.

Satu pemeriksaan paling lama 30 detik. Tiap langkah menunggu koneksi paling lama 10 detik dan tidak diulang, jadi penyimpanan yang tidak menjawab tidak menahan backup lain di queue. Backup memakai batasnya sendiri yang lebih longgar.

Kunci server SFTP diingat hanya saat penyimpanan pertama kali dihubungkan. Pemeriksaan berikutnya hanya menerima kunci itu, begitu juga menyimpan ulang pengaturan untuk host dan port yang sama. Server yang mengenalkan diri dengan kunci lain, termasuk kunci jenis lain, gagal dicek dengan pesan **Kunci servernya berbeda dari sebelumnya.**, dan tidak ada yang disimpan.

Kalau servernya memang dipasang ulang atau diganti, admin menekan **Terima kunci baru** di kartu penyimpanan itu, lalu mengonfirmasinya. Tombol itu hanya berlaku selama cek terakhirnya gagal karena kunci yang berbeda. Layer8 melupakan kunci lama, langsung mengecek, dan mengingat kunci yang dikenalkan server saat itu. Ini berlaku untuk login dengan password maupun dengan kunci SSH Layer8. Kalau pengecekan itu gagal, kunci lama tetap dipakai. Kalau tidak ada yang tahu soal perubahan servernya, jangan diterima: bisa jadi server lain yang menjawab.

Admin juga bisa menekan **Cek sekarang** di menu penyimpanan. Satu penyimpanan hanya dicek satu kali dalam satu waktu. Kalau pemeriksaan tiap jam sedang berjalan, **Cek sekarang** menunggu hasilnya. Menyimpan pengaturan, menyelesaikan login, dan **Terima kunci baru** juga menunggu pemeriksaan itu selesai, paling lama satu menit. Di halaman Penyimpanan, tiap penyimpanan menunjukkan modenya, waktu cek terakhir, dan sisa ruangnya. Penyimpanan yang cek terakhirnya gagal bertanda **Gagal dicek**, dengan alasan dan sejak kapan. Halaman penyimpanan itu sendiri, yang dibuka dari **Buka Penyimpanan** di halaman Masalah, menunjukkan hal yang sama, dan admin bisa langsung menekan **Cek sekarang**, **Masuk lagi**, atau **Ubah** di sana. Pengguna lain hanya membaca bahwa penyimpanan itu sedang tidak bisa dihubungi, tanpa alamat, nama user, atau pesan aslinya. Begitu juga di halaman Backup, dan saat mengunduh, mengunggah, atau menghapus file.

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
- Migrasi membuat tabel `backup_places` dan mengisinya dari backup dan salinan kedua yang sudah tercatat, supaya folder backup tetap dikenali setelah rencana, server, atau database-nya dihapus. Backup dari rencana yang dihapus sebelum pembaruan dikenali dari namanya.
- Akses **Lihat dan tulis** yang diberikan sebelum pembaruan kini juga berarti boleh mengunggah dan menghapus file di penyimpanan itu.
- Migrasi membuat tabel `storage_transfers` untuk salinan antar-penyimpanan. Salinan butuh proses keempat, `queue:work --queue=copies`. Docker Compose menyalakannya sendiri. Dengan systemd, pasang `layer8-copies` seperti di [README](../README.md#memperbarui). Proses itu baru dilaporkan berhenti setelah pernah menyala sekali.
- Migrasi mengganti kolom `engine` dan `container` di `backup_plans` dengan `source`, yang menyebut apa yang di-backup, dan menambahkan tabel `file_restores`. Jadwal yang sudah ada tetap mem-backup database yang sama, ke tempat yang sama.
- Variabel lingkungan baru: `RCLONE_PATH`, opsional. `MICROSOFT_TENANT` dari Laravel for Rust ikut dipakai untuk OneDrive, dan defaultnya `common`. Docker Compose meneruskan keduanya dari `.env`.
