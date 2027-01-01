import fs from 'node:fs';
import { afterEach, expect, test, vi } from 'vite-plus/test';

import type { AdminProblem, Problem } from '@/types/inventory';

/** What `/api/v1/problems` says of each problem, which `tests/machine_api_examples.rs` checks against the same
 * file. An example without words gets them written here. */
const examples = 'tests/snapshots/problem_words.json';

interface Example {
    problem?: Problem;
    admin?: AdminProblem;
    title?: string;
    text?: string;
}

afterEach(() => {
    vi.unstubAllEnvs();
});

test('problems are told in the words that scripts read', async () => {
    vi.stubEnv('TZ', 'UTC');
    const { describeAdminProblem, describeProblem } = await import('@/lib/problems');
    const written: Example[] = JSON.parse(fs.readFileSync(examples, 'utf8'));

    const told = written.map(({ problem, admin }) => {
        const { title, hint } = problem
            ? describeProblem(problem, { canEdit: false, canSync: false })
            : describeAdminProblem(admin as AdminProblem);

        return { ...(problem ? { problem } : { admin }), title, text: hint };
    });
    if (written.some((example) => example.title === undefined)) {
        fs.writeFileSync(examples, `${JSON.stringify(told, null, 4)}\n`);
    }

    expect(told).toEqual(written);
}, 30_000);

test('every kind of problem has a name for the list that groups them', async () => {
    const { kindNameOf } = await import('@/lib/problems');
    const written: Example[] = JSON.parse(fs.readFileSync(examples, 'utf8'));
    const codes = new Set(written.map(({ problem, admin }) => (problem ?? admin)!.code));

    for (const code of codes) {
        expect(kindNameOf(code), code).not.toBe(code);
    }
});
