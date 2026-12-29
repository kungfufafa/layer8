use app::sources::{ZoneLine, read_zone_file};
use laravel::testing::prelude::*;

fn records(lines: &[ZoneLine]) -> Vec<(usize, &str, &str, &str)> {
    lines
        .iter()
        .map(|line| {
            let record = &line.record;
            (
                line.number,
                record.name.as_str(),
                record.record_type.as_str(),
                record.content.as_str(),
            )
        })
        .collect()
}

#[test]
fn reads_a_zone_as_bind_writes_it() {
    let zone = r#"$ORIGIN example.com.
$TTL 1h
@       IN  SOA ns1.example.com. hostmaster.example.com. (
                2026122701 ; serial
                7200       ; refresh
                3600       ; retry
                1209600    ; expire
                3600 )     ; minimum
        IN  NS  ns1
        IN  NS  ns2.example.net.
        IN  MX  10 mail
@       300 IN A 192.0.2.10
www         CNAME @
mail    IN 600 A 192.0.2.20
ipv6        AAAA 2001:DB8::1
_sip._tcp   SRV 10 60 5060 sip
@           CAA 0 issue "letsencrypt.org"
@           TXT "v=spf1 include:_spf.example.net ~all"
long        TXT ( "first part, "
                  "second part" )
quote       TXT "say \"hi\"\059 then go"
$ORIGIN dev.example.com.
api         A 192.0.2.30
"#;

    let lines = read_zone_file(zone, None).unwrap();

    assert_eq!(
        records(&lines),
        [
            (
                3,
                "example.com",
                "SOA",
                "ns1.example.com. hostmaster.example.com. 2026122701 7200 3600 1209600 3600"
            ),
            (9, "example.com", "NS", "ns1.example.com"),
            (10, "example.com", "NS", "ns2.example.net"),
            (11, "example.com", "MX", "10 mail.example.com"),
            (12, "example.com", "A", "192.0.2.10"),
            (13, "www.example.com", "CNAME", "example.com"),
            (14, "mail.example.com", "A", "192.0.2.20"),
            (15, "ipv6.example.com", "AAAA", "2001:db8::1"),
            (16, "_sip._tcp.example.com", "SRV", "10 60 5060 sip.example.com"),
            (17, "example.com", "CAA", "0 issue letsencrypt.org"),
            (18, "example.com", "TXT", "v=spf1 include:_spf.example.net ~all"),
            (19, "long.example.com", "TXT", "first part, second part"),
            (21, "quote.example.com", "TXT", "say \"hi\"; then go"),
            (23, "api.dev.example.com", "A", "192.0.2.30"),
        ]
    );
    assert_eq!(lines[3].record.ttl, Some(3_600));
    assert_eq!(lines[4].record.ttl, Some(300));
    assert_eq!(lines[6].record.ttl, Some(600));
}

#[laravel::test]
async fn reads_what_cloudflare_exports(_app: Application) {
    let zone = ";;
;; Domain:     example.co.id.
;; Exported:   2026-12-20 03:14:15
;;
;; This file is intended for use for informational and archival
;; purposes ONLY and MUST be edited before use on a production
;; DNS server.
;;

;; SOA Record
example.co.id\t3600\tIN\tSOA\tkim.ns.cloudflare.com. dns.cloudflare.com. 2049012345 10000 2400 604800 3600

;; NS Records
example.co.id.\t86400\tIN\tNS\tkim.ns.cloudflare.com.
example.co.id.\t86400\tIN\tNS\tlou.ns.cloudflare.com.

;; A Records
example.co.id.\t1\tIN\tA\t203.0.113.5 ; cf_tags=cf-proxied:true
portal.example.co.id.\t1\tIN\tA\t203.0.113.6 ; cf_tags=cf-proxied:false

;; CNAME Records
www.example.co.id.\t1\tIN\tCNAME\texample.co.id. ; cf_tags=cf-proxied:true

;; MX Records
example.co.id.\t1\tIN\tMX\t1 smtp.google.com.

;; TXT Records
example.co.id.\t1\tIN\tTXT\t\"google-site-verification=abc123\"
";

    let lines = read_zone_file(zone, None).unwrap_err();

    assert!(lines.starts_with("Baris 11: Isi domain"), "{lines}");

    let lines = read_zone_file(zone, Some("example.co.id")).unwrap();

    assert_eq!(
        records(&lines)[1..],
        [
            (14, "example.co.id", "NS", "kim.ns.cloudflare.com"),
            (15, "example.co.id", "NS", "lou.ns.cloudflare.com"),
            (18, "example.co.id", "A", "203.0.113.5"),
            (19, "portal.example.co.id", "A", "203.0.113.6"),
            (22, "www.example.co.id", "CNAME", "example.co.id"),
            (25, "example.co.id", "MX", "1 smtp.google.com"),
            (28, "example.co.id", "TXT", "google-site-verification=abc123"),
        ]
    );
    assert_eq!(lines[3].record.proxied, Some(true));
    assert_eq!(lines[4].record.proxied, Some(false));
    assert_eq!(lines[5].record.proxied, Some(true));
    assert_eq!(lines[6].record.proxied, None);
}

#[test]
fn reads_what_cpanel_exports() {
    let zone = "; cPanel first:110.0.24 (update_time):1766800000 Cpanel::ZoneFile::VERSION:1.3 hostname:server.hosting.example latest:110.0.24
; Zone file for toko.example
$TTL 14400
toko.example.\t86400\tIN\tSOA\tns1.hosting.example.\tadmin.hosting.example.\t(
\t\t\t\t\t\t2026122703 ;Serial Number
\t\t\t\t\t\t3600 ;refresh
\t\t\t\t\t\t7200 ;retry
\t\t\t\t\t\t1209600 ;expire
\t\t\t\t\t\t86400 ;minimum
\t)
toko.example.\t86400\tIN\tNS\tns1.hosting.example.
toko.example.\t14400\tIN\tA\t198.51.100.40
localhost\t14400\tIN\tA\t127.0.0.1
toko.example.\t14400\tIN\tMX\t0\ttoko.example.
mail\t14400\tIN\tCNAME\ttoko.example.
www\t14400\tIN\tCNAME\ttoko.example.
ftp\t14400\tIN\tA\t198.51.100.40
default._domainkey\t14400\tIN\tTXT\t( \"v=DKIM1; k=rsa; \" \"p=MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEA\" )
_dmarc\t14400\tIN\tTXT\t\"v=DMARC1; p=none;\"
";

    let lines = read_zone_file(zone, Some("toko.example")).unwrap();

    assert_eq!(
        records(&lines)[1..],
        [
            (11, "toko.example", "NS", "ns1.hosting.example"),
            (12, "toko.example", "A", "198.51.100.40"),
            (13, "localhost.toko.example", "A", "127.0.0.1"),
            (14, "toko.example", "MX", "0 toko.example"),
            (15, "mail.toko.example", "CNAME", "toko.example"),
            (16, "www.toko.example", "CNAME", "toko.example"),
            (17, "ftp.toko.example", "A", "198.51.100.40"),
            (
                18,
                "default._domainkey.toko.example",
                "TXT",
                "v=DKIM1; k=rsa; p=MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEA"
            ),
            (19, "_dmarc.toko.example", "TXT", "v=DMARC1; p=none;"),
        ]
    );
    assert_eq!(lines[0].record.ttl, Some(86_400));
    assert_eq!(lines[2].record.ttl, Some(14_400));
}

#[test]
fn reads_windows_line_ends_and_a_byte_order_mark() {
    let zone = "\u{feff}$ORIGIN example.org.\r\n@ IN A 192.0.2.1\r\n\tIN MX 5 mx\r\n";

    let lines = read_zone_file(zone, None).unwrap();

    assert_eq!(
        records(&lines),
        [
            (2, "example.org", "A", "192.0.2.1"),
            (3, "example.org", "MX", "5 mx.example.org")
        ]
    );
}

#[test]
fn reads_old_mac_line_ends_and_tells_what_lies_outside_the_zone() {
    let zone = "$TTL 3600\rwww IN A 192.0.2.1\rwww.lain.example. IN A 192.0.2.2\rWWW.Contoh.Example. IN A 192.0.2.3\r";

    let lines = read_zone_file(zone, Some("contoh.example")).unwrap();

    assert_eq!(
        records(&lines),
        [
            (2, "www.contoh.example", "A", "192.0.2.1"),
            (3, "www.lain.example", "A", "192.0.2.2"),
            (4, "www.contoh.example", "A", "192.0.2.3"),
        ]
    );
    let outside: Vec<bool> = lines.iter().map(|line| line.is_outside).collect();
    assert_eq!(outside, [false, true, false]);
}

#[laravel::test]
async fn refuses_what_it_cannot_read_by_name(_app: Application) {
    let refusals = [
        ("$INCLUDE other.zone\n", "Baris 1: $INCLUDE tidak didukung"),
        (
            "@ A 192.0.2.1\n$GENERATE 1-9 host$ A 192.0.2.$\n",
            "Baris 2: $GENERATE tidak didukung",
        ),
        ("@ SOA ns1 host (\n 1 2 3\n", "Baris 1: Ada kurung buka"),
        ("@ TXT \"never closed\n", "Baris 1: Ada tanda kutip"),
        ("\tA 192.0.2.1\n", "Baris 1: Record ini tidak punya nama."),
        (
            "$ORIGIN\nwww IN A 192.0.2.1\n",
            "Baris 1: $ORIGIN perlu diikuti nama domain.",
        ),
    ];

    for (zone, message) in refusals {
        let error = read_zone_file(zone, Some("example.com")).unwrap_err();

        assert!(error.starts_with(message), "{zone:?} said {error:?}");
    }

    let error = read_zone_file("www A 192.0.2.1\n", None).unwrap_err();
    assert!(error.contains("Isi domain"), "{error}");
}
