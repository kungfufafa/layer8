# API untuk skrip, Ansible, dan Terraform

Skrip, Ansible, dan Terraform bisa membaca inventaris Layer8 lewat `/api/v1` dengan token milik sendiri. Token hanya membaca. Token tidak bisa mengubah apa pun, tidak membuka halaman Layer8, dan tidak pernah melihat lebih dari pemiliknya saat itu juga.

## Token

### Membuat token

Klik nama Anda di kiri bawah, pilih **Token API**, lalu **Buat token**. Isi:

- **Nama**, sesuai yang memakainya, misalnya `Ansible produksi`.
- **Berlaku** 30, 90, atau 365 hari, atau tanpa batas waktu.
- **Klien yang dibaca**: semua klien yang boleh Anda lihat, atau klien tertentu saja.

Token tampil sekali, diawali `l8_`. Salin saat itu juga. Layer8 hanya menyimpan hash-nya, jadi token yang hilang tidak bisa ditampilkan lagi. Buat token baru, lalu cabut yang lama.

Daftar token menunjukkan kapan tiap token terakhir dipakai. Waktunya diperbarui paling sering sekali semenit.

### Mencabut token

Tombol cabut ada di baris token. Pemiliknya dan admin bisa mencabut. Admin melihat token semua orang di bagian **Token orang lain**. Pembuatan dan pencabutan tercatat di Riwayat, dengan nama yang melakukannya.

### Yang bisa dibaca token

Token membaca persis yang dilihat pemiliknya saat permintaan datang:

- Kalau akses pemiliknya dikurangi, perannya diturunkan, atau akunnya dihapus, tokennya ikut saat itu juga.
- Token untuk klien tertentu membaca seperti orang yang hanya boleh melihat klien itu, dan tetap tidak melebihi pemiliknya. Klien yang tidak lagi dilihat pemiliknya ikut hilang dari token itu. Token seperti ini juga tidak melihat masalah instalasi Layer8.
- Yang disembunyikan halaman juga tidak ada di API: login, password, kunci, token akun penyedia, dan pengaturan rclone.

## Memakai token

Kirim token di header `Authorization`:

```shell
curl -H "Authorization: Bearer $LAYER8_TOKEN" https://layer8.example.com/api/v1/inventory
```

- Hanya header yang dihitung. Token di alamat, seperti `?token=`, ditolak, karena alamat tercatat di log.
- Hanya `GET`. Token tidak membuka halaman lain, dan login di browser tidak membuka `/api/v1`.
- Jawabannya JSON. Tanggal ditulis `2027-07-15`, dan waktu dalam UTC, misalnya `2026-12-27T08:00:00Z`.
- Satu token boleh 120 permintaan sekaligus. Sesudah itu, jatahnya kembali dua permintaan tiap detik. Header `x-ratelimit-limit` dan `x-ratelimit-remaining` menunjukkan sisanya.
- Kode JavaScript di situs lain hanya bisa membaca API kalau situs itu disebut di `CORS_ALLOWED_ORIGINS`.

### Kalau ditolak

| Status | Artinya |
| --- | --- |
| `401` | Token tidak ada, salah, sudah berakhir, sudah dicabut, atau pemiliknya sudah dihapus. Jawabannya sama untuk semuanya, dengan header `WWW-Authenticate: Bearer`. |
| `405` | Cara selain `GET`. |
| `404` | Item atau klien tidak ada, atau tidak terlihat oleh token. Keduanya dijawab sama. |
| `422` | Parameter salah, misalnya `kind` yang tidak dikenal. `errors` menyebut parameternya. |
| `429` | Jatahnya habis. Tunggu sebanyak detik di header `retry-after`. |

Contoh `422`:

```json
{"message": "Jenis item ini tidak ada.", "errors": {"kind": ["Jenis item ini tidak ada."]}}
```

## Versi

Versi ada di alamat. Selama `v1`, kunci yang sudah ada tidak dihapus dan tidak berubah arti. Kunci baru bisa bertambah, jadi abaikan kunci yang tidak dikenal. Isi `fields` mengikuti kolom item seperti di halamannya.

## Item

Setiap item di inventaris punya bentuk yang sama:

```json
{
  "kind": "compute_node",
  "id": 2,
  "name": "vm-app-1",
  "lifecycle": "active",
  "client_ids": [1],
  "project_ids": [1],
  "fields": {
    "slug": "vm-app-1",
    "name": "vm-app-1",
    "category": "host",
    "kind": "app",
    "host_type": "vm",
    "site": "Ruang server",
    "tags": "",
    "notes": "",
    "attributes": {}
  },
  "links": [
    {"via": "environment_id", "kind": "environment", "id": 1},
    {"via": "runs_on", "kind": "compute_node", "id": 1}
  ]
}
```

| Kunci | Isinya |
| --- | --- |
| `kind` | Jenis item, salah satu dari daftar di bawah. |
| `id` | Nomor item. Nomor ini tetap, dan hanya unik di dalam satu jenis. |
| `name` | Nama item seperti di halamannya. |
| `lifecycle` | `planned`, `active`, `deprecated`, atau `decommissioned`. |
| `client_ids`, `project_ids` | Klien dan project pemilik item yang terlihat oleh token. |
| `fields` | Kolom item itu sendiri. Kolom yang menunjuk item lain tidak ada di sini, tetapi di `links`. |
| `links` | Item lain yang ditunjuk item ini dan terlihat oleh token. `via` adalah nama kolom atau hubungannya, misalnya `environment_id`, `runs_on`, atau `belongs_to_project`. |

Jenis item: `domain`, `subdomain`, `dns_record`, `ip`, `network`, `hop`, `hop_listener`, `hop_rule`, `certificate`, `compute_node`, `app`, `deployment`, `workload`, `data_store`, `data_resource`, `external_service`, `policy`, `provider`, `subscription`, `client`, `project`, `environment`, `team`, `person`.

## Satu klien saja

Semua alamat di bawah menerima `client=<id>`. Jawabannya adalah yang dilihat orang yang hanya boleh melihat klien itu: item miliknya, dan item bersama yang dipakai project-nya. Klien yang tidak terlihat oleh token dijawab `404`, sama seperti klien yang tidak ada.

## Alamat

### `GET /api/v1/inventory`

Semua item, per halaman.

| Parameter | Isinya |
| --- | --- |
| `kind` | Hanya satu jenis, misalnya `compute_node`. |
| `client` | Hanya yang dilihat untuk satu klien. |
| `per_page` | 1 sampai 1000, awalnya 100. |
| `page` | Halaman ke berapa, mulai dari 1. |

```json
{
  "data": [{"kind": "compute_node", "id": 1, "name": "hypervisor-1", "…": "…"}],
  "current_page": 1,
  "per_page": 1,
  "total": 4,
  "last_page": 4,
  "from": 1,
  "to": 1,
  "first_page_url": "https://layer8.example.com/api/v1/inventory?kind=compute_node&per_page=1&page=1",
  "last_page_url": "https://layer8.example.com/api/v1/inventory?kind=compute_node&per_page=1&page=4",
  "next_page_url": "https://layer8.example.com/api/v1/inventory?kind=compute_node&per_page=1&page=2",
  "prev_page_url": null,
  "path": "https://layer8.example.com/api/v1/inventory",
  "links": []
}
```

`next_page_url` membawa `kind`, `client`, dan `per_page` yang sama, dan bernilai `null` di halaman terakhir. Urutannya tetap: per jenis, lalu per `id`.

### `GET /api/v1/problems`

Yang ditampilkan halaman Masalah.

- `problems`: masalah tiap item. Isinya `code`, `severity` (`error`, `warning`, atau `info`), `entity` (`entity_type` dan `id` item-nya), `label`, `host`, dan `values` yang menjelaskannya.
- `interruptions`: yang membuat data Layer8 tidak lagi diperbarui, seperti queue yang berhenti atau akun dan server yang tidak bisa dibaca. `kind` menyebut jenisnya (`process`, `account`, atau `server`), dan `since` kapan terakhir berhasil.
- `installation`: masalah instalasi Layer8 sendiri, seperti backup Layer8 yang gagal. Hanya terisi untuk token admin yang membaca semua klien.

### `GET /api/v1/topology`

Peta halaman Topologi, sebagai titik dan garis.

- `nodes`: `id`, `parent_id` (kelompok tempatnya), `group`, `layer` (`internet`, `dns`, `edge`, `ip`, `nat`, `proxy`, `compute`, `app`, `data`, atau `external`), `kind`, `name`, `detail` (misalnya alamat atau port), `count` (isi kelompok), `problem`, dan `item` (`kind` dan `id` item inventarisnya, atau `null`).
- `edges`: `source` dan `target` (`id` dari `nodes`), `kind` (`request` untuk jalur permintaan, `dependency` untuk ketergantungan), `label`, dan `problem`.

### `GET /api/v1/renewals`

Yang ditampilkan halaman Segera habis:

- `subscriptions`: langganan dengan `expires_on`, `auto_renew`, harga, item yang dicakupnya (`covers`), dan biaya per bulan per project.
- `certificates`: sertifikat dengan `hostnames`, `issuer`, dan kapan berakhir.
- `costs`: biaya per bulan tiap project, per mata uang.

### `GET /api/v1/ansible`

JSON yang dicetak `ansible-inventory --list`, untuk [inventory script](https://docs.ansible.com/ansible/latest/dev_guide/developing_inventory.html) Ansible. Isinya semua server yang belum `decommissioned`:

- Kelompok per klien (`client_<nama>`), project (`project_<nama>`), environment (`environment_<nama>`), dan kategori (`category_host`, `category_cluster`, `category_managed_platform`). Nama kelompok hanya berisi `a` sampai `z`, angka, dan `_`.
- Nama host adalah nama server, dengan spasi dan tanda lain diganti `-`. Kalau dua server bernama sama, keduanya tetap ada, dengan `_<id>` di belakangnya.
- `_meta.hostvars` berisi `ansible_host`, `ansible_port`, dan `ansible_user` dari koneksi SSH server di Layer8, atau IP publik yang tercatat kalau tidak ada koneksi. Kunci SSH dan password tidak pernah ikut. Ada juga `layer8_id`, `layer8_name`, `layer8_category`, `layer8_host_type`, `layer8_environment`, `layer8_clients`, dan `layer8_projects`.

Pakai `layer8_id` untuk menunjuk server yang sama dari waktu ke waktu, karena nama host bisa berubah kalau server lain diberi nama yang sama.

### `GET /api/v1/terraform`

Satu item sebagai map datar berisi teks, bentuk yang diterima data source [`external`](https://registry.terraform.io/providers/hashicorp/external/latest/docs/data-sources/external) Terraform.

| Parameter | Isinya |
| --- | --- |
| `kind` | Wajib, jenis item. |
| `name` atau `id` | Wajib salah satu. |
| `client` | Untuk memilih di antara item bernama sama milik klien berbeda. |

```json
{
  "kind": "compute_node",
  "id": "2",
  "name": "vm-app-1",
  "lifecycle": "active",
  "client_ids": "1",
  "project_ids": "1",
  "fields.category": "host",
  "fields.host_type": "vm",
  "fields.provider_ref": "",
  "fields.attributes": "{}",
  "links.environment_id": "environment:1",
  "links.runs_on": "compute_node:1"
}
```

Kolom ditulis `fields.<nama>`, dan item yang ditunjuk ditulis `links.<via>` sebagai `jenis:id`, dipisah koma kalau lebih dari satu. Daftar dipisah koma, `null` menjadi teks kosong, dan isi bertingkat ditulis sebagai JSON. Kalau beberapa item bernama sama, jawabannya `422`, dan item yang dimaksud diminta dengan `id`.

`external` hanya menerima map datar berisi teks, jadi pakai alamat ini untuk `external`. Untuk daftar atau bentuk bertingkat, pakai data source `http` dengan `jsondecode` di alamat lain, seperti contoh di bawah.

## Contoh

Contoh di bawah memakai dua variabel:

```shell
export LAYER8_URL=https://layer8.example.com
export LAYER8_TOKEN=l8_...
```

### curl

```shell
curl -fsS -H "Authorization: Bearer $LAYER8_TOKEN" "$LAYER8_URL/api/v1/inventory?kind=compute_node&per_page=1000"
```

### Skrip shell

Mencetak nama semua server, halaman demi halaman, dengan [jq](https://jqlang.org):

```shell
#!/bin/sh
set -eu
url="$LAYER8_URL/api/v1/inventory?kind=compute_node&per_page=100"
while [ -n "$url" ]; do
    page=$(curl -fsS -H "Authorization: Bearer $LAYER8_TOKEN" "$url")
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
exec curl -fsS -H "Authorization: Bearer $LAYER8_TOKEN" "$LAYER8_URL/api/v1/ansible"
```

Karena jawabannya sudah berisi `_meta.hostvars`, Ansible tidak memanggil `--host` untuk tiap server.

```shell
ansible-inventory -i layer8.sh --graph
ansible client_klien_contoh -i layer8.sh -m ping
ansible-playbook -i layer8.sh site.yml --limit environment_production
```

### Terraform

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

Banyak item dengan `http` dan `jsondecode`:

```hcl
data "http" "servers" {
  url = "${var.layer8_url}/api/v1/inventory?kind=compute_node&per_page=1000"
  request_headers = {
    Authorization = "Bearer ${var.layer8_token}"
  }

  lifecycle {
    postcondition {
      condition     = self.status_code == 200
      error_message = "Layer8 menjawab ${self.status_code}."
    }
  }
}

locals {
  servers = jsondecode(data.http.servers.response_body).data
}

output "server_names" {
  value = [for server in local.servers : server.name]
}
```

Satu item dengan `external`. Program-nya menerima `query` di stdin, jadi simpan ini sebagai `layer8-item.sh` di sebelah file Terraform:

```shell
#!/bin/sh
set -eu
query=$(jq -r '@uri "kind=\(.kind)&name=\(.name)"')
exec curl -fsS -H "Authorization: Bearer $LAYER8_TOKEN" "$LAYER8_URL/api/v1/terraform?$query"
```

```hcl
data "external" "app_server" {
  program = ["sh", "${path.module}/layer8-item.sh"]
  query = {
    kind = "compute_node"
    name = "vm-app-1"
  }
}

output "app_server_site" {
  value = data.external.app_server.result["fields.site"]
}
```

`layer8-item.sh` membaca `LAYER8_URL` dan `LAYER8_TOKEN` dari lingkungan tempat Terraform dijalankan.
