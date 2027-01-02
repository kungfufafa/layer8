import { cleanup, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vite-plus/test';

import { hideSetup } from '@/hooks/use-setup-hidden';
import Home from '@/pages/Home';
import type { EntityType, Listing } from '@/types/inventory';

const mock = vi.hoisted(() => ({ role: 'admin', directory: [] as Listing[] }));

vi.mock('@inertiajs/react', async (importOriginal) => ({
    ...(await importOriginal()),
    usePage: () => ({
        url: '/',
        props: {
            user: { name: 'Rani', role: mock.role, sees_every_client: true, closed: [] },
            directory: mock.directory,
        },
    }),
    usePoll: () => {},
    Link: ({ href, children }: { href: string; children: React.ReactNode }) => <a href={href}>{children}</a>,
}));
vi.mock('@/hooks/use-scope', () => ({ useScope: () => ({ scope: null, includes: () => true }) }));
vi.mock('@/components/page', () => ({
    Page: ({ actions, children }: { actions: React.ReactNode; children: React.ReactNode }) => (
        <div>
            {actions}
            {children}
        </div>
    ),
    Sections: ({ children }: { children: React.ReactNode }) => <div>{children}</div>,
    Section: ({ title, action, children }: { title: string; action?: React.ReactNode; children: React.ReactNode }) => (
        <section aria-label={title}>
            {action}
            {children}
        </section>
    ),
    Empty: ({ children }: { children: React.ReactNode }) => <p>{children}</p>,
}));
vi.mock('@/components/home/add-menu', () => ({ AddMenu: () => <button type="button">Tambah</button> }));

const listing = (entity_type: EntityType): Listing => ({
    entity_type,
    id: 1,
    label: entity_type,
    lifecycle: null,
    projects: [],
    client_id: null,
});
const nothing = { account: false, server: false, telegram: false, storage: false, backup: false, ai: false };

const renderHome = (setup = {}) =>
    render(
        <Home
            problems={[]}
            admin_problems={[]}
            interruptions={[]}
            monitors={[]}
            backed_up={[]}
            renewals={[]}
            sync={{ sources: 0, failures: 0, checked_at: null, differences: 0 }}
            setup={{ ...nothing, ...setup }}
            open_windows={[]}
        />,
    );
const currentStep = () => document.querySelector('[aria-current=step] h3')?.textContent;
const linkOf = (text: string) => screen.queryByText(text)?.closest('a')?.getAttribute('href');

beforeEach(() => {
    mock.role = 'admin';
    mock.directory = [listing('environment')];
    localStorage.clear();
});
afterEach(cleanup);

it('starts a new admin at filling the inventory, and offers nothing else yet', () => {
    renderHome();

    expect(screen.getByLabelText('Selamat datang, Rani')).toBeTruthy();
    expect(currentStep()).toBe('Masukkan domain dan server Anda');
    expect(linkOf('Cloudflare')).toBe('/syncs?connect=account&source=cloudflare&back=%2F');
    expect(linkOf('Hubungkan server')).toBe('/syncs?connect=server&back=%2F');
    expect(linkOf('Mulai mencatat')).toBe('/paths/create?back=%2F');
    expect(screen.queryByText('Telegram')).toBeNull();
    expect(screen.queryByText('Tambah')).toBeNull();
});

it('goes on to the alerts once something is recorded, however it got there', () => {
    mock.directory = [listing('subdomain')];
    renderHome();

    expect(currentStep()).toBe('Pilih ke mana Layer8 mengabari');
    expect(linkOf('Telegram')).toBe('/monitors?connect=telegram&back=%2F');
    expect(linkOf('Lihat petanya')).toBe('/topology?back=%2F');
    expect(screen.queryByText('Cloudflare')).toBeNull();
    expect(screen.getByText('Tambah')).toBeTruthy();
});

it('offers the map only when there is a subdomain on it', () => {
    mock.directory = [listing('compute_node')];
    renderHome({ account: true });

    expect(currentStep()).toBe('Pilih ke mana Layer8 mengabari');
    expect(screen.queryByText('Lihat petanya')).toBeNull();
});

it('leaves only what may be skipped after both steps', () => {
    mock.directory = [listing('subdomain')];
    renderHome({ account: true, telegram: true });

    expect(currentStep()).toBeUndefined();
    expect(screen.getByLabelText('Lengkapi kalau perlu')).toBeTruthy();
});

it('stays hidden for someone who hid it, unless nothing is recorded', () => {
    hideSetup();
    mock.directory = [listing('subdomain')];
    renderHome();
    expect(currentStep()).toBeUndefined();
    cleanup();

    mock.directory = [];
    renderHome();
    expect(currentStep()).toBe('Masukkan domain dan server Anda');
});

it('tells the others who can fill the inventory', () => {
    mock.role = 'viewer';
    renderHome();
    expect(screen.getByText(/setelah admin menghubungkan/).textContent).not.toContain('Tambah');
    expect(currentStep()).toBeUndefined();
    cleanup();

    mock.role = 'editor';
    renderHome();
    expect(screen.getByText(/setelah admin menghubungkan/).textContent).toContain('mencatatnya sendiri lewat Tambah');
});
