import { queryOf } from '@/lib/navigation';
import { isUrgent } from '@/lib/overview';
import { type SectionKey, sectionKeys, sectionOf } from '@/lib/sections';
import type { AdminProblem, Problem } from '@/types/inventory';

/** What the list of problems is narrowed down to, as the link to it says. */
export interface ProblemFilter {
    kind?: string;
    section?: SectionKey;
    /** Leaves out what is only info. */
    urgent?: boolean;
}

export function problemsHref({ kind, section, urgent }: ProblemFilter) {
    const query = new URLSearchParams({
        ...(section && { section }),
        ...(kind && { kind }),
        ...(urgent && { urgent: '1' }),
    });

    return query.size > 0 ? `/problems?${query}` : '/problems';
}

export function problemFilterOf(url: string): ProblemFilter {
    const query = queryOf(url);

    return {
        kind: query.get('kind') ?? undefined,
        section: sectionKeys.find((key) => key === query.get('section')),
        urgent: query.has('urgent'),
    };
}

/** What isn't in the inventory is in no section either. */
export function passes({ kind, section, urgent }: ProblemFilter, problem: Problem | AdminProblem) {
    return (
        (!kind || problem.code === kind) &&
        (!section || ('entity' in problem && sectionOf[problem.entity.entity_type] === section)) &&
        (!urgent || isUrgent(problem))
    );
}
