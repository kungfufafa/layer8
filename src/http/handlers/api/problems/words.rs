//! What Masalah says about each problem, as `resources/js/lib/problems.ts` says it to someone who only
//! reads. `tests/snapshots/problem_words.json` holds examples that both of them must say alike.

use laravel::numeric::Decimal;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde_json::{Map, Value};

use crate::graph::ProblemCode;
use crate::models::EntityType;

pub struct Words {
    pub title: String,
    pub text: String,
}

/// The words of a problem of an item.
pub fn of(
    code: ProblemCode,
    kind: EntityType,
    label: &str,
    host: Option<&str>,
    values: &Map<String, Value>,
    has_hidden_cause: bool,
) -> Words {
    let name = match host {
        Some(host) if code != ProblemCode::DnsDangling => host,
        _ => label,
    };
    if has_hidden_cause {
        return words(
            format!("{name}: ada masalah karena item klien lain"),
            "Minta admin memeriksanya.",
        );
    }

    describe(
        code,
        name,
        &Told(values),
        kind,
        Can {
            sync: false,
            check: false,
        },
    )
}

/// The words of a problem of the installation itself, which only admins read.
pub fn of_installation(code: ProblemCode, label: &str, values: &Map<String, Value>) -> Words {
    let told = Told(values);
    match code {
        ProblemCode::StorageUnreachable => words(
            format!("{label}: tidak bisa dihubungi"),
            format!("Gagal dicek sejak {}: {}", told.time("since"), told.text("reason")),
        ),
        ProblemCode::StorageNearlyFull => {
            let read_at = match told.is_filled("read_at") {
                true => format!(" (per {})", told.time("read_at")),
                false => String::new(),
            };
            words(
                format!("{label}: hampir penuh"),
                format!(
                    "{}% terpakai, tinggal {} dari {}{read_at}.",
                    told.text("used_percent"),
                    size(told.number("free")),
                    size(told.number("total")),
                ),
            )
        }
        code => describe(
            code,
            label,
            &told,
            EntityType::DataStore,
            Can {
                sync: true,
                check: true,
            },
        ),
    }
}

struct Can {
    sync: bool,
    check: bool,
}

fn words(title: impl Into<String>, text: impl Into<String>) -> Words {
    Words {
        title: title.into(),
        text: text.into(),
    }
}

fn describe(code: ProblemCode, label: &str, told: &Told, kind: EntityType, can: Can) -> Words {
    use ProblemCode::*;

    let t = |name: &str| told.text(name);
    match code {
        DiffersFromProvider => match told.is_filled("field") {
            true => {
                let field = t("field");
                words(
                    format!("{label}: {} berbeda dengan {}", field_label(kind, &field), t("source")),
                    format!(
                        "Tercatat {}, kenyataannya {}.",
                        value_of(&field, told.get("recorded")),
                        value_of(&field, told.get("observed")),
                    ),
                )
            }
            false => words(
                format!("{label}: tidak ada di {}", t("source")),
                format!(
                    "Hapus atau hentikan juga di sini kalau memang sudah tidak dipakai.{}",
                    if can.sync {
                        " Pilihan lain ada di Sinkronisasi."
                    } else {
                        ""
                    },
                ),
            ),
        },
        DatabaseExposed => {
            let server = told.is_filled("server");
            words(
                match server {
                    true => format!("{label}: terbuka ke internet"),
                    false => format!("{label}: {} terbuka ke internet", t("database")),
                },
                format!(
                    "{} Tutup, atau batasi ke alamat yang perlu. Kalau firewall lain sudah membatasinya, centang “Akses dari internet” di “Memang tidak ada”.",
                    match server {
                        true => format!("Port {} di {} menerima siapa saja.", t("port"), t("server")),
                        false => "Siapa saja bisa mencoba masuk.".to_owned(),
                    },
                ),
            )
        }
        PathIncomplete => words(
            format!("{label}: jalurnya berhenti di {}", t("at")),
            step_note(&t("note")),
        ),
        PathLoop => words(
            format!("{label}: jalurnya berputar"),
            "Periksa CNAME dan aturan hop-nya.",
        ),
        RunsOnLoop => words(
            format!("{label}: berjalan di atas dirinya sendiri"),
            format!(
                "{}. Ubah salah satu “Berjalan di” supaya putarannya terlepas.",
                t("loop")
            ),
        ),
        PortMismatch => words(
            format!("{label}: port tujuan tidak cocok"),
            format!(
                "Aturannya mengirim ke port {}, tapi workload-nya listen di {}.",
                t("target_port"),
                t("listen_port"),
            ),
        ),
        DuplicateMatch => words(
            format!("{label}: ada {} aturan yang sama", t("count")),
            "Hapus salah satunya, karena hanya satu yang akan dipakai.",
        ),
        ProdWorkloadUnused => words(
            format!("{label}: workload produksi tidak dipakai subdomain mana pun"),
            "Catat subdomainnya, DNS-nya, dan aturan hop yang mengarah ke sini. Kalau memang hanya dipakai di dalam, centang “Subdomain” di “Memang tidak ada”.",
        ),
        HopUnused => words(
            format!("{label}: hop tidak dilewati subdomain mana pun"),
            "Lengkapi listener, aturan, dan subdomainnya, atau hentikan kalau sudah tidak dipakai.",
        ),
        SubdomainOrphan => words(
            format!("{label}: belum punya domain induk"),
            "Buka lalu simpan ulang subdomain-nya. Domain induknya akan dibuat otomatis.",
        ),
        DnsMissing => words(
            format!("{label}: aplikasinya ada, tapi DNS-nya belum dicatat"),
            "Tambahkan DNS record untuk subdomain ini.",
        ),
        DnsDangling => words(format!("{label} mengarah ke {}", t("target")), dns_reason(&t("reason"))),
        TunnelDown => {
            let status = t("status");
            words(
                format!("{label}: {}", tunnel_state(&status)),
                match status.as_str() {
                    "degraded" => "Masih bisa dibuka. Periksa jaringan server tempat cloudflared berjalan.",
                    _ => "Alamat yang lewat sini tidak bisa dibuka. Periksa cloudflared di servernya.",
                },
            )
        }
        DnsWithoutZone => words(
            format!("{label}: tidak punya domain induk"),
            "Perbaiki subdomain-nya dulu.",
        ),
        ProdDnsOtherEnv => words(
            format!("{label}: subdomain produksi mengarah ke server lain"),
            format!("{} adalah IP {}, yang bukan server produksi.", t("target"), t("server")),
        ),
        TlsTerminationUnknown => words(
            format!("{label}: belum jelas HTTPS-nya dibuka di mana"),
            "Isi mode HTTPS di hop yang dilewati, atau tambahkan sertifikat di listener-nya.",
        ),
        CertHostname => words(
            format!("{label}: tidak tercakup sertifikat"),
            format!(
                "Sertifikat di listener itu untuk {}, belum untuk {}.",
                t("hostnames"),
                t("missing"),
            ),
        ),
        HttpAfterTls => words(
            format!("{label}: trafik diteruskan tanpa enkripsi"),
            "HTTPS dibuka di sini lalu diteruskan ke port 80 di server lain. Kalau jaringannya memang internal, centang “Enkripsi ke aplikasi” di “Memang tidak ada”.",
        ),
        ListenConflict => words(
            format!("{label}: {} dipakai {} workload", t("address"), t("count")),
            "Dua proses di server yang sama tidak bisa memakai alamat dan port yang sama.",
        ),
        ListenerConflict => words(
            format!("{label}: {} dipakai {} listener", t("address"), t("count")),
            "Hapus listener yang dobel.",
        ),
        IpOutsideCidr => words(
            format!("{label}: di luar network {}", t("cidr")),
            "Pilih network yang benar, atau perbaiki CIDR-nya.",
        ),
        IpUsedTwice => words(
            format!("{label}: alamat ini dipakai dua kali"),
            format!(
                "{} sudah ada di tempat yang sama, jadi catatan DNS dan router memakai yang itu. Pilih network atau klien lain untuk salah satunya.",
                told.text_or("other", "Alamat lain"),
            ),
        ),
        NetworkOverlap => words(
            format!(
                "{label}: rentangnya bertabrakan dengan {}",
                told.text_or("other", "network lain")
            ),
            format!(
                "Alamat di {} jadi tidak jelas milik network yang mana. Perbaiki CIDR-nya, atau gabungkan keduanya.",
                t("cidr"),
            ),
        ),
        SharedData => words(
            format!("{label}: dipakai bersama produksi dan bukan produksi"),
            "Pisahkan databasenya supaya percobaan di staging tidak merusak data asli.",
        ),
        SharedHost => words(
            format!("{label}: menjalankan produksi dan bukan produksi"),
            "Beban di staging bisa mengganggu produksi.",
        ),
        TierInversion => words(
            format!("{label}: bergantung pada {}", t("target")),
            format!(
                "Aplikasi tier 1 sebaiknya tidak bergantung penuh pada itu, karena {}.",
                weak_reason(&t("reason")),
            ),
        ),
        SpofInstance => words(
            format!("{label}: hanya satu instance"),
            "Aplikasi tier 1 ikut mati kalau instance ini mati.",
        ),
        SpofHost => match told.is_filled("instances") {
            true => words(
                format!("{label}: semua instance-nya di satu mesin"),
                format!(
                    "Ada {} instance, tapi semuanya mati kalau {} mati. Pindahkan salah satunya ke mesin lain.",
                    t("instances"),
                    t("server"),
                ),
            ),
            false => words(
                format!("{label}: bergantung pada satu server"),
                format!("Aplikasi tier 1 ikut mati kalau {} mati.", t("server")),
            ),
        },
        SpofHop => {
            let count = told.number("count");
            let more = match count > 3.0 {
                true => format!(", dan {} lainnya", js_number(count - 3.0)),
                false => String::new(),
            };
            words(
                match told.get("count").and_then(Value::as_f64) == Some(1.0) {
                    true => format!("{label}: satu-satunya jalan ke {}", t("apps")),
                    false => format!("{label}: satu-satunya jalan ke {} aplikasi tier 1", t("count")),
                },
                format!(
                    "Kalau ini mati, {}{more} tidak bisa dibuka. Kalau ada cadangannya, catat semua servernya di “Berjalan di”. Kalau memang cukup satu, centang “Cadangan” di “Memang tidak ada”.",
                    t("apps"),
                ),
            )
        }
        BackupPolicyMissing => words(
            format!("{label}: data produksi belum punya jadwal backup"),
            "Hubungkan servernya, lalu tambahkan databasenya di halaman Backup.",
        ),
        BackupSameServer => words(
            format!("{label}: backup-nya di mesin yang sama"),
            format!(
                "Kalau {} rusak, data dan backup-nya hilang bersamaan. Simpan juga di tempat lain, misalnya S3 atau Google Drive. Kalau sudah, catat tempatnya di “Disimpan ke”.",
                t("server"),
            ),
        ),
        RestoreUntested => words(
            format!("{label}: backup belum pernah diuji"),
            "Pilih “Coba restore” di halaman Backup, atau catat tanggalnya kalau sudah dicoba sendiri.",
        ),
        RestoreStale => words(
            format!("{label}: uji restore terakhir {} hari lalu", t("days")),
            format!("Batasnya {} hari. Uji lagi, lalu catat tanggalnya.", t("max")),
        ),
        BackupFailed => words(format!("{label}: backup terakhir gagal"), t("reason")),
        BackupCopyFailed => words(
            format!("{label}: salinan kedua backup terakhir gagal"),
            format!(
                "Backup-nya ada, tapi hanya di satu penyimpanan. {} Perbaiki penyimpanan keduanya, lalu pilih “Cek sekarang” di halaman Backup. Backup berikutnya disalin lagi ke sana.",
                t("reason"),
            ),
        ),
        BackupOverdue => match told.is_filled("is_running") {
            true => words(
                format!("{label}: backup-nya tidak selesai-selesai"),
                format!(
                    "Berjalan sejak {}. Pastikan queue:work jalan di server Layer8.",
                    told.time("since"),
                ),
            ),
            false => words(
                format!("{label}: backup-nya terlambat"),
                format!(
                    "Yang terakhir dari {}, padahal jadwal berikutnya sudah lewat.",
                    told.time("since"),
                ),
            ),
        },
        RestoreFailed => words(format!("{label}: backup-nya gagal dipulihkan"), t("reason")),
        NotAnswering => words(format!("{label}: mati"), t("reason")),
        CertificateRenewalDue => words(
            format!("{label}: SSL-nya {}", late(told)),
            "Tidak ada monitor yang membacanya, jadi perpanjang sendiri lalu isi tanggal habis yang baru.",
        ),
        CertificateExpiring => words(
            format!("{label}: SSL-nya {}", late(told)),
            "Biasanya diperpanjang otomatis jauh sebelum ini, jadi cek kenapa kali ini gagal.",
        ),
        RefsDecommissioned => words(
            format!("{label}: masih memakai {} yang sudah dihentikan", t("target")),
            "Ganti dengan yang masih aktif, atau hentikan juga item ini.",
        ),
        PicInactive => words(
            format!("{label}: {} sudah tidak aktif", t("person")),
            "Pilih PIC yang baru.",
        ),
        Tier1SinglePic => words(
            format!("{label}: PIC-nya hanya {}", t("person")),
            "Aplikasi tier 1 sebaiknya punya PIC cadangan.",
        ),
        DomainRegistrarUnknown => words(
            format!("{label}: registrar belum diketahui"),
            "Isi di mana domain ini didaftarkan.",
        ),
        DomainDnsHostUnknown => words(
            format!("{label}: tempat mengatur DNS belum diketahui"),
            "Isi provider DNS-nya.",
        ),
        DomainNsMismatch => words(
            format!("{label}: nameserver tidak cocok dengan {}", t("dns_host")),
            format!("Nameserver yang tercatat: {}.", t("nameservers")),
        ),
        NameserversSilent => words(
            format!("{label}: nameserver-nya tidak menjawab"),
            format!(
                "Website dan email domain ini tidak bisa ditemukan. Cek nameserver-nya di registrar{}.",
                match told.is_filled("nameservers") {
                    true => format!(". Yang tercatat: {}", t("nameservers")),
                    false => String::new(),
                },
            ),
        ),
        MailUndeliverable => words(
            format!("{label}: email tidak bisa masuk"),
            match told.is_filled("host") {
                true => format!("MX-nya mengarah ke {}, tapi nama itu tidak punya alamat.", t("host")),
                false => format!("Belum ada MX, padahal kotak suratnya di {}.", t("mailbox")),
            },
        ),
        MailDetour => words(
            format!("{label}: email mampir dulu di {}", t("arrival")),
            match told.is_filled("mailbox") {
                true => format!(
                    "Kotak suratnya di {}. Arahkan MX langsung ke sana supaya email tidak menunggu diteruskan.",
                    t("mailbox"),
                ),
                false => {
                    "Layanan itu hanya meneruskan email. Kalau bisa, arahkan MX langsung ke tempat kotak suratnya."
                        .to_owned()
                }
            },
        ),
        MailSplit => words(
            format!("{label}: email masuk ke beberapa tempat"),
            format!(
                "MX-nya mengarah ke {}. Hapus MX yang sudah tidak dipakai supaya tidak ada email yang nyasar.",
                t("places"),
            ),
        ),
        MailServerSlow => words(
            format!("{label}: server emailnya lambat menjawab"),
            format!(
                "Dari Layer8, {} butuh {} detik sebelum mau menerima email. Pengirim lain bisa ikut menunggu.",
                t("host"),
                t("seconds"),
            ),
        ),
        SpfBroken => words(
            format!("{label}: catatan SPF-nya rusak"),
            spf_fault(&t("reason"), &t("detail")),
        ),
        SpfMissing => words(
            format!("{label}: belum punya catatan SPF"),
            format!(
                "Email keluar mudah dicurigai. Tambahkan TXT “v=spf1 {} ~all”.",
                match told.is_filled("include") {
                    true => format!("include:{}", t("include")),
                    false => "a mx".to_owned(),
                },
            ),
        ),
        SpfIncomplete => words(
            format!("{label}: SPF belum mengizinkan {}", t("service")),
            format!(
                "Email yang dikirim lewat {} mudah dicurigai. Tambahkan include:{} di SPF-nya.",
                t("service"),
                t("include"),
            ),
        ),
        DkimMissing => words(
            format!("{label}: DKIM {} tidak ditemukan", t("service")),
            format!(
                "Nyalakan DKIM di {}. Abaikan kalau nama kuncinya memang bukan “{}”.",
                t("service"),
                t("key"),
            ),
        ),
        DmarcMissing => words(
            format!("{label}: belum punya catatan DMARC"),
            format!("Tambahkan TXT “v=DMARC1; p=none” di _dmarc.{label}."),
        ),
        DnsConflict => words(
            format!("{label}: ada {} pengaturan DNS yang bentrok", t("count")),
            "Biasanya sisa email hosting, padahal kotak suratnya sudah pindah. Aplikasi email jadi salah alamat.",
        ),
        DnsLeftover => words(
            format!("{label}: {} record DNS sudah tidak dipakai", t("count")),
            "Aman dihapus sekaligus.",
        ),
        PaidWithoutSubscription => words(
            format!("{label}: belum ada langganannya"),
            "Tambahkan langganannya, atau tandai tidak berlaku kalau memang gratis.",
        ),
        SubscriptionCoversNothing => words(
            format!("{label}: belum jelas untuk apa"),
            "Pilih domain, server, atau item lain yang dibayar dengan langganan ini.",
        ),
        SubscriptionExpiryUnknown => words(
            format!("{label}: tanggal habis belum diisi"),
            "Isi tanggalnya supaya masuk ke Segera habis.",
        ),
        SubscriptionExpiryPast => words(
            format!("{label}: {}", late(told)),
            "Perpanjang, lalu perbarui tanggalnya.",
        ),
        SubscriptionExpiryCritical => words(format!("{label}: {}", late(told)), "Perpanjang sekarang."),
        SubscriptionExpiry => words(format!("{label}: {}", late(told)), "Siapkan perpanjangannya."),
        SubscriptionAutoRenew => words(
            format!(
                "{label}: perpanjang otomatis {}",
                match told.get("auto_renew") == Some(&Value::Bool(false)) {
                    true => "mati",
                    false => "belum diketahui",
                },
            ),
            "Masa berlakunya hampir habis, jadi perpanjang manual atau nyalakan perpanjang otomatis.",
        ),
        SubscriptionSplitMissing => words(
            format!("{label}: dipakai {} project tanpa pembagian biaya", t("projects")),
            "Isi persen tiap project. Selama kosong, biayanya dibagi rata.",
        ),
        ProdSubscriptionExpiring => words(
            format!("{label}: bergantung pada {}", t("subscription")),
            format!("Langganan itu {}, dan subdomain produksi ini ikut mati.", late(told)),
        ),
        ProfileWorkload => words(
            format!("{label}: belum punya workload"),
            "Tambahkan proses yang berjalan.",
        ),
        ProfileListen => words(
            format!("{label}: port atau socket belum diketahui"),
            "Isi supaya bisa dicocokkan dengan aturan hop.",
        ),
        ProfileRunsOn => words(
            format!("{label}: servernya belum diketahui"),
            "Pilih server tempatnya berjalan.",
        ),
        ProfileOwner => words(format!("{label}: belum punya tim pemilik"), "Pilih tim pemiliknya."),
        ProfilePic => words(format!("{label}: belum punya PIC"), "Pilih orang yang bisa dihubungi."),
        ProfileData => words(
            format!("{label}: datanya belum dicatat"),
            "Pilih database yang dipakai, atau tandai tidak berlaku.",
        ),
        ComputeTypeUnknown => words(format!("{label}: jenis host belum diketahui"), "VPS, VM, atau fisik?"),
        ComputePlacementUnknown => words(
            format!("{label}: lokasinya belum diketahui"),
            "Isi lokasi sendiri, provider, atau region-nya.",
        ),
        DataStale => {
            let days = t("days");
            let source = told.is_filled("source").then(|| t("source"));
            let title = match &source {
                Some(source) => format!("{label}: terakhir dibaca dari {source} {days} hari lalu"),
                None if told.is_filled("is_monitored") => format!("{label}: terakhir terpantau {days} hari lalu"),
                None if told.is_filled("is_checked") => format!("{label}: terakhir dicek {days} hari lalu"),
                None if told.is_filled("is_changed") => format!("{label}: terakhir diubah {days} hari lalu"),
                None => format!("{label}: belum dicek selama {days} hari"),
            };
            words(title, stale_hint(source.as_deref(), &can))
        }
        LinksStale => words(
            format!(
                "{label}: {} hubungan belum dicek lebih dari {} hari",
                t("count"),
                t("max_days"),
            ),
            match can.check {
                true => "Di tab Terkait, pastikan hubungannya masih benar, lalu tekan Semua hubungan sudah dicek.",
                false => "Minta admin memastikan hubungannya masih benar.",
            },
        ),
        ProjectMissing => words(format!("{label}: belum masuk project"), "Pilih project-nya."),
        StorageUnreachable | StorageNearlyFull => words(
            label,
            serde_json::to_value(code)
                .ok()
                .and_then(|code| code.as_str().map(str::to_owned))
                .unwrap_or_default(),
        ),
    }
}

fn stale_hint(source: Option<&str>, can: &Can) -> String {
    match (source, can.sync, can.check) {
        (Some(source), true, true) => {
            format!("Cek koneksi {source} di Sinkronisasi, atau pastikan datanya masih benar lalu tekan Sudah dicek.")
        }
        (Some(source), true, false) => format!("Cek koneksi {source} di Sinkronisasi."),
        (_, _, true) => "Pastikan datanya masih benar, lalu tekan Sudah dicek.".to_owned(),
        (_, _, false) => "Minta admin memastikan datanya masih benar.".to_owned(),
    }
}

fn late(told: &Told) -> String {
    let days = told.number("days");
    match days < 0.0 {
        true => format!("sudah lewat {} hari", js_number(-days)),
        false => format!("habis dalam {} hari", told.text("days")),
    }
}

fn dns_reason(reason: &str) -> &'static str {
    match reason {
        "ip_unknown" => "IP itu belum ada di inventaris. Tambahkan IP-nya, atau perbaiki target DNS.",
        "ip_decommissioned" => "IP itu sudah dihentikan. Arahkan DNS ke IP yang masih dipakai.",
        "ip_unclear" => {
            "IP itu ada di beberapa network. Masukkan subdomain dan network yang dimaksud ke project klien yang sama."
        }
        "outside_inventory" => {
            "Nama itu di domain sendiri, tapi belum ada di inventaris. Tambahkan subdomain-nya, atau perbaiki target DNS."
        }
        "subdomain_decommissioned" => "Subdomain itu sudah dihentikan. Arahkan CNAME ke yang masih dipakai.",
        "tunnel_missing" => {
            "Tunnel itu sudah tidak ada di Cloudflare, jadi alamat ini mati. Arahkan ke tunnel yang masih ada."
        }
        "tunnel_unknown" => {
            "Tunnel itu milik akun Cloudflare yang belum terhubung, atau tokennya belum boleh membaca tunnel."
        }
        _ => "undefined",
    }
}

fn weak_reason(reason: &str) -> &'static str {
    match reason {
        "tier" => "tier-nya lebih rendah",
        "environment" => "bukan environment produksi",
        "deprecated" => "akan dihentikan",
        "owner" => "belum punya tim pemilik",
        _ => "undefined",
    }
}

fn tunnel_state(status: &str) -> &'static str {
    match status {
        "down" => "tunnel-nya mati",
        "inactive" => "tunnel-nya belum pernah tersambung",
        "degraded" => "sebagian sambungan tunnel-nya putus",
        _ => "undefined",
    }
}

fn spf_fault(reason: &str, detail: &str) -> String {
    match reason {
        "repeated" => "Ada lebih dari satu, jadi semuanya diabaikan penerima. Gabungkan jadi satu.".to_owned(),
        "invalid_term" => format!(
            "Bagian “{detail}” membuatnya diabaikan penerima. Kalau itu kode verifikasi, pindahkan ke TXT sendiri."
        ),
        "empty_include" => format!("{detail} tidak punya daftar pengirim. Hapus include itu."),
        "too_many_lookups" => "Terlalu banyak include. Penerima berhenti membaca setelah 10 pencarian DNS.".to_owned(),
        _ => String::new(),
    }
}

fn step_note(note: &str) -> &'static str {
    match note {
        "dns_unknown" => "DNS record-nya belum dicatat.",
        "cname_outside_inventory" => "CNAME ini mengarah ke nama di luar inventaris.",
        "cname_loop" => "CNAME-nya berputar balik.",
        "ip_not_in_inventory" => "IP ini belum ada di inventaris.",
        "ip_unclear" => {
            "IP ini ada di beberapa network. Masukkan subdomain dan network-nya ke project klien yang sama."
        }
        "no_listener" => "Belum ada listener di IP ini.",
        "no_matching_rule" => "Belum ada aturan untuk host ini.",
        "rule_without_target" => "Aturannya belum punya tujuan.",
        "hop_loop" => "Trafiknya berputar balik ke hop yang sama.",
        "route_unknown" => "Dicocokkan dari nama aplikasi. Rute ke sini belum dicatat.",
        "server_unknown" => "Servernya belum dicatat.",
        "tunnel_unknown" => "Tunnel ini tidak ada di akun Cloudflare yang terhubung.",
        "tunnel_rules_unknown" => {
            "Tujuannya diatur di server tunnel itu. Hubungkan servernya lewat SSH supaya terbaca."
        }
        "tunnel_host_unknown" => {
            "Belum diketahui tunnel ini berjalan di server mana. Hubungkan servernya lewat SSH, atau isi “Berjalan di” pada tunnel-nya."
        }
        "forward_target_unknown" => {
            "Router meneruskannya ke alamat lokal ini, tapi belum ada server dengan alamat itu. Hubungkan servernya lewat SSH, atau akun Proxmox-nya."
        }
        _ => "",
    }
}

/// How the form of an item calls the field that a provider says otherwise.
fn field_label(kind: EntityType, field: &str) -> String {
    let label = match (kind, field) {
        (_, "nameservers") => "Nameserver",
        (EntityType::Domain | EntityType::Subscription, "expires_on") => "Habis pada",
        (_, "auto_renew") => "Perpanjang otomatis",
        (_, "price") => "Harga per siklus",
        (_, "billing_cycle") => "Siklus bayar",
        (EntityType::Subscription, "provider_ref") => "Nomor pelanggan",
        (EntityType::ComputeNode, "provider_ref") => "ID di provider",
        (EntityType::Subscription, "covers") => "Untuk",
        (_, "name") => "Nama",
        (EntityType::ComputeNode, "recorded_public_ip") => "IP publik",
        (EntityType::ComputeNode, "provider_id") => "Provider",
        (EntityType::DnsRecord, "target") => "Target",
        (EntityType::DnsRecord, "proxied") => "Lewat proxy Cloudflare",
        (EntityType::Hop, "tls_mode") => "HTTPS",
        (EntityType::Hop, "config_location") => "Lokasi konfigurasi",
        (EntityType::HopRule, "target_port") => "Port tujuan",
        (EntityType::HopRule, "target_workload_id") => "Teruskan ke workload",
        (EntityType::HopListener, "ip_id") => "IP",
        (EntityType::App, "framework_kind") => "Framework",
        (EntityType::Workload, "runtime_kind") => "Runtime",
        (_, "lifecycle") => "Status",
        (_, "notes") => "Catatan",
        (_, "tags") => "Tag",
        (_, "service") => "Tujuan",
        (_, "tunnel_id") => "ID tunnel",
        (_, field) => field,
    };

    label.to_owned()
}

/// A recorded or observed value as the page shows it.
fn value_of(field: &str, value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "belum diisi".to_owned(),
        Some(Value::Bool(yes)) => if *yes { "Ya" } else { "Tidak" }.to_owned(),
        Some(value) => match field {
            "expires_on" => date(&js_text(Some(value))),
            "price" => {
                let text = js_text(Some(value));
                let mut parts = text.split(' ');
                let currency = parts.next().unwrap_or_default();
                money(parts.next().unwrap_or_default(), currency)
            }
            "billing_cycle" => match value {
                Value::Number(_) => format!("{} bulan", js_text(Some(value))),
                _ => billing_cycle(&js_text(Some(value))),
            },
            _ => js_text(Some(value)),
        },
    }
}

fn billing_cycle(cycle: &str) -> String {
    match cycle {
        "monthly" => "Bulanan",
        "quarterly" => "Per 3 bulan",
        "yearly" => "Tahunan",
        "multi_year" => "Beberapa tahun",
        "usage_based" => "Sesuai pemakaian",
        "free" => "Gratis",
        "one_time" => "Sekali bayar",
        other => other,
    }
    .to_owned()
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Agu", "Sep", "Okt", "Nov", "Des",
];

/// A day as `Intl.DateTimeFormat('id', { dateStyle: 'medium' })` writes it.
fn date(text: &str) -> String {
    match text.get(..10).and_then(|day| day.parse::<Date>().ok()) {
        Some(day) => format!("{} {} {}", day.day(), MONTHS[day.month() as usize - 1], day.year()),
        None => "Invalid Date".to_owned(),
    }
}

/// A moment in UTC, as the page writes it in the browser's own zone.
fn time(text: &str) -> String {
    match text.parse::<Timestamp>().ok().and_then(|time| time.in_tz("UTC").ok()) {
        Some(time) => format!(
            "{} {} {}, {:02}.{:02}",
            time.day(),
            MONTHS[time.month() as usize - 1],
            time.year(),
            time.hour(),
            time.minute(),
        ),
        None => "Invalid Date".to_owned(),
    }
}

/// An amount as `Intl.NumberFormat('id', { style: 'currency' })` writes it, for the currencies in use.
fn money(amount: &str, currency: &str) -> String {
    let (symbol, digits) = match currency {
        "IDR" => ("Rp\u{a0}", 0),
        "JPY" => ("JP¥", 0),
        "USD" => ("US$", 2),
        "EUR" => ("€", 2),
        "GBP" => ("£", 2),
        "AUD" => ("AU$", 2),
        "CAD" => ("CA$", 2),
        "HKD" => ("HK$", 2),
        "CNY" => ("CN¥", 2),
        _ => ("", 2),
    };
    let Ok(amount) = amount.parse::<Decimal>() else {
        return format!("{currency} {amount}");
    };
    let rounded = amount.round(digits);
    let number = match rounded.is_integer() {
        true => grouped(&rounded.round(0).to_string(), None),
        false => {
            let text = rounded.with_scale(digits).to_string();
            let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
            grouped(whole, Some(fraction))
        }
    };

    match symbol {
        "" => format!("{currency}\u{a0}{number}"),
        symbol => format!("{symbol}{number}"),
    }
}

/// Bytes as the page writes a size, from KB up.
fn size(bytes: f64) -> String {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    let mut size = bytes / 1024.0;
    let mut unit = 0;
    while size >= 1000.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    let digits = if size < 10.0 { 1 } else { 0 };
    let rounded = format!("{size}")
        .parse::<Decimal>()
        .map(|size| size.round(digits).normalized());
    let number = match rounded {
        Ok(rounded) => {
            let text = rounded.to_string();
            match text.split_once('.') {
                Some((whole, fraction)) => grouped(whole, Some(fraction)),
                None => grouped(&text, None),
            }
        }
        Err(_) => js_number(size),
    };

    format!("{number} {}", UNITS[unit])
}

/// Digits with dots between thousands and a comma before the fraction, as Indonesian writes numbers.
fn grouped(whole: &str, fraction: Option<&str>) -> String {
    let (sign, digits) = whole.strip_prefix('-').map_or(("", whole), |digits| ("-", digits));
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push('.');
        }
        out.push(digit);
    }

    match fraction {
        Some(fraction) if !fraction.is_empty() => format!("{sign}{out},{fraction}"),
        _ => format!("{sign}{out}"),
    }
}

/// The values of a problem, read as JavaScript reads them in a template.
struct Told<'a>(&'a Map<String, Value>);

impl Told<'_> {
    fn get(&self, name: &str) -> Option<&Value> {
        self.0.get(name)
    }

    fn text(&self, name: &str) -> String {
        js_text(self.get(name))
    }

    fn text_or(&self, name: &str, fallback: &str) -> String {
        match self.get(name) {
            None | Some(Value::Null) => fallback.to_owned(),
            value => js_text(value),
        }
    }

    fn time(&self, name: &str) -> String {
        time(&self.text(name))
    }

    fn number(&self, name: &str) -> f64 {
        match self.get(name) {
            Some(Value::Number(number)) => number.as_f64().unwrap_or(f64::NAN),
            Some(Value::String(text)) => text.trim().parse().unwrap_or(f64::NAN),
            Some(Value::Bool(yes)) => f64::from(u8::from(*yes)),
            Some(Value::Null) => 0.0,
            _ => f64::NAN,
        }
    }

    /// Whether JavaScript takes it as true.
    fn is_filled(&self, name: &str) -> bool {
        match self.get(name) {
            None | Some(Value::Null) => false,
            Some(Value::Bool(yes)) => *yes,
            Some(Value::Number(number)) => number.as_f64().is_some_and(|number| number != 0.0),
            Some(Value::String(text)) => !text.is_empty(),
            Some(_) => true,
        }
    }
}

fn js_text(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_owned(),
        Some(Value::Null) => "null".to_owned(),
        Some(Value::Bool(yes)) => yes.to_string(),
        Some(Value::Number(number)) => match number.as_i64() {
            Some(whole) => whole.to_string(),
            None => number.as_f64().map_or_else(|| number.to_string(), js_number),
        },
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(values)) => values
            .iter()
            .map(|value| match value {
                Value::Null => String::new(),
                value => js_text(Some(value)),
            })
            .collect::<Vec<_>>()
            .join(","),
        Some(Value::Object(_)) => "[object Object]".to_owned(),
    }
}

fn js_number(number: f64) -> String {
    if number.is_finite() && number.fract() == 0.0 && number.abs() < 1e21 {
        format!("{}", number as i64)
    } else {
        format!("{number}")
    }
}
