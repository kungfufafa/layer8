# API untuk skrip, Ansible, dan Terraform

Skrip, Ansible, dan Terraform bisa membaca inventaris Layer8 lewat `/api/v1` dengan token milik sendiri. Token hanya membaca. Token tidak bisa mengubah apa pun, tidak membuka halaman Layer8, dan tidak pernah melihat lebih dari pemiliknya saat itu juga.

Contoh jawaban di dokumen ini diambil dari jawaban sungguhan. Jawaban JSON lengkapnya ada di [docs/api](api), satu berkas per alamat, dan sebuah test memastikan Layer8 tetap menjawab dengan bentuk yang sama.

## Token

### Membuat token

Klik nama Anda di kiri bawah, pilih **Token API**, lalu **Buat token**. Isi:

- **Nama**, sesuai yang memakainya, misalnya `Ansible produksi`.
- **Berlaku** 30 hari, 90 hari, 1 tahun, atau tanpa batas waktu.
- **Klien yang dibaca**: semua klien yang boleh Anda lihat, atau klien tertentu saja.

Token tampil sekali, diawali `l8_`. Salin saat itu juga. Layer8 hanya menyimpan hash-nya, jadi token yang hilang tidak bisa ditampilkan lagi. Buat token baru, lalu cabut yang lama.

Daftar token menunjukkan kapan tiap token terakhir dipakai. Waktunya diperbarui paling sering sekali semenit.

### Mencabut token

Tombol cabut ada di baris token, dan token langsung berhenti bekerja. Pemiliknya dan admin bisa mencabut. Admin melihat token semua orang di bagian **Token orang lain**. Token yang dicabut admin tetap ada di daftar pemiliknya, dengan nama admin yang mencabutnya dan kapan, sampai pemiliknya menghapusnya dari daftar. Pembuatan dan pencabutan juga tercatat di Riwayat, dengan nama yang melakukannya.

Token tidak ikut berakhir saat password diganti. Kalau login Anda pernah dipakai orang lain, ganti password, lalu buka **Token API** dan cabut semua token yang tidak Anda kenali.

### Yang bisa dibaca token

Token membaca persis yang dilihat pemiliknya saat permintaan datang:

- Kalau akses pemiliknya dikurangi, perannya diturunkan, atau akunnya dihapus, tokennya ikut saat itu juga.
- Token untuk klien tertentu membaca seperti orang yang hanya boleh melihat klien itu, dan tetap tidak melebihi pemiliknya. Klien yang tidak lagi dilihat pemiliknya ikut hilang dari token itu. Klien yang dihapus juga hilang dari token, dan tidak kembali walaupun penghapusannya dibatalkan, jadi buat token baru untuk klien itu. Token seperti ini juga tidak melihat masalah instalasi Layer8.
- Yang disembunyikan halaman juga tidak ada di API: login, password, kunci, token akun penyedia, dan pengaturan rclone.

Alamat kalender di Segera habis punya token sendiri. Token API tidak membuka kalender, dan alamat kalender tidak membuka `/api/v1`.

## Memakai token

Kirim token di header `Authorization`:

```shell
curl -H "Authorization: Bearer $LAYER8_TOKEN" https://layer8.example.com/api/v1/inventory
```

- Hanya header yang dihitung. Token di alamat, seperti `?token=`, ditolak, karena alamat tercatat di log.
- Hanya `GET`. Token tidak membuka halaman lain, dan login di browser tidak membuka `/api/v1`.
- Satu token boleh 120 permintaan sekaligus. Sesudah itu, jatahnya kembali dua permintaan tiap detik. Header `x-ratelimit-limit` dan `x-ratelimit-remaining` menunjukkan sisanya.
- Kode JavaScript di situs lain hanya bisa membaca API kalau situs itu disebut di `CORS_ALLOWED_ORIGINS`.

### Kalau ditolak

| Status | Artinya |
| --- | --- |
| `401` | Token tidak ada, salah, sudah berakhir, sudah dicabut, atau pemiliknya sudah dihapus. Jawabannya sama untuk semuanya, dengan header `WWW-Authenticate: Bearer`. |
| `404` | Item atau klien tidak ada, atau tidak terlihat oleh token. Keduanya dijawab sama. |
| `405` | Cara selain `GET`. |
| `422` | Ada parameter yang salah. `errors` menyebut parameternya. |
| `429` | Jatahnya habis. Tunggu sebanyak detik di header `retry-after`. |

Setiap parameter yang salah dijawab `422`, tidak pernah diabaikan diam-diam:

- parameter yang tidak dikenal, termasuk bentuk daftar seperti `client[]=1`;
- parameter yang kosong, seperti `client=`;
- parameter yang dikirim dua kali;
- `kind` yang tidak ada, `client` atau `id` yang bukan angka, `per_page` di luar 1 sampai 1000, dan `page` di bawah 1.

```json
{"message": "Pilih 1 sampai 1000 item per halaman.", "errors": {"per_page": ["Pilih 1 sampai 1000 item per halaman."]}}
```

## Versi

Versi ada di alamat. Selama `v1`:

- Kunci yang sudah ada tidak dihapus, tidak berganti nama, dan tidak berubah arti atau jenis nilai.
- Kunci baru bisa bertambah, jadi abaikan kunci yang tidak Anda kenal.
- Daftar nilai, seperti jenis item, `type`, atau `source`, bisa bertambah. Tangani nilai yang tidak Anda kenal, misalnya dengan melewatinya.

Nama kunci adalah milik API, bukan nama kolom di database, jadi tetap sama walaupun database Layer8 berubah.

## Bentuk nilai

| Nilai | Bentuknya |
| --- | --- |
| Item lain | Selalu `{"kind": "compute_node", "id": 1, "name": "web-1"}` dengan `kind` jenis item, `id` nomornya, dan `name` namanya seperti di halaman. Nama bisa berubah, jadi simpan `kind` dan `id`. |
| Daftar | Array JSON, misalnya `["contoh.id", "app.contoh.id"]`. |
| Angka | Angka JSON, misalnya `443`. |
| Ya atau tidak | `true` atau `false`. |
| Harga | `{"amount": "12.50", "currency": "USD"}`. `amount` ditulis sebagai teks dengan dua angka di belakang titik, supaya tidak berubah karena pembulatan, dan `currency` adalah kode mata uangnya. |
| Tanggal | `YYYY-MM-DD`, misalnya `2027-02-01`. |
| Waktu | ISO 8601 dalam UTC, misalnya `2027-01-10T08:00:00Z`. |
| Kosong | `null` untuk nilai yang belum diisi. Teks bebas yang kosong ditulis `""`, dan daftar yang kosong `[]`. |

## Item

Setiap item di inventaris punya bentuk yang sama. File JSON dari **File → Unduh semua inventaris** berisi daftar item dalam bentuk ini saja, tanpa `data` dan tanpa nomor halaman. Contoh satu server:

<!-- example: inventory -->
```json
{
  "data": [
    {
      "kind": "compute_node",
      "id": 1,
      "name": "web-1",
      "lifecycle": "active",
      "clients": [{"kind": "client", "id": 1, "name": "Acme"}],
      "projects": [{"kind": "project", "id": 1, "name": "Acme / Portal"}],
      "tags": [],
      "notes": "",
      "attributes": {"recorded_public_ip": "203.0.113.10"},
      "fields": {
        "category": "host",
        "purpose": "web",
        "host_type": "vps",
        "environment": {"kind": "environment", "id": 1, "name": "Production"},
        "provider": {"kind": "provider", "id": 1, "name": "Contoh Cloud"},
        "provider_ref": "1001",
        "region": "Jakarta",
        "site": "Ruang server kantor",
        "ownership": "paid",
        "addresses": ["203.0.113.10"],
        "apps": [{"kind": "app", "id": 1, "name": "Portal"}],
        "runbook_url": "https://wiki.example.com/runbook/web-1",
        "incident_url": "https://insiden.example.com/web-1"
      },
      "links": []
    }
  ]
}
```

| Kunci | Isinya |
| --- | --- |
| `kind` | Jenis item, salah satu dari daftar di bawah. |
| `id` | Nomor item. Nomor ini tetap, dan hanya unik di dalam satu jenis. |
| `name` | Nama item seperti di halamannya. |
| `lifecycle` | `planned`, `active`, `deprecated`, atau `decommissioned`. |
| `clients`, `projects` | Klien dan project pemilik item yang terlihat oleh token. Item yang dipakai bersama mendapat project dari yang memakainya. |
| `tags` | Label item. |
| `notes` | Catatan item. |
| `attributes` | Data tambahan yang dibaca Layer8 dari penyedia atau server, sebagai objek. Isinya berbeda per penyedia dan tidak termasuk janji `v1`. |
| `fields` | Kolom milik jenis item itu, di tabel berikut. |
| `links` | Hubungan item ini ke item lain yang terlihat oleh token, sebagai `{"relation": "runs_on", "item": {…}}`. |

### Kolom per jenis

Kolom yang menunjuk satu item lain berisi item itu, atau `null`.

| Jenis | Kolom di `fields` |
| --- | --- |
| `domain` | `nameservers` (daftar), `owner`, `renewal_method`, `runbook_url`, `incident_url` |
| `subdomain` | `hostname`, `domain`, `runbook_url`, `incident_url` |
| `dns_record` | `subdomain`, `type` (misalnya `A` atau `CNAME`), `value`, `proxied` (lewat proxy Cloudflare) |
| `ip` | `address`, `network`, `exposure`: `public`, `internal`, atau `partner` |
| `network` | `cidr`, `gateway`, `vlan` |
| `hop` | `category`: `forwarding` atau `proxy`; `type` (misalnya `nginx`); `tls_mode`: `terminate`, `passthrough`, atau `reencrypt`; `config_location`; `managed_by`; `runbook_url`; `incident_url` |
| `hop_listener` | `hop`, `ip`, `port`, `protocol` |
| `hop_rule` | `listener`, `match_host`, `match_path`, `target_hop`, `target_workload`, `target_port` |
| `certificate` | `listener`, `hostnames` (daftar), `issuer`, `auto_renew`, `renewal_method`, `expires_on` (yang tercatat; yang dibaca monitor ada di `/api/v1/renewals`) |
| `compute_node` | `category`: `host`, `cluster`, atau `managed_platform`; `purpose` (kegunaannya, misalnya `web`); `host_type`: `vps`, `vm`, `bare_metal`, `cloud_instance`, atau `container_host`; `environment`; `provider`; `provider_ref` (nomornya di penyedia); `region`; `site`; `ownership`: `paid` atau `self_owned`; `addresses` (semua alamat yang diketahui); `apps` (aplikasi yang berjalan langsung di server ini); `runbook_url`; `incident_url` |
| `app` | `version`, `tier` (angka, 1 paling penting), `framework`, `runbook_url`, `incident_url` |
| `deployment` | `app`, `environment`, `location`, `environment_name` (nama environment di aplikasinya sendiri) |
| `workload` | `deployment`, `role`, `runtime_category`, `runtime`, `listen_address`, `listen_port`, `socket`, `instances`, `min_instances`, `max_instances`, `runbook_url`, `incident_url` |
| `data_store` | `category`, `type` (misalnya `postgresql`), `backup_schedule`, `backup_target`, `last_restore_test` (tanggal), `runbook_url`, `incident_url` |
| `data_resource` | `data_store`, `type` |
| `external_service` | `type` |
| `policy` | `category`, `type` |
| `provider` | `services` (daftar jenis layanan), `account`, `manage_url`, `access_how` (di mana login-nya disimpan, tanpa login itu sendiri), `nameserver_suffixes` (daftar) |
| `subscription` | `provider`, `service` (jenis layanan), `plan`, `provider_ref`, `starts_on`, `billing_cycle`, `cycle_months`, `price` (harga per siklus), `expires_on`, `auto_renew`, `renewal_url`, `payment_method`, `owner` |
| `client` | `contact` |
| `project` | `client` |
| `environment` | `class`: `prod` atau `nonprod` |
| `team` | tidak ada |
| `person` | `active` |

Jenis layanan di `services` dan `service`: `domain`, `vps`, `shared_hosting`, `cloud_account`, `cloud_resource`, `dedicated`, `colocation`, `cdn`, `email`, `certificate`, `license`, `isp_link`, atau `other`.

`billing_cycle`: `monthly`, `quarterly`, `yearly`, `multi_year` (dengan `cycle_months`), `usage_based`, `free`, atau `one_time`.

### Hubungan

`relation` di `links` adalah salah satu dari:

| `relation` | Artinya |
| --- | --- |
| `runs_on` | Berjalan di server atau platform itu. |
| `replica_of` | Salinan dari item itu. |
| `binds_to` | Memakai data itu, misalnya workload yang memakai database. |
| `depends_on` | Bergantung pada item itu. |
| `assigned_to` | PIC-nya orang itu. |
| `owned_by` | Tim pemiliknya. |
| `registered_at` | Domain didaftarkan di penyedia itu. |
| `dns_hosted_at` | DNS domain diatur di penyedia itu. |
| `hosted_at` | Situsnya di-hosting di penyedia itu. |
| `mail_at` | Emailnya di penyedia itu. |
| `covers` | Langganan ini membayar item itu. |
| `points_to` | DNS record ini mengarah ke IP itu. Layer8 membacanya dari nilai record, jadi tidak diisi orang. |
| `protects` | Kebijakan ini, misalnya firewall, melindungi item itu. |

Hubungan ke project tidak ada di `links`, karena sudah ada di `projects`.

## Satu klien saja

Semua alamat di bawah menerima `client=<id>`. Jawabannya adalah yang dilihat orang yang hanya boleh melihat klien itu: item miliknya, dan item bersama yang dipakai project-nya. Klien yang tidak terlihat oleh token dijawab `404`, sama seperti klien yang tidak ada.

## Alamat

### `GET /api/v1/inventory`

Semua item, per halaman, berurutan per jenis lalu per `id`.

| Parameter | Isinya |
| --- | --- |
| `kind` | Hanya satu jenis, misalnya `compute_node`. |
| `client` | Hanya yang dilihat untuk satu klien. |
| `per_page` | 1 sampai 1000, awalnya 100. |
| `page` | Halaman ke berapa, mulai dari 1. |

| Kunci | Isinya |
| --- | --- |
| `data` | Item di halaman ini. |
| `total` | Jumlah semua item. |
| `per_page` | Item per halaman. |
| `current_page` | Halaman ini. |
| `last_page` | Halaman terakhir. |
| `next_page_url` | Alamat halaman berikutnya dengan `kind`, `client`, dan `per_page` yang sama, atau `null` di halaman terakhir. |

### `GET /api/v1/problems`

Yang ditampilkan halaman Masalah, dengan kata-kata yang sama.

<!-- example: problems -->
```json
{
  "problems": [
    {
      "code": "spof_instance",
      "severity": "warning",
      "item": {"kind": "workload", "id": 1, "name": "Portal (Production, /srv/portal) web"},
      "title": "Portal (Production, /srv/portal) web: hanya satu instance",
      "text": "Aplikasi tier 1 ikut mati kalau instance ini mati.",
      "since": null,
      "runbook": "https://github.com/kungfufafa/layer8/blob/main/docs/masalah.md#spof_instance",
      "runbook_url": "https://wiki.example.com/runbook/portal-web",
      "incident_url": "https://insiden.example.com/portal-web"
    }
  ],
  "interruptions": [
    {
      "about": "server",
      "name": "db-1",
      "item": {"kind": "compute_node", "id": 3, "name": "db-1"},
      "source": null,
      "failure": "unauthorized",
      "since": "2027-01-10T08:00:00Z",
      "runbook_url": null,
      "incident_url": null
    }
  ]
}
```

`problems` berisi:

| Kunci | Isinya |
| --- | --- |
| `code` | Jenis masalah. Semua kode dan cara menyelesaikannya ada di [docs/masalah.md](masalah.md). |
| `severity` | `error`, `warning`, atau `info`. |
| `item` | Item yang bermasalah, atau `null` untuk masalah instalasi Layer8 sendiri, seperti backup Layer8 yang gagal. Masalah instalasi hanya muncul untuk token admin yang membaca semua klien. |
| `title`, `text` | Judul dan petunjuknya, seperti tertulis di halaman Masalah untuk orang yang hanya melihat. Waktu di dalamnya ditulis dalam UTC. |
| `since` | Sejak kapan masalahnya ada, kalau Layer8 tahu, atau `null`. |
| `runbook` | Tautan ke penjelasan kodenya. |
| `runbook_url`, `incident_url` | Link runbook dan insiden milik item-nya, atau `null` kalau belum diisi atau tidak berlaku. |

Masalah yang disebabkan item klien lain, yang tidak dilihat token, tetap muncul di item yang terlihat tanpa menyebut item penyebabnya. Judulnya “<nama>: ada masalah karena item klien lain”, dan `since` bernilai `null`.

`interruptions` berisi yang membuat data Layer8 berhenti diperbarui:

| Kunci | Isinya |
| --- | --- |
| `about` | `process` untuk proses Layer8 yang berhenti, `account` untuk akun penyedia yang tidak bisa dibaca, atau `server` untuk server yang tidak bisa dibaca. |
| `name` | Untuk `process`: `scheduler`, `worker`, `copier` (proses salinan antar-penyimpanan), atau `web`. Selain itu, nama akun atau server. |
| `item` | Server-nya, atau `null`. |
| `source` | Untuk `account`, penyedianya: `hostinger`, `cloudflare`, `proxmox`, `cpanel`, `whm`, `digitalocean`, `vultr`, `linode`, `hetzner`, `contabo`, `idcloudhost`, `namecheap`, `godaddy`, `porkbun`, `mikrotik`, `opnsense`, `pfsense`, `coolify`, `dokploy`, `portainer`, atau `kubernetes`. Selain itu `null`. |
| `failure` | Kenapa gagal: `unauthorized` (login-nya ditolak), `unreachable` (tidak bisa dihubungi), `untrusted` (sertifikat atau host key-nya tidak cocok), `unexpected` (jawabannya tidak dimengerti), atau `null`. |
| `since` | Kapan terakhir berhasil, atau `null` kalau belum pernah. |
| `runbook_url`, `incident_url` | Link runbook dan insiden milik server-nya, atau `null`. |

### `GET /api/v1/topology`

Peta halaman Topologi, sebagai titik dan garis.

<!-- example: topology -->
```json
{
  "nodes": [
    {
      "id": "dns-1",
      "parent_id": "group-dns",
      "group": false,
      "layer": "dns",
      "type": "dns",
      "name": "app.contoh.id",
      "detail": "A 203.0.113.10",
      "count": null,
      "problem": false,
      "item": {"kind": "dns_record", "id": 1, "name": "app.contoh.id A"}
    }
  ],
  "edges": [
    {"source": "dns-1", "target": "ip-1", "type": "request", "label": "A", "problem": false}
  ]
}
```

`nodes`:

| Kunci | Isinya |
| --- | --- |
| `id` | Nama titik di peta ini. Hanya tetap di dalam satu jawaban, jadi pakai `item` untuk menunjuk item-nya. |
| `parent_id` | Kelompok tempatnya, atau `null`. |
| `group` | `true` untuk kelompok. |
| `layer` | Lapisannya: `internet`, `dns`, `edge`, `ip`, `nat`, `proxy`, `compute`, `app`, `data`, atau `external`. |
| `type` | Gambarnya: `internet`, `dns`, `ip`, `isp`, `nat`, `proxy`, `certificate`, `lan`, `site`, `cloud`, `cluster`, `platform`, `hypervisor`, `vm`, `host`, `container`, `app`, `database`, `cache`, `storage`, atau `external`. |
| `name`, `detail` | Tulisan di titiknya, misalnya nama dan alamatnya. |
| `count` | Isi kelompok, atau `null`. |
| `problem` | `true` kalau ada masalah di sini. |
| `item` | Item inventarisnya, atau `null`. |

`edges`: `source` dan `target` (`id` di `nodes`), `type` (`request` untuk jalur permintaan, `dependency` untuk ketergantungan), `label`, dan `problem`.

### `GET /api/v1/renewals`

Yang akan habis, dan biayanya per bulan, seperti di halaman Segera habis.

<!-- example: renewals -->
```json
{
  "subscriptions": [
    {
      "item": {"kind": "subscription", "id": 1, "name": "VPS 4 GB"},
      "provider": {"kind": "provider", "id": 1, "name": "Contoh Cloud"},
      "expires_on": "2027-02-01",
      "days_left": 17,
      "auto_renew": true,
      "renewal_url": "https://panel.example.com/billing",
      "price": {"amount": "12.50", "currency": "USD"},
      "monthly": {"amount": "12.50", "currency": "USD"},
      "covers": [{"kind": "compute_node", "id": 1, "name": "web-1"}]
    }
  ],
  "certificates": [
    {
      "item": {"kind": "certificate", "id": 1, "name": "contoh.id, app.contoh.id"},
      "hostnames": ["contoh.id", "app.contoh.id"],
      "issuer": "Let's Encrypt",
      "auto_renew": true,
      "expires_on": "2027-02-20",
      "days_left": 36,
      "read_from": null
    }
  ],
  "costs": [
    {
      "project": {"kind": "project", "id": 1, "name": "Acme / Portal"},
      "monthly": [{"amount": "12.50", "currency": "USD"}],
      "unpriced": []
    }
  ]
}
```

- `subscriptions`: langganan yang masih berjalan. `expires_on` dan `days_left` bernilai `null` kalau belum diisi atau tidak berlaku. `days_left` negatif kalau sudah lewat. `price` adalah harga per siklus, `monthly` harganya per bulan, dan `covers` item yang dibayarnya.
- `certificates`: sertifikat yang masih dipakai. `expires_on` dibaca monitor dari sertifikat itu sendiri kalau bisa, dan `read_from` menyebut subdomain yang monitornya membaca. Kalau `read_from` bernilai `null`, tanggalnya yang dicatat orang.
- `costs`: biaya per bulan tiap project, satu harga per mata uang. `project` bernilai `null` untuk biaya yang belum masuk project mana pun. `unpriced` berisi langganan yang belum ada harganya, jadi belum terhitung.

### `GET /api/v1/ansible`

JSON yang dicetak `ansible-inventory --list`, untuk [inventory script](https://docs.ansible.com/ansible/latest/dev_guide/developing_inventory.html) Ansible. Isinya semua server yang belum `decommissioned` dan punya alamat.

<!-- example: ansible -->
```json
{
  "_meta": {
    "hostvars": {
      "web-1": {
        "ansible_host": {"__ansible_unsafe": "203.0.113.10"},
        "ansible_port": 22,
        "ansible_user": {"__ansible_unsafe": "deploy"},
        "layer8_item": {"kind": {"__ansible_unsafe": "compute_node"}, "id": 1, "name": {"__ansible_unsafe": "web-1"}},
        "layer8_category": {"__ansible_unsafe": "host"},
        "layer8_host_type": {"__ansible_unsafe": "vps"},
        "layer8_environment": {"kind": {"__ansible_unsafe": "environment"}, "id": 1, "name": {"__ansible_unsafe": "Production"}},
        "layer8_clients": [{"kind": {"__ansible_unsafe": "client"}, "id": 1, "name": {"__ansible_unsafe": "Acme"}}],
        "layer8_projects": [{"kind": {"__ansible_unsafe": "project"}, "id": 1, "name": {"__ansible_unsafe": "Acme / Portal"}}],
        "layer8_apps": [{"kind": {"__ansible_unsafe": "app"}, "id": 1, "name": {"__ansible_unsafe": "Portal"}}],
        "layer8_addresses": [{"__ansible_unsafe": "203.0.113.10"}]
      }
    }
  },
  "all": {
    "children": ["ungrouped", "category_host", "client_acme", "environment_production", "project_portal"],
    "vars": {
      "layer8_without_address": [{"kind": {"__ansible_unsafe": "compute_node"}, "id": 2, "name": {"__ansible_unsafe": "arsip"}}]
    }
  },
  "client_acme": {"hosts": ["web-1"]}
}
```

**Kelompok.** Tiap server masuk kelompok klien (`client_<nama>`), project (`project_<nama>`), environment (`environment_<nama>`), dan kategorinya (`category_host`, `category_cluster`, atau `category_managed_platform`). Nama kelompok hanya berisi `a` sampai `z`, angka, dan satu `_` di antara kata.

**Nama host.** Nama server, dengan huruf, angka, titik, dan satu `-` di antara kata. Tanda lain, termasuk `_`, diganti `-`, dan huruf di luar ASCII dibuang. Setiap server punya satu nama, dan tidak ada nama yang menunjuk server lain:

- Kalau beberapa server sama namanya, atau namanya `all`, `ungrouped`, atau `localhost`, `--<id>` ditambahkan di belakangnya, misalnya `web-1--4` dan `web-1--9`. Nama yang ditulis orang tidak pernah berisi `--`, jadi tidak bisa menyamai nama ini.
- Server yang namanya tidak menyisakan apa pun menjadi `server--<id>`.
- Nama kelompok selalu berisi `_` dan nama host tidak pernah, jadi keduanya tidak tertukar. Kelompok yang namanya sama, atau tidak menyisakan apa pun, mendapat `__<id>` dengan cara yang sama.

Jadi nama host bisa berubah tanpa server itu sendiri diubah: `web-1` menjadi `web-1--4` begitu server kedua diberi nama `web-1`. Nama kelompok mengikuti nama klien, project, dan environment, jadi ikut berubah kalau namanya diganti. Yang tetap hanya `layer8_item.id`, jadi pakai itu untuk menunjuk server yang sama dari waktu ke waktu.

**Alamat.** `ansible_host` adalah alamat yang dipakai Layer8 sendiri untuk login lewat SSH, atau alamat pertama yang diketahui kalau server itu tidak dihubungkan lewat SSH. Yang dipakai hanya alamat IP atau nama host. Server tanpa alamat seperti itu tidak masuk sebagai host, tetapi disebut di `layer8_without_address`, di `vars` milik kelompok `all`, supaya bisa dilengkapi. `children` milik `all` berisi semua kelompok.

**Login.** `ansible_port` dan `ansible_user` hanya ada untuk server yang dihubungkan lewat SSH di Layer8. `ansible_user` adalah akun yang dipakai Layer8 untuk membaca server itu, jadi playbook yang berjalan dengan akun itu mendapat hak akun itu. Pakai `--user`, atau `ansible_user` di `group_vars`, kalau playbook Anda butuh akun lain. Kunci SSH dan password tidak pernah ikut.

**Variabel lain.** `layer8_item` (server ini), `layer8_category`, `layer8_host_type`, `layer8_environment`, `layer8_clients`, `layer8_projects`, `layer8_apps` (aplikasi yang berjalan langsung di server ini), dan `layer8_addresses` (semua alamatnya).

**Teks dari orang.** Setiap teks ditandai `{"__ansible_unsafe": "…"}`. Ansible membacanya sebagai teks biasa, misalnya `{{ layer8_item.name }}`, tetapi tidak pernah menjalankan template di dalamnya. Nama server seperti `{{ lookup('pipe', '…') }}` tetap hanya tulisan.

### `GET /api/v1/terraform`

Satu item sebagai map datar berisi teks, bentuk yang diterima data source [`external`](https://registry.terraform.io/providers/hashicorp/external/latest/docs/data-sources/external) Terraform.

| Parameter | Isinya |
| --- | --- |
| `kind` | Wajib, jenis item. |
| `name` atau `id` | Wajib salah satu. Kalau `id` ada, `name` tidak dipakai. |
| `client` | Untuk memilih di antara item bernama sama milik klien berbeda. |

`name` cocok dengan nama item seperti di halamannya, misalnya `Acme / Portal`, atau dengan namanya sendiri, misalnya `Portal`. Kalau lebih dari satu item cocok, jawabannya `422`, dan item yang dimaksud diminta dengan `id` atau `client`. Kalau tidak ada yang cocok, jawabannya `404`.

<!-- example: terraform -->
```json
{
  "kind": "compute_node",
  "id": "1",
  "name": "web-1",
  "lifecycle": "active",
  "clients": "client:1",
  "projects": "project:1",
  "tags": "",
  "notes": "",
  "attributes.recorded_public_ip": "203.0.113.10",
  "fields.category": "host",
  "fields.environment": "environment:1",
  "fields.addresses": "203.0.113.10",
  "fields.apps": "app:1",
  "fields.site": "Ruang server kantor"
}
```

Bentuknya mengikuti item di atas, dengan semua nilai sebagai teks:

- Isi bertingkat ditulis dengan titik, misalnya `fields.site` atau `fields.price.amount`.
- Item lain ditulis `jenis:id`, misalnya `environment:1`.
- Daftar dipisah koma, misalnya `client:1,client:2`.
- `links` ditulis `links.<relation>`, misalnya `links.runs_on`.
- `true` dan `false` menjadi `"true"` dan `"false"`, dan `null` menjadi `""`.

`external` hanya menerima map datar berisi teks, jadi alamat ini untuk `external`. Untuk daftar atau bentuk bertingkat, pakai data source `http` dengan `jsondecode` di alamat lain, seperti contoh di bawah.

### `GET /api/v1/ssh-config`

Potongan [konfigurasi SSH](https://man.openbsd.org/ssh_config) berisi semua server yang belum `decommissioned` dan punya alamat. Jawabannya teks biasa (`text/plain`), bukan JSON.

```text
Host db-1
    HostName 10.0.0.5
    Port 22
    User layer8

Host web-1
    HostName 203.0.113.10
    Port 22
    User deploy
```

- `Host` adalah nama server dengan aturan nama host [Ansible](#get-apiv1ansible), ditulis dengan huruf kecil semua. Nama yang sama mendapat `--<id>` dengan cara yang sama. Urutannya menurut nama itu.
- `HostName` adalah alamat yang dipakai Layer8 sendiri untuk login lewat SSH, atau alamat pertama yang diketahui.
- `Port` dan `User` hanya ada untuk server yang dihubungkan lewat SSH di Layer8. `User` adalah akun yang dipakai Layer8 untuk membaca server itu.
- Server yang alamat, akun, atau port-nya berisi tanda yang punya arti lain bagi `ssh`, seperti spasi, `*`, atau `%`, tidak ikut ditulis.
- Kunci SSH, host key, dan password tidak pernah ikut.

### `GET /api/v1/prometheus-targets`

Semua yang dipantau di halaman Status, dalam bentuk yang diterima [`file_sd_configs`](https://prometheus.io/docs/prometheus/latest/configuration/configuration/#file_sd_config) dan `http_sd_configs` Prometheus. Yang dijeda tidak ikut. Urutannya menurut nomor pemantauannya.

<!-- example: prometheus-targets -->
```json
[
  {
    "targets": ["app.contoh.id:443"],
    "labels": {
      "layer8_entity_id": "1",
      "layer8_entity_type": "subdomain",
      "layer8_kind": "host",
      "layer8_monitor_id": "1"
    }
  }
]
```

| Kunci | Isinya |
| --- | --- |
| `targets` | Satu host dan port, misalnya `app.contoh.id:443` atau `[2001:db8::1]:22`. Path dan query dari alamat yang dipantau tidak ikut. |
| `labels` | Label di bawah, semuanya teks. |
| `layer8_monitor_id` | Nomor pemantauannya. |
| `layer8_kind` | `host` untuk subdomain, `site` untuk alamat web yang diisi sendiri, atau `port` untuk host dan port, misalnya SSH sebuah server. |
| `layer8_entity_type`, `layer8_entity_id` | Jenis dan nomor item-nya di inventaris. Tidak ada untuk alamat yang ditambahkan sendiri. |

Database yang dicek lewat SSH tidak ikut, karena tidak punya alamat yang bisa dijangkau Prometheus. Alamat yang berisi login juga tidak ikut. Nama, alasan gagal, dan alamat lengkapnya tidak pernah ditulis.

## Contoh

Contoh di bawah memakai dua variabel lingkungan:

```shell
export LAYER8_URL=https://layer8.example.com
export LAYER8_TOKEN=l8_...
```

`--fail-with-body` membuat curl gagal saat Layer8 menolak, tetapi tetap mencetak alasannya. Opsi ini ada sejak curl 7.76.

### Skrip shell

Mencetak nama semua server, halaman demi halaman, dengan [jq](https://jqlang.org):

```shell
#!/bin/sh
set -eu
url="$LAYER8_URL/api/v1/inventory?kind=compute_node&per_page=1000"
while [ -n "$url" ]; do
    if ! page=$(curl --silent --show-error --fail-with-body -H "Authorization: Bearer $LAYER8_TOKEN" "$url"); then
        printf 'Layer8: %s\n' "$page" >&2
        exit 1
    fi
    printf '%s\n' "$page" | jq -r '.data[].name'
    url=$(printf '%s\n' "$page" | jq -r '.next_page_url // empty')
done
```

### Ansible

Simpan sebagai `layer8.sh`, lalu `chmod +x layer8.sh`:

```shell
#!/bin/sh
set -eu
if [ "${1:-}" = "--host" ]; then
    echo '{}'
    exit 0
fi
exec curl --silent --show-error --fail-with-body -H "Authorization: Bearer $LAYER8_TOKEN" "$LAYER8_URL/api/v1/ansible"
```

Karena jawabannya sudah berisi `_meta.hostvars`, Ansible tidak memanggil `--host` untuk tiap server.

```shell
ansible-inventory -i layer8.sh --graph
ansible client_acme -i layer8.sh -m ping
ansible-playbook -i layer8.sh site.yml --limit environment_production
```

### Terraform dengan `external`

Cara ini disarankan, karena token tidak pernah masuk ke state Terraform: program membaca token dari lingkungan, dan yang tersimpan di state hanya `query` dan hasilnya.

Simpan ini sebagai `layer8-item.sh` di sebelah file Terraform. Terraform mengirim `query` sebagai JSON ke stdin, dan menampilkan stderr kalau program gagal.

```shell
#!/bin/sh
set -eu
eval "$(jq -r '@sh "kind=\(.kind) name=\(.name)"')"
if body=$(curl --silent --show-error --fail-with-body --get \
    -H "Authorization: Bearer $LAYER8_TOKEN" \
    --data-urlencode "kind=$kind" \
    --data-urlencode "name=$name" \
    "$LAYER8_URL/api/v1/terraform"); then
    printf '%s\n' "$body"
else
    printf 'Layer8: %s\n' "$body" >&2
    exit 1
fi
```

```hcl
data "external" "app_server" {
  program = ["sh", "${path.module}/layer8-item.sh"]
  query = {
    kind = "compute_node"
    name = "web-1"
  }
}

output "app_server_site" {
  value = data.external.app_server.result["fields.site"]
}
```

### Terraform dengan `http`

Data source `http` menyimpan `request_headers` di state Terraform, termasuk token di dalamnya. Siapa pun yang bisa membaca state bisa membaca token itu. Kalau tetap memakai cara ini, buat token khusus untuk Terraform yang hanya membaca klien yang perlu dan punya masa berlaku, lalu simpan state di tempat yang terkunci.

Token sebaiknya masuk lewat variabel lingkungan `TF_VAR_layer8_token`, bukan ditulis di file:

```hcl
variable "layer8_url" {
  type = string
}

variable "layer8_token" {
  type      = string
  sensitive = true
}
```

Semua server, halaman demi halaman. Halaman pertama menyebut `last_page`, lalu halaman sisanya dibaca sekaligus:

```hcl
locals {
  servers_url = "${var.layer8_url}/api/v1/inventory?kind=compute_node&per_page=1000"
}

data "http" "servers_first" {
  url             = local.servers_url
  request_headers = { Authorization = "Bearer ${var.layer8_token}" }

  lifecycle {
    postcondition {
      condition     = self.status_code == 200
      error_message = "Layer8 menjawab ${self.status_code}: ${self.response_body}"
    }
  }
}

locals {
  servers_first = jsondecode(data.http.servers_first.response_body)
  later_pages   = range(2, local.servers_first.last_page + 1)
}

data "http" "servers_rest" {
  for_each        = toset([for page in local.later_pages : tostring(page)])
  url             = "${local.servers_url}&page=${each.key}"
  request_headers = { Authorization = "Bearer ${var.layer8_token}" }

  lifecycle {
    postcondition {
      condition     = self.status_code == 200
      error_message = "Layer8 menjawab ${self.status_code}: ${self.response_body}"
    }
  }
}

locals {
  servers = concat(
    local.servers_first.data,
    flatten([for page in local.later_pages : jsondecode(data.http.servers_rest[tostring(page)].response_body).data]),
  )
}

output "server_names" {
  value = [for server in local.servers : server.name]
}
```

### SSH

Simpan jawabannya ke berkas sendiri, lalu sebut berkas itu saat memanggil `ssh`:

```shell
curl --silent --show-error --fail-with-body -H "Authorization: Bearer $LAYER8_TOKEN" "$LAYER8_URL/api/v1/ssh-config" > ~/.ssh/layer8.conf
ssh -F ~/.ssh/layer8.conf web-1
```

### Prometheus

Prometheus bisa membacanya langsung. Target dari Layer8 menyebut apa yang dijangkau, bukan halaman metrik, jadi pakai lewat [Blackbox exporter](https://github.com/prometheus/blackbox_exporter):

```yaml
scrape_configs:
  - job_name: layer8
    metrics_path: /probe
    params:
      module: [tcp_connect]
    http_sd_configs:
      - url: https://layer8.example.com/api/v1/prometheus-targets
        authorization:
          credentials_file: /etc/prometheus/layer8_token
    relabel_configs:
      - source_labels: [__address__]
        target_label: __param_target
      - source_labels: [__param_target]
        target_label: instance
      - target_label: __address__
        replacement: 127.0.0.1:9115
```
