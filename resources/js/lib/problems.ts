import { describeValue, labelOfField } from '@/lib/differences';
import { entities } from '@/lib/entities';
import { formatDateTime, formatSize, keyOf, stepNotes } from '@/lib/inventory';
import { hrefOf } from '@/lib/navigation';
import type { AdminProblem, EntityType, Problem } from '@/types/inventory';

interface Text {
    title: string;
    hint: string;
}

/** What the person reading a problem may do, so that a hint never asks them for what they can't. */
export interface Abilities {
    canEdit: boolean;
    canSync: boolean;
}

interface Can {
    sync: boolean;
    check: boolean;
}

type Describe = (label: string, values: Problem['values'], type: EntityType, can: Can) => Text;

const dnsReasons: Record<string, string> = {
    ip_unknown: 'IP itu belum ada di inventaris. Tambahkan IP-nya, atau perbaiki target DNS.',
    ip_decommissioned: 'IP itu sudah dihentikan. Arahkan DNS ke IP yang masih dipakai.',
    ip_unclear:
        'IP itu ada di beberapa network. Masukkan subdomain dan network yang dimaksud ke project klien yang sama.',
    outside_inventory:
        'Nama itu di domain sendiri, tapi belum ada di inventaris. Tambahkan subdomain-nya, atau perbaiki target DNS.',
    subdomain_decommissioned: 'Subdomain itu sudah dihentikan. Arahkan CNAME ke yang masih dipakai.',
    tunnel_missing: 'Tunnel itu sudah tidak ada di Cloudflare, jadi alamat ini mati. Arahkan ke tunnel yang masih ada.',
    tunnel_unknown: 'Tunnel itu milik akun Cloudflare yang belum terhubung, atau tokennya belum boleh membaca tunnel.',
};

const weakReasons: Record<string, string> = {
    tier: 'tier-nya lebih rendah',
    environment: 'bukan environment produksi',
    deprecated: 'akan dihentikan',
    owner: 'belum punya tim pemilik',
};

const tunnelStates: Record<string, string> = {
    down: 'tunnel-nya mati',
    inactive: 'tunnel-nya belum pernah tersambung',
    degraded: 'sebagian sambungan tunnel-nya putus',
};

const spfFaults: Record<string, (detail: string) => string> = {
    repeated: () => 'Ada lebih dari satu, jadi semuanya diabaikan penerima. Gabungkan jadi satu.',
    invalid_term: (detail) =>
        `Bagian “${detail}” membuatnya diabaikan penerima. Kalau itu kode verifikasi, pindahkan ke TXT sendiri.`,
    empty_include: (detail) => `${detail} tidak punya daftar pengirim. Hapus include itu.`,
    too_many_lookups: () => 'Terlalu banyak include. Penerima berhenti membaca setelah 10 pencarian DNS.',
};

const late = (days: Problem['values'][string]) =>
    Number(days) < 0 ? `sudah lewat ${-Number(days)} hari` : `habis dalam ${days} hari`;

const describers: Record<string, Describe> = {
    differs_from_provider: (label, { source, field, recorded, observed }, type, { sync }) =>
        field
            ? {
                  title: `${label}: ${labelOfField(type, String(field))} berbeda dengan ${source}`,
                  hint: `Tercatat ${describeValue(String(field), recorded)}, kenyataannya ${describeValue(String(field), observed)}.`,
              }
            : {
                  title: `${label}: tidak ada di ${source}`,
                  hint: `Hapus atau hentikan juga di sini kalau memang sudah tidak dipakai.${sync ? ' Pilihan lain ada di Sinkronisasi.' : ''}`,
              },
    database_exposed: (label, { database, server, port }) => ({
        title: server ? `${label}: terbuka ke internet` : `${label}: ${database} terbuka ke internet`,
        hint: `${server ? `Port ${port} di ${server} menerima siapa saja.` : 'Siapa saja bisa mencoba masuk.'} Tutup, atau batasi ke alamat yang perlu. Kalau firewall lain sudah membatasinya, centang “Akses dari internet” di “Memang tidak ada”.`,
    }),
    path_incomplete: (label, { note, at }) => ({
        title: `${label}: jalurnya berhenti di ${at}`,
        hint: stepNotes[note as keyof typeof stepNotes],
    }),
    path_loop: (label) => ({ title: `${label}: jalurnya berputar`, hint: 'Periksa CNAME dan aturan hop-nya.' }),
    runs_on_loop: (label, { loop }) => ({
        title: `${label}: berjalan di atas dirinya sendiri`,
        hint: `${loop}. Ubah salah satu “Berjalan di” supaya putarannya terlepas.`,
    }),
    port_mismatch: (label, { target_port, listen_port }) => ({
        title: `${label}: port tujuan tidak cocok`,
        hint: `Aturannya mengirim ke port ${target_port}, tapi workload-nya listen di ${listen_port}.`,
    }),
    duplicate_match: (label, { count }) => ({
        title: `${label}: ada ${count} aturan yang sama`,
        hint: 'Hapus salah satunya, karena hanya satu yang akan dipakai.',
    }),
    prod_workload_unused: (label) => ({
        title: `${label}: workload produksi tidak dipakai subdomain mana pun`,
        hint: 'Catat subdomainnya, DNS-nya, dan aturan hop yang mengarah ke sini. Kalau memang hanya dipakai di dalam, centang “Subdomain” di “Memang tidak ada”.',
    }),
    hop_unused: (label) => ({
        title: `${label}: hop tidak dilewati subdomain mana pun`,
        hint: 'Lengkapi listener, aturan, dan subdomainnya, atau hentikan kalau sudah tidak dipakai.',
    }),
    subdomain_orphan: (label) => ({
        title: `${label}: belum punya domain induk`,
        hint: 'Buka lalu simpan ulang subdomain-nya. Domain induknya akan dibuat otomatis.',
    }),
    dns_missing: (label) => ({
        title: `${label}: aplikasinya ada, tapi DNS-nya belum dicatat`,
        hint: 'Tambahkan DNS record untuk subdomain ini.',
    }),
    dns_dangling: (label, { target, reason }) => ({
        title: `${label} mengarah ke ${target}`,
        hint: dnsReasons[String(reason)],
    }),
    tunnel_down: (label, { status }) => ({
        title: `${label}: ${tunnelStates[String(status)]}`,
        hint:
            status === 'degraded'
                ? 'Masih bisa dibuka. Periksa jaringan server tempat cloudflared berjalan.'
                : 'Alamat yang lewat sini tidak bisa dibuka. Periksa cloudflared di servernya.',
    }),
    dns_without_zone: (label) => ({
        title: `${label}: tidak punya domain induk`,
        hint: 'Perbaiki subdomain-nya dulu.',
    }),
    prod_dns_other_env: (label, { target, server }) => ({
        title: `${label}: subdomain produksi mengarah ke server lain`,
        hint: `${target} adalah IP ${server}, yang bukan server produksi.`,
    }),
    tls_termination_unknown: (label) => ({
        title: `${label}: belum jelas HTTPS-nya dibuka di mana`,
        hint: 'Isi mode HTTPS di hop yang dilewati, atau tambahkan sertifikat di listener-nya.',
    }),
    cert_hostname: (label, { hostnames, missing }) => ({
        title: `${label}: tidak tercakup sertifikat`,
        hint: `Sertifikat di listener itu untuk ${hostnames}, belum untuk ${missing}.`,
    }),
    http_after_tls: (label) => ({
        title: `${label}: trafik diteruskan tanpa enkripsi`,
        hint: 'HTTPS dibuka di sini lalu diteruskan ke port 80 di server lain. Kalau jaringannya memang internal, centang “Enkripsi ke aplikasi” di “Memang tidak ada”.',
    }),
    listen_conflict: (label, { address, count }) => ({
        title: `${label}: ${address} dipakai ${count} workload`,
        hint: 'Dua proses di server yang sama tidak bisa memakai alamat dan port yang sama.',
    }),
    listener_conflict: (label, { address, count }) => ({
        title: `${label}: ${address} dipakai ${count} listener`,
        hint: 'Hapus listener yang dobel.',
    }),
    ip_outside_cidr: (label, { cidr }) => ({
        title: `${label}: di luar network ${cidr}`,
        hint: 'Pilih network yang benar, atau perbaiki CIDR-nya.',
    }),
    ip_used_twice: (label, { other }) => ({
        title: `${label}: alamat ini dipakai dua kali`,
        hint: `${other ?? 'Alamat lain'} sudah ada di tempat yang sama, jadi catatan DNS dan router memakai yang itu. Pilih network atau klien lain untuk salah satunya.`,
    }),
    network_overlap: (label, { other, cidr }) => ({
        title: `${label}: rentangnya bertabrakan dengan ${other ?? 'network lain'}`,
        hint: `Alamat di ${cidr} jadi tidak jelas milik network yang mana. Perbaiki CIDR-nya, atau gabungkan keduanya.`,
    }),
    shared_data: (label) => ({
        title: `${label}: dipakai bersama produksi dan bukan produksi`,
        hint: 'Pisahkan databasenya supaya percobaan di staging tidak merusak data asli.',
    }),
    shared_host: (label) => ({
        title: `${label}: menjalankan produksi dan bukan produksi`,
        hint: 'Beban di staging bisa mengganggu produksi.',
    }),
    tier_inversion: (label, { target, reason }) => ({
        title: `${label}: bergantung pada ${target}`,
        hint: `Aplikasi tier 1 sebaiknya tidak bergantung penuh pada itu, karena ${weakReasons[String(reason)]}.`,
    }),
    spof_instance: (label) => ({
        title: `${label}: hanya satu instance`,
        hint: 'Aplikasi tier 1 ikut mati kalau instance ini mati.',
    }),
    spof_host: (label, { server, instances }) =>
        instances
            ? {
                  title: `${label}: semua instance-nya di satu mesin`,
                  hint: `Ada ${instances} instance, tapi semuanya mati kalau ${server} mati. Pindahkan salah satunya ke mesin lain.`,
              }
            : {
                  title: `${label}: bergantung pada satu server`,
                  hint: `Aplikasi tier 1 ikut mati kalau ${server} mati.`,
              },
    spof_hop: (label, { count, apps }) => ({
        title: `${label}: satu-satunya jalan ke ${count === 1 ? apps : `${count} aplikasi tier 1`}`,
        hint: `Kalau ini mati, ${apps}${Number(count) > 3 ? `, dan ${Number(count) - 3} lainnya` : ''} tidak bisa dibuka. Kalau ada cadangannya, catat semua servernya di “Berjalan di”. Kalau memang cukup satu, centang “Cadangan” di “Memang tidak ada”.`,
    }),
    backup_policy_missing: (label) => ({
        title: `${label}: data produksi belum punya jadwal backup`,
        hint: 'Hubungkan servernya, lalu tambahkan databasenya di halaman Backup.',
    }),
    backup_same_server: (label, { server }) => ({
        title: `${label}: backup-nya di mesin yang sama`,
        hint: `Kalau ${server} rusak, data dan backup-nya hilang bersamaan. Simpan juga di tempat lain, misalnya S3 atau Google Drive. Kalau sudah, catat tempatnya di “Disimpan ke”.`,
    }),
    restore_untested: (label) => ({
        title: `${label}: backup belum pernah diuji`,
        hint: 'Pilih “Coba restore” di halaman Backup, atau catat tanggalnya kalau sudah dicoba sendiri.',
    }),
    restore_stale: (label, { days, max }) => ({
        title: `${label}: uji restore terakhir ${days} hari lalu`,
        hint: `Batasnya ${max} hari. Uji lagi, lalu catat tanggalnya.`,
    }),
    backup_failed: (label, { reason }) => ({ title: `${label}: backup terakhir gagal`, hint: String(reason) }),
    backup_copy_failed: (label, { reason }) => ({
        title: `${label}: salinan kedua backup terakhir gagal`,
        hint: `Backup-nya ada, tapi hanya di satu penyimpanan. ${String(reason)} Perbaiki penyimpanan keduanya, lalu pilih “Cek sekarang” di halaman Backup. Backup berikutnya disalin lagi ke sana.`,
    }),
    backup_overdue: (label, { is_running, since }) =>
        is_running
            ? {
                  title: `${label}: backup-nya tidak selesai-selesai`,
                  hint: `Berjalan sejak ${formatDateTime(String(since))}. Pastikan queue:work jalan di server Layer8.`,
              }
            : {
                  title: `${label}: backup-nya terlambat`,
                  hint: `Yang terakhir dari ${formatDateTime(String(since))}, padahal jadwal berikutnya sudah lewat.`,
              },
    restore_failed: (label, { reason }) => ({ title: `${label}: backup-nya gagal dipulihkan`, hint: String(reason) }),
    not_answering: (label, { reason }) => ({ title: `${label}: mati`, hint: String(reason) }),
    certificate_renewal_due: (label, { days }) => ({
        title: `${label}: SSL-nya ${late(days)}`,
        hint: 'Tidak ada monitor yang membacanya, jadi perpanjang sendiri lalu isi tanggal habis yang baru.',
    }),
    certificate_expiring: (label, { days }) => ({
        title: `${label}: SSL-nya ${late(days)}`,
        hint: 'Biasanya diperpanjang otomatis jauh sebelum ini, jadi cek kenapa kali ini gagal.',
    }),
    refs_decommissioned: (label, { target }) => ({
        title: `${label}: masih memakai ${target} yang sudah dihentikan`,
        hint: 'Ganti dengan yang masih aktif, atau hentikan juga item ini.',
    }),
    pic_inactive: (label, { person }) => ({
        title: `${label}: ${person} sudah tidak aktif`,
        hint: 'Pilih PIC yang baru.',
    }),
    tier1_single_pic: (label, { person }) => ({
        title: `${label}: PIC-nya hanya ${person}`,
        hint: 'Aplikasi tier 1 sebaiknya punya PIC cadangan.',
    }),
    domain_registrar_unknown: (label) => ({
        title: `${label}: registrar belum diketahui`,
        hint: 'Isi di mana domain ini didaftarkan.',
    }),
    domain_dns_host_unknown: (label) => ({
        title: `${label}: tempat mengatur DNS belum diketahui`,
        hint: 'Isi provider DNS-nya.',
    }),
    domain_ns_mismatch: (label, { dns_host, nameservers }) => ({
        title: `${label}: nameserver tidak cocok dengan ${dns_host}`,
        hint: `Nameserver yang tercatat: ${nameservers}.`,
    }),
    nameservers_silent: (label, { nameservers }) => ({
        title: `${label}: nameserver-nya tidak menjawab`,
        hint: `Website dan email domain ini tidak bisa ditemukan. Cek nameserver-nya di registrar${nameservers ? `. Yang tercatat: ${nameservers}` : ''}.`,
    }),
    mail_undeliverable: (label, { host, mailbox }) => ({
        title: `${label}: email tidak bisa masuk`,
        hint: host
            ? `MX-nya mengarah ke ${host}, tapi nama itu tidak punya alamat.`
            : `Belum ada MX, padahal kotak suratnya di ${mailbox}.`,
    }),
    mail_detour: (label, { arrival, mailbox }) => ({
        title: `${label}: email mampir dulu di ${arrival}`,
        hint: mailbox
            ? `Kotak suratnya di ${mailbox}. Arahkan MX langsung ke sana supaya email tidak menunggu diteruskan.`
            : 'Layanan itu hanya meneruskan email. Kalau bisa, arahkan MX langsung ke tempat kotak suratnya.',
    }),
    mail_split: (label, { places }) => ({
        title: `${label}: email masuk ke beberapa tempat`,
        hint: `MX-nya mengarah ke ${places}. Hapus MX yang sudah tidak dipakai supaya tidak ada email yang nyasar.`,
    }),
    mail_server_slow: (label, { host, seconds }) => ({
        title: `${label}: server emailnya lambat menjawab`,
        hint: `Dari Layer8, ${host} butuh ${seconds} detik sebelum mau menerima email. Pengirim lain bisa ikut menunggu.`,
    }),
    spf_broken: (label, { reason, detail }) => ({
        title: `${label}: catatan SPF-nya rusak`,
        hint: spfFaults[String(reason)](String(detail)),
    }),
    spf_missing: (label, { include }) => ({
        title: `${label}: belum punya catatan SPF`,
        hint: `Email keluar mudah dicurigai. Tambahkan TXT “v=spf1 ${include ? `include:${include}` : 'a mx'} ~all”.`,
    }),
    spf_incomplete: (label, { service, include }) => ({
        title: `${label}: SPF belum mengizinkan ${service}`,
        hint: `Email yang dikirim lewat ${service} mudah dicurigai. Tambahkan include:${include} di SPF-nya.`,
    }),
    dkim_missing: (label, { service, key }) => ({
        title: `${label}: DKIM ${service} tidak ditemukan`,
        hint: `Nyalakan DKIM di ${service}. Abaikan kalau nama kuncinya memang bukan “${key}”.`,
    }),
    dmarc_missing: (label) => ({
        title: `${label}: belum punya catatan DMARC`,
        hint: `Tambahkan TXT “v=DMARC1; p=none” di _dmarc.${label}.`,
    }),
    dns_conflict: (label, { count }) => ({
        title: `${label}: ada ${count} pengaturan DNS yang bentrok`,
        hint: 'Biasanya sisa email hosting, padahal kotak suratnya sudah pindah. Aplikasi email jadi salah alamat.',
    }),
    dns_leftover: (label, { count }) => ({
        title: `${label}: ${count} record DNS sudah tidak dipakai`,
        hint: 'Aman dihapus sekaligus.',
    }),
    paid_without_subscription: (label) => ({
        title: `${label}: belum ada langganannya`,
        hint: 'Tambahkan langganannya, atau tandai tidak berlaku kalau memang gratis.',
    }),
    subscription_covers_nothing: (label) => ({
        title: `${label}: belum jelas untuk apa`,
        hint: 'Pilih domain, server, atau item lain yang dibayar dengan langganan ini.',
    }),
    subscription_expiry_unknown: (label) => ({
        title: `${label}: tanggal habis belum diisi`,
        hint: 'Isi tanggalnya supaya masuk ke Segera habis.',
    }),
    subscription_expiry_past: (label, { days }) => ({
        title: `${label}: ${late(days)}`,
        hint: 'Perpanjang, lalu perbarui tanggalnya.',
    }),
    subscription_expiry_critical: (label, { days }) => ({
        title: `${label}: ${late(days)}`,
        hint: 'Perpanjang sekarang.',
    }),
    subscription_expiry: (label, { days }) => ({ title: `${label}: ${late(days)}`, hint: 'Siapkan perpanjangannya.' }),
    subscription_auto_renew: (label, { auto_renew }) => ({
        title: `${label}: perpanjang otomatis ${auto_renew === false ? 'mati' : 'belum diketahui'}`,
        hint: 'Masa berlakunya hampir habis, jadi perpanjang manual atau nyalakan perpanjang otomatis.',
    }),
    subscription_split_missing: (label, { projects }) => ({
        title: `${label}: dipakai ${projects} project tanpa pembagian biaya`,
        hint: 'Isi persen tiap project. Selama kosong, biayanya dibagi rata.',
    }),
    prod_subscription_expiring: (label, { subscription, days }) => ({
        title: `${label}: bergantung pada ${subscription}`,
        hint: `Langganan itu ${late(days)}, dan subdomain produksi ini ikut mati.`,
    }),
    profile_workload: (label) => ({ title: `${label}: belum punya workload`, hint: 'Tambahkan proses yang berjalan.' }),
    profile_listen: (label) => ({
        title: `${label}: port atau socket belum diketahui`,
        hint: 'Isi supaya bisa dicocokkan dengan aturan hop.',
    }),
    profile_runs_on: (label) => ({
        title: `${label}: servernya belum diketahui`,
        hint: 'Pilih server tempatnya berjalan.',
    }),
    profile_owner: (label) => ({ title: `${label}: belum punya tim pemilik`, hint: 'Pilih tim pemiliknya.' }),
    profile_pic: (label) => ({ title: `${label}: belum punya PIC`, hint: 'Pilih orang yang bisa dihubungi.' }),
    profile_data: (label) => ({
        title: `${label}: datanya belum dicatat`,
        hint: 'Pilih database yang dipakai, atau tandai tidak berlaku.',
    }),
    compute_type_unknown: (label) => ({ title: `${label}: jenis host belum diketahui`, hint: 'VPS, VM, atau fisik?' }),
    compute_placement_unknown: (label) => ({
        title: `${label}: lokasinya belum diketahui`,
        hint: 'Isi lokasi sendiri, provider, atau region-nya.',
    }),
    data_stale: (label, { days, is_changed, is_checked, is_monitored, source }, _, can) => ({
        title: source
            ? `${label}: terakhir dibaca dari ${source} ${days} hari lalu`
            : is_monitored
              ? `${label}: terakhir terpantau ${days} hari lalu`
              : is_checked
                ? `${label}: terakhir dicek ${days} hari lalu`
                : is_changed
                  ? `${label}: terakhir diubah ${days} hari lalu`
                  : `${label}: belum dicek selama ${days} hari`,
        hint: staleHint(source ? String(source) : undefined, can),
    }),
    links_stale: (label, { count, max_days }, _, { check }) => ({
        title: `${label}: ${count} hubungan belum dicek lebih dari ${max_days} hari`,
        hint: check
            ? 'Di tab Terkait, pastikan hubungannya masih benar, lalu tekan Semua hubungan sudah dicek.'
            : 'Minta admin memastikan hubungannya masih benar.',
    }),
    project_missing: (label) => ({ title: `${label}: belum masuk project`, hint: 'Pilih project-nya.' }),
};

/** What each kind of problem is called, for a list of them grouped by kind. */
const kindNames: Record<string, string> = {
    differs_from_provider: 'Berbeda dengan di provider',
    database_exposed: 'Database terbuka ke internet',
    path_incomplete: 'Jalur belum lengkap',
    path_loop: 'Jalur berputar',
    runs_on_loop: 'Berjalan di atas dirinya sendiri',
    port_mismatch: 'Port tujuan tidak cocok',
    duplicate_match: 'Aturan hop yang sama',
    prod_workload_unused: 'Workload produksi tidak dipakai',
    hop_unused: 'Hop tidak dilewati',
    subdomain_orphan: 'Subdomain tanpa domain induk',
    dns_missing: 'DNS belum dicatat',
    dns_dangling: 'DNS mengarah ke tempat yang tidak dikenal',
    tunnel_down: 'Tunnel Cloudflare bermasalah',
    dns_without_zone: 'DNS record tanpa domain induk',
    prod_dns_other_env: 'Subdomain produksi mengarah ke server lain',
    tls_termination_unknown: 'Belum jelas HTTPS dibuka di mana',
    cert_hostname: 'Tidak tercakup sertifikat',
    http_after_tls: 'Diteruskan tanpa enkripsi',
    listen_conflict: 'Alamat dipakai beberapa workload',
    listener_conflict: 'Listener dobel',
    ip_outside_cidr: 'IP di luar network-nya',
    ip_used_twice: 'IP dipakai dua kali',
    network_overlap: 'Rentang network bertabrakan',
    shared_data: 'Data dipakai produksi dan bukan produksi',
    shared_host: 'Server menjalankan produksi dan bukan produksi',
    tier_inversion: 'Aplikasi tier 1 bergantung pada yang lebih lemah',
    spof_instance: 'Hanya satu instance',
    spof_host: 'Bergantung pada satu server',
    spof_hop: 'Satu-satunya jalan ke aplikasi tier 1',
    backup_policy_missing: 'Data produksi belum punya jadwal backup',
    backup_same_server: 'Backup di mesin yang sama',
    restore_untested: 'Backup belum pernah diuji',
    restore_stale: 'Uji restore sudah lama',
    backup_failed: 'Backup gagal',
    backup_copy_failed: 'Salinan kedua backup gagal',
    backup_overdue: 'Backup terlambat',
    restore_failed: 'Backup gagal dipulihkan',
    not_answering: 'Mati',
    certificate_renewal_due: 'SSL perlu diperpanjang sendiri',
    certificate_expiring: 'SSL hampir atau sudah habis',
    refs_decommissioned: 'Masih memakai yang sudah dihentikan',
    pic_inactive: 'PIC sudah tidak aktif',
    tier1_single_pic: 'Aplikasi tier 1 dengan satu PIC',
    domain_registrar_unknown: 'Registrar belum diketahui',
    domain_dns_host_unknown: 'Tempat mengatur DNS belum diketahui',
    domain_ns_mismatch: 'Nameserver tidak cocok',
    nameservers_silent: 'Nameserver tidak menjawab',
    mail_undeliverable: 'Email tidak bisa masuk',
    mail_detour: 'Email mampir dulu di tempat lain',
    mail_split: 'Email masuk ke beberapa tempat',
    mail_server_slow: 'Server email lambat menjawab',
    spf_broken: 'Catatan SPF rusak',
    spf_missing: 'Belum punya catatan SPF',
    spf_incomplete: 'SPF belum mengizinkan pengirimnya',
    dkim_missing: 'DKIM tidak ditemukan',
    dmarc_missing: 'Belum punya catatan DMARC',
    dns_conflict: 'Pengaturan DNS bentrok',
    dns_leftover: 'Record DNS yang sudah tidak dipakai',
    paid_without_subscription: 'Belum ada langganannya',
    subscription_covers_nothing: 'Langganan belum jelas untuk apa',
    subscription_expiry_unknown: 'Tanggal habis langganan belum diisi',
    subscription_expiry_past: 'Langganan sudah habis',
    subscription_expiry_critical: 'Langganan habis minggu ini',
    subscription_expiry: 'Langganan segera habis',
    subscription_auto_renew: 'Perpanjang otomatis belum pasti',
    subscription_split_missing: 'Biaya bersama belum dibagi',
    prod_subscription_expiring: 'Produksi bergantung pada langganan yang hampir habis',
    profile_workload: 'Belum punya workload',
    profile_listen: 'Port atau socket belum diketahui',
    profile_runs_on: 'Servernya belum diketahui',
    profile_owner: 'Belum punya tim pemilik',
    profile_pic: 'Belum punya PIC',
    profile_data: 'Datanya belum dicatat',
    compute_type_unknown: 'Jenis host belum diketahui',
    compute_placement_unknown: 'Lokasi server belum diketahui',
    data_stale: 'Data sudah lama tidak dicek',
    links_stale: 'Hubungan sudah lama tidak dicek',
    project_missing: 'Belum masuk project',
    storage_unreachable: 'Penyimpanan backup tidak bisa dihubungi',
    storage_nearly_full: 'Penyimpanan backup hampir penuh',
};

export const kindNameOf = (code: string) => kindNames[code] ?? code;

function staleHint(source: string | undefined, { sync, check }: Can): string {
    if (source && sync) {
        return check
            ? `Cek koneksi ${source} di Sinkronisasi, atau pastikan datanya masih benar lalu tekan Sudah dicek.`
            : `Cek koneksi ${source} di Sinkronisasi.`;
    }

    return check
        ? 'Pastikan datanya masih benar, lalu tekan Sudah dicek.'
        : 'Minta admin memastikan datanya masih benar.';
}

export function describeProblem(problem: Problem, { canEdit, canSync }: Abilities): Text {
    const { code, entity, label, host, values, has_hidden_cause, is_unchangeable } = problem;
    const name = host && code !== 'dns_dangling' ? host : label;
    const can = { sync: canSync, check: canEdit && !is_unchangeable };

    if (has_hidden_cause) {
        return { title: `${name}: ada masalah karena item klien lain`, hint: 'Minta admin memeriksanya.' };
    }

    return describers[code]?.(name, values, entity.entity_type, can) ?? { title: label, hint: code };
}

/** Words for a problem apart from the inventory, which only admins read, in those of the problems of its items where there are some. */
export function describeAdminProblem({ code, label, values }: AdminProblem): Text {
    switch (code) {
        case 'storage_unreachable':
            return {
                title: `${label}: tidak bisa dihubungi`,
                hint: `Gagal dicek sejak ${formatDateTime(String(values.since))}: ${values.reason}`,
            };
        case 'storage_nearly_full':
            return {
                title: `${label}: hampir penuh`,
                hint: `${values.used_percent}% terpakai, tinggal ${formatSize(Number(values.free))} dari ${formatSize(Number(values.total))}${values.read_at ? ` (per ${formatDateTime(String(values.read_at))})` : ''}.`,
            };
        default:
            return describers[code](label, values, 'data_store', { sync: true, check: true });
    }
}

/** What to fill in or correct, for the problems that are about one field of an item. */
const fieldsToFix: Record<string, string> = {
    certificate_renewal_due: 'expires_at',
    compute_placement_unknown: 'site',
    compute_type_unknown: 'host_type',
    dns_dangling: 'target',
    domain_dns_host_unknown: 'dns_hosted_at',
    domain_ns_mismatch: 'nameservers',
    domain_registrar_unknown: 'registered_at',
    http_after_tls: 'tls_mode',
    ip_outside_cidr: 'network_id',
    ip_used_twice: 'network_id',
    network_overlap: 'cidr',
    pic_inactive: 'assigned_to',
    port_mismatch: 'target_port',
    profile_data: 'binds_to',
    profile_listen: 'listen_port',
    profile_owner: 'owned_by',
    profile_pic: 'assigned_to',
    profile_runs_on: 'runs_on',
    runs_on_loop: 'runs_on',
    project_missing: 'belongs_to_project',
    restore_stale: 'last_restore_test',
    spof_hop: 'runs_on',
    subdomain_orphan: 'hostname',
    subscription_auto_renew: 'auto_renew',
    subscription_covers_nothing: 'covers',
    subscription_expiry_unknown: 'expires_on',
    subscription_split_missing: 'belongs_to_project',
    tier1_single_pic: 'assigned_to',
};

interface NextStep {
    label: string;
    href: string;
}

const edit =
    (field: string) =>
    ({ entity }: Problem) => ({
        label: 'Perbaiki',
        href: `${hrefOf(entity)}&edit&focus=${field}`,
    });
const seeStatus = ({ entity }: Problem) => ({ label: 'Lihat status', href: `/monitors?entity=${keyOf(entity)}` });
const seeMail = ({ entity }: Problem) => ({ label: 'Lihat rute email', href: `/mail-checks?domain=${entity.id}` });
const tidyDns = ({ entity }: Problem) => ({ label: 'Rapikan DNS', href: `/zone-checks?domain=${entity.id}` });
const seePath = ({ entity }: Problem) => ({ label: 'Lihat jalur', href: hrefOf(entity) });
const seeLinks = ({ entity }: Problem) => ({ label: 'Buka', href: `${hrefOf(entity)}&tab=related` });
const seeBackups = () => ({ label: 'Buka Backup', href: '/backups' });
const add = (type: EntityType, query: string) => ({
    label: `Tambah ${entities[type].label}`,
    href: `${entities[type].path}?add&${query}`,
});

const nextSteps: Record<string, (problem: Problem) => NextStep> = {
    backup_failed: seeBackups,
    backup_copy_failed: seeBackups,
    backup_overdue: seeBackups,
    backup_policy_missing: seeBackups,
    backup_same_server: (problem) => (problem.values.is_planned ? seeBackups() : edit('backup_target')(problem)),
    certificate_expiring: seeStatus,
    dkim_missing: seeMail,
    dmarc_missing: tidyDns,
    dns_conflict: tidyDns,
    dns_leftover: tidyDns,
    dns_missing: ({ entity }) => add('dns_record', `subdomain_id=${entity.id}`),
    links_stale: seeLinks,
    mail_detour: seeMail,
    mail_server_slow: seeMail,
    mail_split: tidyDns,
    mail_undeliverable: seeMail,
    nameservers_silent: seeMail,
    not_answering: seeStatus,
    path_incomplete: seePath,
    path_loop: seePath,
    paid_without_subscription: ({ entity }) => add('subscription', `covers=${keyOf(entity)}`),
    profile_workload: ({ entity }) => add('workload', `deployment_id=${entity.id}`),
    restore_failed: seeBackups,
    restore_untested: seeBackups,
    spf_broken: tidyDns,
    spf_incomplete: tidyDns,
    spf_missing: tidyDns,
};

/** Where to go to settle a problem. */
export function nextStepOf(problem: Problem): NextStep {
    const { code, entity, values } = problem;
    const field = fieldsToFix[code];

    // These aren't mistakes in what was recorded, but something that nobody has let Layer8 read yet...
    if (values.reason === 'tunnel_unknown' || values.note === 'tunnel_rules_unknown') {
        return { label: 'Buka Sinkronisasi', href: '/syncs' };
    }

    if (field) {
        return edit(field)(problem);
    }

    return nextSteps[code]?.(problem) ?? { label: 'Buka', href: hrefOf(entity) };
}
