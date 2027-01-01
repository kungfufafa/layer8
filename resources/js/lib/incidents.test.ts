import { describe, expect, it } from 'vite-plus/test';

import { canPlanWorkFor, incidentOfMonitor, incidentOfProblem, questionAbout, summaryOf } from '@/lib/incidents';
import { formatDateTime, keyOf, zoneName } from '@/lib/inventory';
import type { EntityKey, Listing, Problem } from '@/types/inventory';
import type { WatchedMonitor } from '@/types/monitors';

const origin = 'https://layer8.example.com';
const abilities = { canEdit: true, canSync: true };

const listings = [
    { entity_type: 'subdomain', id: 4, label: 'app.example.com', projects: [3] },
    { entity_type: 'project', id: 3, label: 'Toko Online', projects: [3] },
] as Listing[];
const find = (key: EntityKey) => listings.find((listing) => keyOf(listing) === keyOf(key));

const problem: Problem = {
    code: 'not_answering',
    severity: 'error',
    entity: { entity_type: 'subdomain', id: 4 },
    label: 'app.example.com',
    host: null,
    values: { reason: 'Terlalu lama tidak menjawab.' },
};

const monitor = {
    id: 9,
    name: 'app.example.com',
    entity: { entity_type: 'subdomain', id: 4 },
    place: 'server-1',
    status: 'down',
    is_paused: false,
    failing_since: '2026-12-24T07:02:00Z',
    failure: 'Terlalu lama tidak menjawab.',
    runbook_url: 'https://wiki.example.com/app',
    incident_url: null,
} as WatchedMonitor;

describe('summaryOf', () => {
    it('tells a problem in plain text, with what helps to place it', () => {
        const incident = incidentOfProblem(
            { ...problem, runbook_url: 'https://wiki.example.com/app', incident_url: 'https://insiden.example.com/7' },
            abilities,
            find,
        );

        expect(summaryOf(incident, origin)).toBe(
            [
                '🔴 app.example.com: mati',
                'Terlalu lama tidak menjawab.',
                'Di: app.example.com (Subdomain)',
                'Project: Toko Online',
                'Runbook: https://wiki.example.com/app',
                'Insiden: https://insiden.example.com/7',
                'Layer8: https://layer8.example.com/subdomains?item=4',
            ].join('\n'),
        );
    });

    it('leaves out what is not known', () => {
        const summary = summaryOf(
            incidentOfProblem(problem, abilities, () => undefined),
            origin,
        );

        expect(summary).toContain('Di: app.example.com (Subdomain)');
        expect(summary).not.toMatch(/Project|Runbook|Insiden|undefined|null/);
    });

    it('tells since when a monitor fails, in which time zone, and where to look', () => {
        expect(summaryOf(incidentOfMonitor(monitor)!, origin)).toBe(
            [
                '🔴 app.example.com: mati',
                'Terlalu lama tidak menjawab.',
                `Gagal sejak: ${formatDateTime('2026-12-24T07:02:00Z')} ${zoneName()}`,
                'Ada di: server-1',
                'Runbook: https://wiki.example.com/app',
                'Layer8: https://layer8.example.com/monitors?monitor=9',
            ].join('\n'),
        );
    });
});

describe('incidentOfMonitor', () => {
    it('is nothing while the last check went well', () => {
        expect(incidentOfMonitor({ ...monitor, status: 'up', failing_since: null, failure: null })).toBeNull();
    });

    it('is nothing while it is paused, or after it, when the failure from before is still there', () => {
        const stale = { ...monitor, failing_since: null };

        expect(incidentOfMonitor({ ...stale, is_paused: true })).toBeNull();
        expect(incidentOfMonitor({ ...stale, status: 'up' })).toBeNull();
    });

    it('does not call something down that is still being checked again', () => {
        const incident = incidentOfMonitor({ ...monitor, status: 'up' })!;

        expect(incident.title).toBe('app.example.com: dicek ulang');
        expect(incident.mark).toBe('🟠');
    });
});

describe('questionAbout', () => {
    it('gives the AI what is wrong and why before the question', () => {
        expect(questionAbout(incidentOfMonitor(monitor)!)).toBe(
            'app.example.com: mati\nTerlalu lama tidak menjawab.\n\nKenapa ini terjadi, dan apa yang harus dicek duluan?',
        );
    });
});

describe('canPlanWorkFor', () => {
    it('is for what goes quiet during work, and only where the person may change it', () => {
        expect(canPlanWorkFor(problem)).toBe(true);
        expect(canPlanWorkFor({ ...problem, code: 'tunnel_down' })).toBe(true);
        expect(canPlanWorkFor({ ...problem, code: 'profile_owner' })).toBe(false);
        expect(canPlanWorkFor({ ...problem, is_unchangeable: true })).toBe(false);
    });
});
