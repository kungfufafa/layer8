import { expect, test } from 'vite-plus/test';

import { filterProblemView } from '@/components/topology/problem-view';
import type { TopologyItem, TopologyView } from '@/types/topology';

const item = (id: string, extra: Partial<TopologyItem> = {}): TopologyItem => ({
    id,
    parentId: null,
    group: false,
    layer: 'dns',
    kind: 'subdomain',
    title: id,
    subtitle: '',
    icon: 'lucide:globe',
    mono: false,
    scale: null,
    count: null,
    problem: false,
    project: 'Toko',
    entityType: 'subdomain',
    entityId: 1,
    ...extra,
});

const view = (items: TopologyItem[], edges: TopologyView['edges'] = []): TopologyView => ({
    items,
    edges,
    open: items.filter((entry) => entry.group).map((entry) => entry.id),
    focus: null,
    subdomains: [{ id: 1, host: 'app.example' }],
});

test('keeps problem items, the request path around them, and the boxes that hold them', () => {
    const filtered = filterProblemView(
        view(
            [
                item('project', { group: true, parentId: null, title: 'Toko' }),
                item('dns', { parentId: 'project', problem: true, title: 'app.example' }),
                item('ip', { parentId: 'project', layer: 'ip', title: '198.51.100.10' }),
                item('ok', { parentId: 'project', title: 'ok.example' }),
            ],
            [
                { id: 'e1', source: 'dns', target: 'ip', label: '', kind: 'request', problem: false },
                { id: 'e2', source: 'ok', target: 'ip', label: '', kind: 'request', problem: false },
            ],
        ),
    );

    expect(filtered.items.map(({ id }) => id)).toEqual(['project', 'dns', 'ip']);
    expect(filtered.edges.map(({ id }) => id)).toEqual(['e1']);
    expect(filtered.open).toEqual(['project']);
});

test('returns no items when nothing is marked as a problem', () => {
    const filtered = filterProblemView(view([item('dns'), item('ip', { layer: 'ip' })]));

    expect(filtered.items).toEqual([]);
    expect(filtered.edges).toEqual([]);
});
