import { expect, test } from 'vite-plus/test';

import { passes, problemFilterOf, problemsHref } from '@/lib/problem-filter';
import type { AdminProblem, EntityType, Problem, Severity } from '@/types/inventory';

const problem = (code: string, severity: Severity, entity_type: EntityType): Problem => ({
    code,
    severity,
    entity: { entity_type, id: 1 },
    label: 'Contoh',
    host: null,
    values: {},
});

const problems = [
    problem('dns_dangling', 'error', 'subdomain'),
    problem('project_missing', 'warning', 'domain'),
    problem('project_missing', 'info', 'domain'),
    problem('project_missing', 'warning', 'compute_node'),
];
const failedBackup: AdminProblem = {
    code: 'backup_failed',
    severity: 'error',
    subject: 'backup_destination:1',
    label: 'Contoh',
    values: {},
};

const shownAt = (url: string) => {
    const filter = problemFilterOf(url);

    return [...problems, failedBackup].filter((one) => passes(filter, one)).length;
};

test('the list shows what its link counted', () => {
    expect(shownAt(problemsHref({}))).toBe(5);
    expect(shownAt(problemsHref({ urgent: true }))).toBe(4);
    expect(shownAt(problemsHref({ kind: 'project_missing' }))).toBe(3);
    expect(shownAt(problemsHref({ kind: 'project_missing', urgent: true }))).toBe(2);
    expect(shownAt(problemsHref({ section: 'domains', urgent: true }))).toBe(2);
    expect(shownAt(problemsHref({ section: 'servers', kind: 'project_missing', urgent: true }))).toBe(1);
});

test('a section that does not exist narrows nothing down', () => {
    expect(shownAt('/problems?section=lainnya')).toBe(5);
});
