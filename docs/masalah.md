# Masalah dan cara menyelesaikannya

Setiap masalah di halaman Masalah, dan di `/api/v1/problems`, punya kode. Bagian ini menjelaskan tiap kode dengan contoh kata-kata yang muncul, termasuk petunjuk penyelesaiannya. Tautan `runbook` di jawaban API langsung menuju bagian kodenya.

Contoh di sini ditulis untuk orang yang hanya membaca. Di halaman Masalah, petunjuknya bisa sedikit berbeda sesuai hak Anda, misalnya “tekan Sudah dicek” untuk orang yang boleh mengubah item.

Masalah karena item klien lain yang tidak Anda lihat selalu berbunyi “<nama>: ada masalah karena item klien lain”, dengan petunjuk “Minta admin memeriksanya.”, apa pun kodenya.

## Langganan dan masa berlaku

### `subscription_expiry_past`

- **Hosting Contoh: sudah lewat 3 hari** Perpanjang, lalu perbarui tanggalnya.

### `subscription_expiry_critical`

- **Hosting Contoh: habis dalam 5 hari** Perpanjang sekarang.

### `subscription_expiry`

- **Hosting Contoh: habis dalam 20 hari** Siapkan perpanjangannya.

### `subscription_auto_renew`

- **Domain contoh.id: perpanjang otomatis mati** Masa berlakunya hampir habis, jadi perpanjang manual atau nyalakan perpanjang otomatis.
- **Domain contoh.id: perpanjang otomatis belum diketahui** Masa berlakunya hampir habis, jadi perpanjang manual atau nyalakan perpanjang otomatis.

### `prod_subscription_expiring`

- **app.contoh.id: bergantung pada Domain contoh.id** Langganan itu habis dalam 4 hari, dan subdomain produksi ini ikut mati.

### `certificate_expiring`

- **app.contoh.id: SSL-nya habis dalam 6 hari** Biasanya diperpanjang otomatis jauh sebelum ini, jadi cek kenapa kali ini gagal.

### `certificate_renewal_due`

- **contoh.id: SSL-nya sudah lewat 2 hari** Tidak ada monitor yang membacanya, jadi perpanjang sendiri lalu isi tanggal habis yang baru.

### `paid_without_subscription`

- **web-1: belum ada langganannya** Tambahkan langganannya, atau tandai tidak berlaku kalau memang gratis.

### `subscription_covers_nothing`

- **Hosting Contoh: belum jelas untuk apa** Pilih domain, server, atau item lain yang dibayar dengan langganan ini.

### `subscription_expiry_unknown`

- **Hosting Contoh: tanggal habis belum diisi** Isi tanggalnya supaya masuk ke Segera habis.

### `subscription_split_missing`

- **Hosting Contoh: dipakai 3 project tanpa pembagian biaya** Isi persen tiap project. Selama kosong, biayanya dibagi rata.

## DNS dan domain

### `dns_missing`

- **app.contoh.id: aplikasinya ada, tapi DNS-nya belum dicatat** Tambahkan DNS record untuk subdomain ini.

### `dns_dangling`

- **app.contoh.id A mengarah ke 203.0.113.99** IP itu belum ada di inventaris. Tambahkan IP-nya, atau perbaiki target DNS.
- **app.contoh.id A mengarah ke 203.0.113.99** IP itu sudah dihentikan. Arahkan DNS ke IP yang masih dipakai.
- **app.contoh.id A mengarah ke 203.0.113.99** IP itu ada di beberapa network. Masukkan subdomain dan network yang dimaksud ke project klien yang sama.
- **app.contoh.id A mengarah ke 203.0.113.99** Nama itu di domain sendiri, tapi belum ada di inventaris. Tambahkan subdomain-nya, atau perbaiki target DNS.
- **app.contoh.id A mengarah ke 203.0.113.99** Subdomain itu sudah dihentikan. Arahkan CNAME ke yang masih dipakai.
- **app.contoh.id A mengarah ke 203.0.113.99** Tunnel itu sudah tidak ada di Cloudflare, jadi alamat ini mati. Arahkan ke tunnel yang masih ada.
- **app.contoh.id A mengarah ke 203.0.113.99** Tunnel itu milik akun Cloudflare yang belum terhubung, atau tokennya belum boleh membaca tunnel.

### `dns_without_zone`

- **app.contoh.id A: tidak punya domain induk** Perbaiki subdomain-nya dulu.

### `subdomain_orphan`

- **app.contoh.id: belum punya domain induk** Buka lalu simpan ulang subdomain-nya. Domain induknya akan dibuat otomatis.

### `prod_dns_other_env`

- **app.contoh.id: subdomain produksi mengarah ke server lain** 203.0.113.20 adalah IP staging-1, yang bukan server produksi.

### `domain_ns_mismatch`

- **contoh.id: nameserver tidak cocok dengan Cloudflare** Nameserver yang tercatat: ns1.example.com, ns2.example.com.

### `nameservers_silent`

- **contoh.id: nameserver-nya tidak menjawab** Website dan email domain ini tidak bisa ditemukan. Cek nameserver-nya di registrar. Yang tercatat: ns1.example.com, ns2.example.com.
- **contoh.id: nameserver-nya tidak menjawab** Website dan email domain ini tidak bisa ditemukan. Cek nameserver-nya di registrar.

### `dns_conflict`

- **contoh.id: ada 3 pengaturan DNS yang bentrok** Biasanya sisa email hosting, padahal kotak suratnya sudah pindah. Aplikasi email jadi salah alamat.

### `dns_leftover`

- **contoh.id: 2 record DNS sudah tidak dipakai** Aman dihapus sekaligus.

### `domain_registrar_unknown`

- **contoh.id: registrar belum diketahui** Isi di mana domain ini didaftarkan.

### `domain_dns_host_unknown`

- **contoh.id: tempat mengatur DNS belum diketahui** Isi provider DNS-nya.

## Email

### `mail_undeliverable`

- **contoh.id: email tidak bisa masuk** MX-nya mengarah ke mail.contoh.id, tapi nama itu tidak punya alamat.
- **contoh.id: email tidak bisa masuk** Belum ada MX, padahal kotak suratnya di Google Workspace.

### `spf_broken`

- **contoh.id: catatan SPF-nya rusak** Ada lebih dari satu, jadi semuanya diabaikan penerima. Gabungkan jadi satu.
- **contoh.id: catatan SPF-nya rusak** Bagian “google-site-verification=abc” membuatnya diabaikan penerima. Kalau itu kode verifikasi, pindahkan ke TXT sendiri.
- **contoh.id: catatan SPF-nya rusak** _spf.contoh.net tidak punya daftar pengirim. Hapus include itu.
- **contoh.id: catatan SPF-nya rusak** Terlalu banyak include. Penerima berhenti membaca setelah 10 pencarian DNS.

### `mail_detour`

- **contoh.id: email mampir dulu di ImprovMX** Kotak suratnya di Google Workspace. Arahkan MX langsung ke sana supaya email tidak menunggu diteruskan.
- **contoh.id: email mampir dulu di ImprovMX** Layanan itu hanya meneruskan email. Kalau bisa, arahkan MX langsung ke tempat kotak suratnya.

### `mail_split`

- **contoh.id: email masuk ke beberapa tempat** MX-nya mengarah ke Google Workspace dan Zoho Mail. Hapus MX yang sudah tidak dipakai supaya tidak ada email yang nyasar.

### `mail_server_slow`

- **contoh.id: server emailnya lambat menjawab** Dari Layer8, mx.contoh.id butuh 7.5 detik sebelum mau menerima email. Pengirim lain bisa ikut menunggu.
- **contoh.id: server emailnya lambat menjawab** Dari Layer8, mx.contoh.id butuh 12 detik sebelum mau menerima email. Pengirim lain bisa ikut menunggu.

### `spf_missing`

- **contoh.id: belum punya catatan SPF** Email keluar mudah dicurigai. Tambahkan TXT “v=spf1 include:_spf.google.com ~all”.
- **contoh.id: belum punya catatan SPF** Email keluar mudah dicurigai. Tambahkan TXT “v=spf1 a mx ~all”.

### `spf_incomplete`

- **contoh.id: SPF belum mengizinkan Mailgun** Email yang dikirim lewat Mailgun mudah dicurigai. Tambahkan include:mailgun.org di SPF-nya.

### `dkim_missing`

- **contoh.id: DKIM Google Workspace tidak ditemukan** Nyalakan DKIM di Google Workspace. Abaikan kalau nama kuncinya memang bukan “google”.

### `dmarc_missing`

- **contoh.id: belum punya catatan DMARC** Tambahkan TXT “v=DMARC1; p=none” di _dmarc.contoh.id.

## Jalur ke aplikasi

### `path_loop`

- **app.contoh.id: jalurnya berputar** Periksa CNAME dan aturan hop-nya.
- **www.contoh.id: jalurnya berputar** Periksa CNAME dan aturan hop-nya.

### `path_incomplete`

- **app.contoh.id: jalurnya berhenti di 203.0.113.10** DNS record-nya belum dicatat.
- **app.contoh.id: jalurnya berhenti di 203.0.113.10** CNAME ini mengarah ke nama di luar inventaris.
- **app.contoh.id: jalurnya berhenti di 203.0.113.10** CNAME-nya berputar balik.
- **app.contoh.id: jalurnya berhenti di 203.0.113.10** IP ini belum ada di inventaris.
- **app.contoh.id: jalurnya berhenti di 203.0.113.10** IP ini ada di beberapa network. Masukkan subdomain dan network-nya ke project klien yang sama.
- **app.contoh.id: jalurnya berhenti di 203.0.113.10** Belum ada listener di IP ini.
- **app.contoh.id: jalurnya berhenti di 203.0.113.10** Belum ada aturan untuk host ini.
- **app.contoh.id: jalurnya berhenti di 203.0.113.10** Aturannya belum punya tujuan.
- **app.contoh.id: jalurnya berhenti di 203.0.113.10** Trafiknya berputar balik ke hop yang sama.
- **app.contoh.id: jalurnya berhenti di 203.0.113.10** Dicocokkan dari nama aplikasi. Rute ke sini belum dicatat.
- **app.contoh.id: jalurnya berhenti di 203.0.113.10** Servernya belum dicatat.
- **app.contoh.id: jalurnya berhenti di 203.0.113.10** Tunnel ini tidak ada di akun Cloudflare yang terhubung.
- **app.contoh.id: jalurnya berhenti di 203.0.113.10** Tujuannya diatur di server tunnel itu. Hubungkan servernya lewat SSH supaya terbaca.
- **app.contoh.id: jalurnya berhenti di 203.0.113.10** Belum diketahui tunnel ini berjalan di server mana. Hubungkan servernya lewat SSH, atau isi “Berjalan di” pada tunnel-nya.
- **app.contoh.id: jalurnya berhenti di 203.0.113.10** Router meneruskannya ke alamat lokal ini, tapi belum ada server dengan alamat itu. Hubungkan servernya lewat SSH, atau akun Proxmox-nya.

### `port_mismatch`

- **app.contoh.id → web: port tujuan tidak cocok** Aturannya mengirim ke port 8080, tapi workload-nya listen di 3000.

### `duplicate_match`

- **nginx :443: ada 2 aturan yang sama** Hapus salah satunya, karena hanya satu yang akan dipakai.

### `listener_conflict`

- **web-1: 0.0.0.0:443 dipakai 2 listener** Hapus listener yang dobel.

### `listen_conflict`

- **web-1: 127.0.0.1:3000 dipakai 3 workload** Dua proses di server yang sama tidak bisa memakai alamat dan port yang sama.

### `tunnel_down`

- **tunnel kantor: tunnel-nya mati** Alamat yang lewat sini tidak bisa dibuka. Periksa cloudflared di servernya.
- **tunnel kantor: tunnel-nya belum pernah tersambung** Alamat yang lewat sini tidak bisa dibuka. Periksa cloudflared di servernya.
- **tunnel kantor: sebagian sambungan tunnel-nya putus** Masih bisa dibuka. Periksa jaringan server tempat cloudflared berjalan.

### `tls_termination_unknown`

- **app.contoh.id: belum jelas HTTPS-nya dibuka di mana** Isi mode HTTPS di hop yang dilewati, atau tambahkan sertifikat di listener-nya.

### `cert_hostname`

- **app.contoh.id: tidak tercakup sertifikat** Sertifikat di listener itu untuk contoh.id, www.contoh.id, belum untuk app.contoh.id.

### `http_after_tls`

- **nginx depan: trafik diteruskan tanpa enkripsi** HTTPS dibuka di sini lalu diteruskan ke port 80 di server lain. Kalau jaringannya memang internal, centang “Enkripsi ke aplikasi” di “Memang tidak ada”.

### `not_answering`

- **app.contoh.id: mati** Tidak menjawab dalam 10 detik.

### `prod_workload_unused`

- **portal web: workload produksi tidak dipakai subdomain mana pun** Catat subdomainnya, DNS-nya, dan aturan hop yang mengarah ke sini. Kalau memang hanya dipakai di dalam, centang “Subdomain” di “Memang tidak ada”.

### `hop_unused`

- **nginx lama: hop tidak dilewati subdomain mana pun** Lengkapi listener, aturan, dan subdomainnya, atau hentikan kalau sudah tidak dipakai.

## Jaringan

### `database_exposed`

- **db utama: terbuka ke internet** Port 5432 di db-1 menerima siapa saja. Tutup, atau batasi ke alamat yang perlu. Kalau firewall lain sudah membatasinya, centang “Akses dari internet” di “Memang tidak ada”.
- **db utama: MySQL terbuka ke internet** Siapa saja bisa mencoba masuk. Tutup, atau batasi ke alamat yang perlu. Kalau firewall lain sudah membatasinya, centang “Akses dari internet” di “Memang tidak ada”.

### `ip_outside_cidr`

- **10.0.1.5: di luar network 10.0.0.0/24** Pilih network yang benar, atau perbaiki CIDR-nya.

### `ip_used_twice`

- **10.0.0.5: alamat ini dipakai dua kali** 10.0.0.5 (LAN kantor) sudah ada di tempat yang sama, jadi catatan DNS dan router memakai yang itu. Pilih network atau klien lain untuk salah satunya.
- **10.0.0.5: alamat ini dipakai dua kali** Alamat lain sudah ada di tempat yang sama, jadi catatan DNS dan router memakai yang itu. Pilih network atau klien lain untuk salah satunya.

### `network_overlap`

- **LAN kantor: rentangnya bertabrakan dengan LAN gudang** Alamat di 10.0.0.0/16 jadi tidak jelas milik network yang mana. Perbaiki CIDR-nya, atau gabungkan keduanya.
- **LAN kantor: rentangnya bertabrakan dengan network lain** Alamat di 10.0.0.0/16 jadi tidak jelas milik network yang mana. Perbaiki CIDR-nya, atau gabungkan keduanya.

## Ketergantungan dan cadangan

### `runs_on_loop`

- **vm-1: berjalan di atas dirinya sendiri** vm-1 → host-1 → vm-1. Ubah salah satu “Berjalan di” supaya putarannya terlepas.

### `refs_decommissioned`

- **portal web: masih memakai db-lama yang sudah dihentikan** Ganti dengan yang masih aktif, atau hentikan juga item ini.

### `shared_data`

- **db utama: dipakai bersama produksi dan bukan produksi** Pisahkan databasenya supaya percobaan di staging tidak merusak data asli.

### `shared_host`

- **web-1: menjalankan produksi dan bukan produksi** Beban di staging bisa mengganggu produksi.

### `tier_inversion`

- **Portal produksi: bergantung pada Redis** Aplikasi tier 1 sebaiknya tidak bergantung penuh pada itu, karena tier-nya lebih rendah.
- **Portal produksi: bergantung pada Redis** Aplikasi tier 1 sebaiknya tidak bergantung penuh pada itu, karena bukan environment produksi.
- **Portal produksi: bergantung pada Redis** Aplikasi tier 1 sebaiknya tidak bergantung penuh pada itu, karena akan dihentikan.
- **Portal produksi: bergantung pada Redis** Aplikasi tier 1 sebaiknya tidak bergantung penuh pada itu, karena belum punya tim pemilik.

### `spof_instance`

- **Portal produksi: hanya satu instance** Aplikasi tier 1 ikut mati kalau instance ini mati.

### `spof_host`

- **Portal produksi: semua instance-nya di satu mesin** Ada 3 instance, tapi semuanya mati kalau web-1 mati. Pindahkan salah satunya ke mesin lain.
- **Portal produksi: bergantung pada satu server** Aplikasi tier 1 ikut mati kalau web-1 mati.

### `spof_hop`

- **nginx depan: satu-satunya jalan ke Portal** Kalau ini mati, Portal tidak bisa dibuka. Kalau ada cadangannya, catat semua servernya di “Berjalan di”. Kalau memang cukup satu, centang “Cadangan” di “Memang tidak ada”.
- **nginx depan: satu-satunya jalan ke 5 aplikasi tier 1** Kalau ini mati, Portal, Toko, Blog, dan 2 lainnya tidak bisa dibuka. Kalau ada cadangannya, catat semua servernya di “Berjalan di”. Kalau memang cukup satu, centang “Cadangan” di “Memang tidak ada”.

### `pic_inactive`

- **Portal produksi: PIC lama sudah tidak aktif** Pilih PIC yang baru.

### `tier1_single_pic`

- **Portal produksi: PIC-nya hanya PIC utama** Aplikasi tier 1 sebaiknya punya PIC cadangan.

## Backup

### `backup_policy_missing`

- **db utama: data produksi belum punya jadwal backup** Hubungkan servernya, lalu tambahkan databasenya di halaman Backup.

### `backup_same_server`

- **db utama: backup-nya di mesin yang sama** Kalau db-1 rusak, data dan backup-nya hilang bersamaan. Simpan juga di tempat lain, misalnya S3 atau Google Drive. Kalau sudah, catat tempatnya di “Disimpan ke”.

### `restore_untested`

- **db utama: backup belum pernah diuji** Pilih “Coba restore” di halaman Backup, atau catat tanggalnya kalau sudah dicoba sendiri.

### `restore_stale`

- **db utama: uji restore terakhir 120 hari lalu** Batasnya 90 hari. Uji lagi, lalu catat tanggalnya.

### `backup_failed`

- **db utama: backup terakhir gagal** Koneksi ke database ditolak.
- **Layer8: backup terakhir gagal** Kuota habis.

### `backup_copy_failed`

- **db utama: salinan kedua backup terakhir gagal** Backup-nya ada, tapi hanya di satu penyimpanan. Kuota penyimpanan habis. Perbaiki penyimpanan keduanya, lalu pilih “Cek sekarang” di halaman Backup. Backup berikutnya disalin lagi ke sana.

### `backup_overdue`

- **db utama: backup-nya tidak selesai-selesai** Berjalan sejak 14 Jan 2026, 22.05. Pastikan queue:work jalan di server Layer8.
- **db utama: backup-nya terlambat** Yang terakhir dari 14 Jan 2026, 22.05, padahal jadwal berikutnya sudah lewat.
- **Layer8: backup-nya terlambat** Yang terakhir dari 14 Jan 2026, 22.05, padahal jadwal berikutnya sudah lewat.

### `restore_failed`

- **db utama: backup-nya gagal dipulihkan** Berkasnya rusak.

## Penyimpanan backup

### `storage_unreachable`

- **S3 kantor: tidak bisa dihubungi** Gagal dicek sejak 14 Jan 2026, 22.05: Kunci aksesnya ditolak.

### `storage_nearly_full`

- **S3 kantor: hampir penuh** 93% terpakai, tinggal 7 GB dari 100 GB (per 14 Jan 2026, 22.05).
- **NAS: hampir penuh** 97% terpakai, tinggal 500 MB dari 15 TB.

## Data yang belum lengkap atau lama

### `differs_from_provider`

- **web-1: tidak ada di Hetzner** Hapus atau hentikan juga di sini kalau memang sudah tidak dipakai.
- **contoh: Nameserver berbeda dengan Cloudflare** Tercatat ns1.example.com, ns2.example.com, kenyataannya ns1.other.net.
- **contoh: Habis pada berbeda dengan Cloudflare** Tercatat 1 Mar 2026, kenyataannya 1 Mar 2027.
- **contoh: Perpanjang otomatis berbeda dengan Cloudflare** Tercatat Ya, kenyataannya Tidak.
- **contoh: Harga per siklus berbeda dengan Cloudflare** Tercatat Rp 150.000, kenyataannya Rp 175.000.
- **contoh: Harga per siklus berbeda dengan Cloudflare** Tercatat US$12,50, kenyataannya US$14.
- **contoh: Siklus bayar berbeda dengan Cloudflare** Tercatat Bulanan, kenyataannya Tahunan.
- **contoh: Siklus bayar berbeda dengan Cloudflare** Tercatat 3 bulan, kenyataannya 12 bulan.
- **contoh: Habis pada berbeda dengan Cloudflare** Tercatat 1 Feb 2026, kenyataannya belum diisi.
- **contoh: Nomor pelanggan berbeda dengan Cloudflare** Tercatat C-1001, kenyataannya C-1002.
- **contoh: Untuk berbeda dengan Cloudflare** Tercatat web-1, kenyataannya web-2.
- **contoh: Nama berbeda dengan Cloudflare** Tercatat web-1, kenyataannya web-01.
- **contoh: IP publik berbeda dengan Cloudflare** Tercatat 203.0.113.10, kenyataannya 203.0.113.11.
- **contoh: ID di provider berbeda dengan Cloudflare** Tercatat 1001, kenyataannya 1002.
- **contoh: Provider berbeda dengan Cloudflare** Tercatat Hetzner, kenyataannya DigitalOcean.
- **contoh: Catatan berbeda dengan Cloudflare** Tercatat lama, kenyataannya baru.

Bidang lain diceritakan dengan cara yang sama.

### `profile_workload`

- **Portal produksi: belum punya workload** Tambahkan proses yang berjalan.

### `profile_listen`

- **portal web: port atau socket belum diketahui** Isi supaya bisa dicocokkan dengan aturan hop.

### `profile_runs_on`

- **portal web: servernya belum diketahui** Pilih server tempatnya berjalan.

### `profile_owner`

- **Portal produksi: belum punya tim pemilik** Pilih tim pemiliknya.

### `profile_pic`

- **Portal produksi: belum punya PIC** Pilih orang yang bisa dihubungi.

### `profile_data`

- **Portal produksi: datanya belum dicatat** Pilih database yang dipakai, atau tandai tidak berlaku.

### `compute_type_unknown`

- **web-1: jenis host belum diketahui** VPS, VM, atau fisik?

### `compute_placement_unknown`

- **web-1: lokasinya belum diketahui** Isi lokasi sendiri, provider, atau region-nya.

### `data_stale`

- **web-1: terakhir dibaca dari Hetzner 40 hari lalu** Minta admin memastikan datanya masih benar.
- **web-1: terakhir terpantau 40 hari lalu** Minta admin memastikan datanya masih benar.
- **web-1: terakhir dicek 40 hari lalu** Minta admin memastikan datanya masih benar.
- **web-1: terakhir diubah 40 hari lalu** Minta admin memastikan datanya masih benar.
- **web-1: belum dicek selama 40 hari** Minta admin memastikan datanya masih benar.

### `links_stale`

- **Portal produksi: 4 hubungan belum dicek lebih dari 90 hari** Minta admin memastikan hubungannya masih benar.

### `project_missing`

- **web-1: belum masuk project** Pilih project-nya.
