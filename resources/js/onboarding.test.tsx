import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vite-plus/test';

import type { Contents } from '@/components/onboarding/check-step';
import Installing from '@/pages/Onboarding/Installing';
import Joining from '@/pages/Onboarding/Joining';
import type { LinkedAccount, Listing } from '@/types/inventory';
import type { Channel } from '@/types/monitors';

const mock = vi.hoisted(() => ({
    url: '/onboarding',
    role: 'admin',
    seesEveryClient: true,
    directory: [] as Listing[],
    visit: vi.fn(),
    post: vi.fn(),
}));

vi.mock('@inertiajs/react', async (importOriginal) => ({
    ...(await importOriginal()),
    usePage: () => ({
        url: mock.url,
        props: {
            user: {
                name: 'Rani',
                email: 'rani@example.com',
                role: mock.role,
                sees_every_client: mock.seesEveryClient,
                closed: [],
            },
            directory: mock.directory,
        },
    }),
    router: { visit: mock.visit, post: mock.post },
    Head: () => null,
    Link: ({ href, children }: { href: string; children: React.ReactNode }) => <a href={href}>{children}</a>,
}));

const account: LinkedAccount = {
    id: 1,
    source: 'hostinger',
    name: 'Hostinger',
    address: null,
    provider: null,
    synced_at: '2027-01-02T00:00:00Z',
    failure: null,
    domains: 7,
    records: 12,
    servers: 1,
    subscriptions: 0,
    tunnels: 0,
    programs: 0,
    resources: 0,
    forwards: 0,
    firewall_rules: null,
    apps: 0,
    left_out: 0,
    unread: [],
};
const contents: Contents = {
    account_id: 1,
    domains: ['toko.example', 'kantor.example'],
    servers: ['server-toko'],
    is_recorded: false,
};
const channel: Channel = {
    id: 3,
    name: 'Telegram',
    kind: 'telegram',
    chat_id: '1',
    chat_name: 'Rani',
    topic_id: null,
    is_silent: false,
    is_paused: false,
    timezone: 'Asia/Jakarta',
    down_message: '',
    up_message: '',
    certificate_message: '',
    problem_message: '',
    sent_at: null,
    failure: null,
    failed_at: null,
    failing_since: null,
    retry_at: null,
    is_waiting: false,
};

const renderInstalling = (props = {}) =>
    render(<Installing accounts={[]} contents={[]} connections={[]} channels={[]} can_email {...props} />);
const title = () => screen.getByRole('heading', { level: 1 }).textContent;
const click = (name: string) => fireEvent.click(screen.getByRole('button', { name }));

beforeEach(() => {
    mock.url = '/onboarding';
    mock.role = 'admin';
    mock.seesEveryClient = true;
    mock.directory = [];
    vi.clearAllMocks();
});
afterEach(cleanup);

it('says first what there is to do, and then asks one thing at a time', () => {
    renderInstalling();

    expect(title()).toBe('Selamat datang, Rani');
    click('Mulai');
    expect(mock.visit).toHaveBeenCalledWith('/onboarding?step=source');
});

it('offers every provider by name, and ways around them', () => {
    mock.url = '/onboarding?step=source';
    renderInstalling();

    expect(title()).toBe('Di mana domain atau server Anda?');
    expect(screen.getByRole('button', { name: 'Cloudflare' })).toBeTruthy();
    expect(screen.getByText('Catat').closest('a')?.getAttribute('href')).toBe('/paths/create');

    click('Hostinger');
    expect(screen.getByRole('dialog')).toBeTruthy();
    expect((screen.getByLabelText('Nama akun') as HTMLInputElement).value).toBe('Hostinger');
});

it('shows whose account it is, and records it only when the person agrees', () => {
    renderInstalling({ accounts: [account], contents: [contents] });

    expect(title()).toBe('Ini yang ditemukan. Benar milik Anda?');
    expect(screen.getByText('Belum ada yang dicatat. Cocokkan dulu, baru lanjut.')).toBeTruthy();
    expect(screen.getByLabelText('Hostinger').textContent).toContain('toko.example, kantor.example, dan 5 lainnya');

    for (const [answer, next] of [
        ['Ya, lanjut', 'alerts'],
        ['Ya, dan tambah yang lain', 'source'],
    ]) {
        vi.clearAllMocks();
        click(answer);
        expect(mock.post).toHaveBeenCalledWith('/onboarding/records', {}, expect.anything());
        expect(mock.visit).not.toHaveBeenCalled();
        mock.post.mock.calls[0][2].onSuccess();
        expect(mock.visit).toHaveBeenCalledWith(`/onboarding?step=${next}`);
    }
});

it('tells what happens to the data of a wrong account', () => {
    renderInstalling({ accounts: [account], contents: [contents] });
    click('Bukan yang ini');
    expect(screen.getByRole('alertdialog').textContent).toContain('tidak ada yang tertinggal');
    cleanup();

    renderInstalling({ accounts: [account], contents: [{ ...contents, is_recorded: true }] });
    click('Bukan yang ini');
    expect(screen.getByRole('alertdialog').textContent).toContain('sudah telanjur dicatat');
});

it('warns about an account without anything in it', () => {
    const empty = { ...account, domains: 0, records: 0, servers: 0 };
    renderInstalling({ accounts: [empty], contents: [{ ...contents, domains: [], servers: [] }] });

    expect(screen.getByText(/Akun ini kosong/)).toBeTruthy();
});

it('asks where to send alerts, and has the person try it', () => {
    mock.url = '/onboarding?step=alerts';
    renderInstalling({ can_email: false });
    expect(title()).toBe('Ke mana Layer8 harus mengabari?');
    expect(screen.getByRole('button', { name: 'Tambah email' }).hasAttribute('disabled')).toBe(true);
    expect(screen.getByRole('button', { name: 'Nanti saja' })).toBeTruthy();
    cleanup();

    renderInstalling({ channels: [channel] });
    expect(title()).toBe('Pastikan kabarnya sampai');
    click('Kirim pesan tes');
    expect(mock.post.mock.calls[0].slice(0, 2)).toEqual(['/channel-tests', { notification_channel_id: 3 }]);
});

it('goes on where someone left, and never checks what is not there', () => {
    mock.url = '/onboarding?step=check';
    renderInstalling();
    expect(title()).toBe('Di mana domain atau server Anda?');
    cleanup();

    mock.url = '/onboarding';
    renderInstalling({ accounts: [account], contents: [contents], channels: [channel] });
    expect(title()).toBe('Layer8 siap dipakai');
    click('Buka Beranda');
    expect(mock.post).toHaveBeenCalledWith('/onboarding', {}, expect.anything());
});

it('says at the end that nobody is told yet', () => {
    mock.url = '/onboarding?step=done';
    renderInstalling({ accounts: [account], contents: [contents] });

    expect(screen.getByText('Belum ada tempat dikabari')).toBeTruthy();
    click('Pilih sekarang');
    expect(mock.visit).toHaveBeenCalledWith('/onboarding?step=alerts');
});

it('has someone who was added choose a password of their own first', () => {
    mock.role = 'viewer';
    render(<Joining />);

    expect(title()).toBe('Selamat datang, Rani');
    expect(screen.getByLabelText('Password dari admin')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Ganti password' }).hasAttribute('disabled')).toBe(true);
    click('Nanti saja');
    expect(mock.visit).toHaveBeenCalledWith('/onboarding?step=role');
});

it('tells each role what it may do, and who sees only a part that it is one', () => {
    mock.url = '/onboarding?step=role';
    for (const [role, said] of [
        ['admin', 'DNS yang diterapkan langsung berlaku'],
        ['editor', 'Tidak mengubah apa pun di luar Layer8'],
        ['viewer', 'Tidak bisa mengubah apa pun'],
    ]) {
        mock.role = role;
        render(<Joining />);
        expect(screen.getByText(said)).toBeTruthy();
        expect(screen.queryByText('Yang terlihat hanya bagian Anda')).toBeNull();
        cleanup();
    }

    mock.seesEveryClient = false;
    render(<Joining />);
    expect(screen.getByText('Yang terlihat hanya bagian Anda')).toBeTruthy();
});
