import type { IssueKind, ListFault, Purpose, ZoneFinding, ZoneIssue } from '@/types/zones';

export const issueKinds = {
    conflict: { label: 'Bentrok', hint: 'Isinya saling bertentangan, jadi ada yang tidak jalan.', color: 'red' },
    missing: { label: 'Kurang', hint: 'Sebaiknya ada, tapi belum dibuat.', color: 'orange' },
    useless: { label: 'Sisa lama', hint: 'Sudah tidak dipakai apa pun. Aman dihapus.', color: 'sky' },
    unsure: { label: 'Perlu diputuskan', hint: 'Sepertinya tidak dipakai, tapi cuma Anda yang tahu.', color: 'gray' },
} as const satisfies Record<IssueKind, unknown>;

export const purposes: Record<Purpose, string> = {
    host: 'Website atau aplikasi',
    mail_server: 'Server email masuk (MX)',
    mail_host: 'Nama server email',
    mail_setup: 'Pengaturan aplikasi email',
    webmail: 'Webmail',
    panel: 'Panel hosting',
    sender_list: 'Daftar pengirim email (SPF)',
    sender_key: 'Kunci pengirim email (DKIM)',
    sender_policy: 'Aturan pengirim email (DMARC)',
    proof: 'Bukti kepemilikan domain',
    certificate_proof: 'Bukti untuk SSL',
    certificate_rule: 'Aturan penerbit SSL',
    nameserver: 'Nameserver',
    service: 'Layanan lain',
    other: 'Lainnya',
};

/** What changes at a hosting that is told whether the email of a domain is its own. */
export const describeRouting = (isLocal: boolean) =>
    `Email Routing di hosting diganti ke ${isLocal ? 'Local' : 'Remote'} Mail Exchanger.`;

/** What a place with mailboxes is called. */
export const nameOfPlace = (place: string) => (place === 'server' ? 'server hosting' : place);

/** Starts a line with the name of a place. A service such as iCloud keeps its own spelling. */
export const startWithPlace = (text: string) => text.replace(/^server hosting/, 'Server hosting');

const faults: Record<ListFault['kind'], (detail: string) => string> = {
    repeated: () => 'Ada lebih dari satu, jadi penerima mengabaikan semuanya.',
    glued: (detail) => `“${detail}” menempel di belakangnya, padahal harus jadi TXT sendiri.`,
    invalid_term: (detail) => `“${detail}” bukan bagian SPF yang sah.`,
    empty_include: (detail) => `${detail} tidak punya daftar pengirim.`,
    missing_sender: (detail) => `${detail} belum diizinkan mengirim.`,
    old_sender: (detail) => `${detail} masih boleh mengirim. Hapus kalau sudah tidak dipakai.`,
};

type Describe = (finding: ZoneFinding, home: string) => { title: string; hint: string };

const describers: Record<ZoneIssue, Describe> = {
    mail_split: ({ about }, home) => ({
        title: 'Email masuk ke beberapa tempat',
        hint: home
            ? `Kotak suratnya di ${home}. MX ke tempat lain membuat sebagian email nyasar.`
            : `MX-nya mengarah ke ${about.map(nameOfPlace).join(' dan ')}. Pilih dulu yang dipakai di atas.`,
    }),
    mail_verification: () => ({
        title: 'MX untuk verifikasi Google',
        hint: 'Dulu dipakai sekali untuk membuktikan domain ini milik Anda.',
    }),
    mail_setup_elsewhere: (_, home) => ({
        title: 'Aplikasi email diarahkan ke tempat yang salah',
        hint: `Outlook dan HP membaca ini saat akun ditambahkan. Padahal kotak suratnya di ${home}.`,
    }),
    mail_setup_unused: () => ({
        title: 'Pengaturan aplikasi email tidak terpakai',
        hint: 'Domain ini tidak menerima email.',
    }),
    old_webmail: (_, home) => ({
        title: 'Webmail membuka kotak surat yang lama',
        hint: `Isinya email di hosting, bukan yang di ${home}. Email baru tidak masuk ke sana.`,
    }),
    mail_host_unused: (_, home) => ({
        title: 'Nama server email yang lama',
        hint: `Emailnya sudah di ${home}. Cek dulu tidak ada website atau printer yang masih mengirim lewat nama ini.`,
    }),
    hosting_keeps_mail: ({ about }, home) => ({
        title: 'Hosting menahan email domain ini',
        hint: `${about.join(', ')} mengira kotak suratnya di sana, jadi email dari website sendiri tidak sampai ke ${home}. Email Routing-nya diganti ke Remote.`,
    }),
    panel_hosts: () => ({
        title: 'Jalan pintas ke panel hosting',
        hint: 'Biasanya dibuat otomatis. Boleh dihapus kalau panel dan FTP-nya dibuka lewat alamat hosting.',
    }),
    old_hosting: () => ({
        title: 'Jalan pintas ke hosting lama',
        hint: 'Website dan emailnya sudah tidak ada di server itu.',
    }),
    key_revoked: () => ({ title: 'Kunci DKIM yang sudah dicabut', hint: 'Isinya kosong.' }),
    key_unused: ({ about, kind }, home) => ({
        title: `Kunci DKIM ${about.join(', ')}`,
        hint:
            kind === 'unsure'
                ? `Emailnya sudah di ${home}, tapi SPF masih mengizinkan ${about.join(', ')} mengirim.`
                : `Emailnya sudah di ${home}, dan SPF tidak mengizinkan ${about.join(', ')} mengirim.`,
    }),
    key_of_hosting: ({ kind }) => ({
        title: 'Kunci DKIM dari hosting',
        hint:
            kind === 'unsure'
                ? 'Masih dipakai kalau websitenya mengirim email sendiri, misalnya dari formulir kontak.'
                : 'SPF tidak mengizinkan hosting mengirim email, jadi kunci ini tidak dipakai.',
    }),
    spf_broken: ({ faults: found, kind }) => ({
        title: kind === 'unsure' ? 'SPF masih mengizinkan layanan lain' : 'SPF salah, email gampang masuk spam',
        hint: found.map(({ kind, detail }) => faults[kind](detail ?? '')).join(' '),
    }),
    spf_missing: () => ({
        title: 'Belum ada SPF',
        hint: 'Penerima tidak tahu siapa yang boleh mengirim email atas nama domain ini.',
    }),
    dmarc_repeated: () => ({
        title: 'DMARC ada lebih dari satu',
        hint: 'Penerima mengabaikan semuanya. Yang paling lengkap tetap dipakai.',
    }),
    dmarc_missing: () => ({
        title: 'Belum ada DMARC',
        hint: 'Gmail dan Yahoo ikut melihatnya. Yang ini cuma memantau, tidak memblokir apa pun.',
    }),
    temporary_proof: () => ({
        title: 'Bukti SSL yang sudah selesai dipakai',
        hint: 'Cuma dibaca sekali saat SSL dibuat. Nanti dibuat baru kalau perlu lagi.',
    }),
    proof_unused: ({ about }) => ({
        title: `Bukti kepemilikan untuk ${about.join(', ')}`,
        hint: 'Emailnya tidak di sana. Hapus kalau layanan lain dari sana juga tidak dipakai.',
    }),
    dead_alias: ({ about }) => ({
        title: 'Mengarah ke nama yang sudah tidak ada',
        hint: `${about.join(', ')} sudah tidak ada. Kalau didaftarkan orang lain, isinya bisa muncul di domain Anda.`,
    }),
    retired_server: ({ about }) => ({
        title: 'Mengarah ke server yang sudah dihentikan',
        hint: about.join(', '),
    }),
    not_served: () => ({
        title: 'Tidak ada aplikasinya',
        hint: 'Servernya tidak punya aturan untuk nama ini, jadi yang muncul cuma halaman bawaan.',
    }),
    long_down: () => ({
        title: 'Tidak menjawab lebih dari seminggu',
        hint: 'Hapus kalau aplikasinya memang sudah tidak ada.',
    }),
};

export const describeFinding = (finding: ZoneFinding, home: string | null) =>
    describers[finding.code](finding, home ? nameOfPlace(home) : '');

/** Tells findings apart, because one mistake can be both certain and not. */
export const idOf = ({ code, kind }: Pick<ZoneFinding, 'code' | 'kind'>) => `${code}:${kind}`;

/** Whether a finding is settled as a whole, instead of record by record. */
export const isWhole = ({ code, add }: ZoneFinding) => add.length > 0 || code === 'hosting_keeps_mail';

/** The first part of a name, which is how most DNS panels show it. */
export function shortName(name: string, domain: string) {
    return name === domain ? '@' : name.endsWith(`.${domain}`) ? name.slice(0, -domain.length - 1) : name;
}
