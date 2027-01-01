import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vite-plus/test';

import { createInitialState, toPathPayload, type WizardOptions } from '@/lib/path-wizard';
import Create from '@/pages/Paths/Create';

const mock = vi.hoisted(() => ({
    post: vi.fn(),
}));

vi.mock('@inertiajs/react', async (importOriginal) => ({
    ...(await importOriginal()),
    usePage: () => ({
        url: '/paths/create',
        props: { user: { role: 'admin', sees_every_client: true }, directory: [], kinds: [] },
    }),
    router: { post: mock.post, visit: vi.fn(), on: () => () => {} },
    Link: ({ href, children }: { href: string; children: React.ReactNode }) => <a href={href}>{children}</a>,
}));

vi.mock('@/components/paths/path-preview', () => {
    throw new TypeError('Failed to fetch dynamically imported module');
});

vi.mock('@/components/page', () => ({
    Page: ({ children, title }: { children: React.ReactNode; title: string }) => (
        <div>
            <h1>{title}</h1>
            {children}
        </div>
    ),
}));

const options: WizardOptions = {
    subdomains: [],
    dns_records: [],
    ips: [],
    hops: [],
    listeners: [],
    servers: [],
    apps: [],
    deployments: [],
    workloads: [],
    environments: [{ id: 1, name: 'Produksi', class: 'prod' }],
    projects: [],
    networks: [],
};

afterEach(() => {
    cleanup();
    mock.post.mockReset();
});

it('renders the first step and moves through the wizard', () => {
    render(<Create options={options} kinds={[]} duplicate={null} requires_project={false} />);

    expect(screen.getByText('Tambah jalur')).toBeTruthy();
    expect(screen.getByLabelText('Nama subdomain *')).toBeTruthy();

    fireEvent.change(screen.getByLabelText('Nama subdomain *'), { target: { value: 'app.example.com' } });
    fireEvent.click(screen.getByRole('button', { name: /Lanjut/ }));

    expect(screen.getByText('Langkah 2 dari 6: DNS')).toBeTruthy();
    expect(screen.getByLabelText('Jenis record *')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: '2DNS' }));
    expect(screen.getByText('Langkah 2 dari 6: DNS')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: /Sebelumnya/ }));
    expect(screen.getByDisplayValue('app.example.com')).toBeTruthy();
});

it('submits the same payload as toPathPayload after the last step', () => {
    render(<Create options={options} kinds={[]} duplicate={null} requires_project={false} />);

    fireEvent.change(screen.getByLabelText('Nama subdomain *'), { target: { value: 'app.example.com' } });

    for (let step = 0; step < 5; step += 1) {
        fireEvent.click(screen.getByRole('button', { name: /Lanjut/ }));
    }

    fireEvent.click(screen.getByRole('button', { name: /Simpan jalur/ }));

    const state = createInitialState(options, null, false);
    state.subdomain.hostname = 'app.example.com';

    expect(mock.post).toHaveBeenCalledWith('/paths', toPathPayload(state, options), expect.any(Object));
});

it('keeps the wizard usable when the preview fails to load', async () => {
    render(<Create options={options} kinds={[]} duplicate={null} requires_project={false} />);

    expect(await screen.findByLabelText('Nama subdomain *')).toBeTruthy();
    fireEvent.change(screen.getByLabelText('Nama subdomain *'), { target: { value: 'app.example.com' } });
    fireEvent.click(screen.getByRole('button', { name: /Lanjut/ }));

    expect(screen.getByText('Langkah 2 dari 6: DNS')).toBeTruthy();
});
