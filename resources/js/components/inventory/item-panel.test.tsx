import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vite-plus/test';

import { ItemPanel } from '@/components/inventory/item-panel';
import type { EntityType, Item, KnownSpecs, ServerConnection } from '@/types/inventory';

vi.mock('@inertiajs/react', async (original) => ({
    ...(await original<typeof import('@inertiajs/react')>()),
    usePage: () => ({ url: '/ips', props: { user: { role: 'viewer', closed: [] }, directory: [], kinds: [] } }),
}));

const writeText = vi.fn((_text: string) => Promise.resolve());

beforeEach(() => {
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } });
});

afterEach(() => {
    cleanup();
    vi.clearAllMocks();
    Reflect.deleteProperty(navigator, 'clipboard');
});

const connection = { id: 1, host: '192.0.2.10', port: 2222, username: 'deploy', failure: null } as ServerConnection;

function renderPanel(type: EntityType, label: string, values: object, facts: Partial<Item['facts']> = null) {
    const item = {
        id: 1,
        label,
        values: { lifecycle: 'active', tags: '', notes: '', attributes: {}, ...values },
        links: {},
        hidden_links: {},
        changeable: true,
        not_applicable: [],
        related: [],
        projects: { ids: [], inherited: false },
        facts,
        confirmed: null,
        checked: null,
        relations: [],
    } as Item;
    const nothing = () => {};

    render(<ItemPanel type={type} item={item} problems={[]} onEdit={nothing} onDelete={nothing} onClose={nothing} />);
}

/** What a button puts on the clipboard. */
function copiedBy(name: string) {
    fireEvent.click(screen.getByRole('button', { name }));

    return writeText.mock.lastCall?.[0];
}

describe('ItemPanel', () => {
    it('copies the address of an IP without the network that the title adds', () => {
        renderPanel('ip', '10.0.0.5 (LAN kantor)', { address: '10.0.0.5' });

        expect(copiedBy('Salin 10.0.0.5')).toBe('10.0.0.5');
    });

    it('copies the name of a domain and a subdomain, but not of anything else', () => {
        renderPanel('domain', 'example.com', { name: 'example.com' });
        expect(copiedBy('Salin example.com')).toBe('example.com');
        cleanup();

        renderPanel('subdomain', 'app.example.com', { hostname: 'app.example.com' });
        expect(copiedBy('Salin app.example.com')).toBe('app.example.com');
        cleanup();

        renderPanel('client', 'Toko', { name: 'Toko' });
        expect(screen.queryByRole('button', { name: /^Salin/ })).toBeNull();
    });

    it('copies the command to log in to a server, with its port only when that is another one', () => {
        renderPanel('compute_node', 'web-1', { name: 'web-1' }, { coverage: 'covered', connection });
        expect(copiedBy('Salin perintah SSH')).toBe('ssh -p 2222 deploy@192.0.2.10');
        cleanup();

        renderPanel(
            'compute_node',
            'web-1',
            { name: 'web-1' },
            { coverage: 'covered', connection: { ...connection, port: 22 } },
        );
        expect(copiedBy('Salin perintah SSH')).toBe('ssh deploy@192.0.2.10');
    });

    it('copies only the public IP of a server that it does not know a login for', () => {
        const values = { name: 'web-1', attributes: { recorded_public_ip: '192.0.2.10' } };
        renderPanel('compute_node', 'web-1', values, { coverage: 'covered', connection: null });

        expect(copiedBy('Salin IP publik')).toBe('192.0.2.10');
        expect(screen.queryByRole('button', { name: 'Salin perintah SSH' })).toBeNull();
    });

    it('copies each address that a server has by itself', () => {
        const specs = { disks: [], addresses: ['192.0.2.10', '10.0.0.5'], is_running: null, source: 'SSH' };
        renderPanel(
            'compute_node',
            'web-1',
            { name: 'web-1' },
            { specs: { ...specs, at: '2026-12-24T07:00:00Z' } as unknown as KnownSpecs },
        );

        expect(copiedBy('Salin 192.0.2.10')).toBe('192.0.2.10');
        expect(copiedBy('Salin 10.0.0.5')).toBe('10.0.0.5');
    });

    it('shows a dash for what is blank by choice, apart from what still has to be found out', () => {
        renderPanel('domain', 'example.com', { name: 'example.com' });
        const valueOf = (label: string) => screen.getByTitle(label).closest('div')!.querySelector('dd')!.textContent;

        expect(valueOf('Pemilik akun')).toBe('-');
        expect(valueOf('Hosting')).toBe('-');
        expect(valueOf('Nameserver')).toBe('Belum diketahui');
    });
});
