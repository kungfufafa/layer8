import { entities } from '@/lib/entities';
import { formatDateTime, zoneName } from '@/lib/inventory';
import { monitorStates, stateOf } from '@/lib/monitors';
import { hrefOf } from '@/lib/navigation';
import { type Abilities, describeProblem } from '@/lib/problems';
import type { EntityKey, Listing, Problem, Severity } from '@/types/inventory';
import type { WatchedMonitor } from '@/types/monitors';

/** Something that is wrong, as someone tells others about it. */
export interface Incident {
    mark: string;
    title: string;
    reason: string;
    /** What else helps to place it. Those without a value are left out. */
    facts: [label: string, value: string | null | undefined][];
    /** The page in Layer8 that shows it. */
    href: string;
}

const marks: Record<Severity, string> = { error: '🔴', warning: '🟠', info: '🔵' };

/** Kinds of problems that stay quiet during a maintenance window for what they are about. */
const quietDuringWork = ['not_answering', 'tunnel_down'];

export const canPlanWorkFor = ({ code, is_unchangeable }: Problem) =>
    !is_unchangeable && quietDuringWork.includes(code);

export function incidentOfProblem(
    problem: Problem,
    abilities: Abilities,
    find: (key: EntityKey) => Listing | undefined,
): Incident {
    const { entity, severity, label, runbook_url, incident_url } = problem;
    const { title, hint } = describeProblem(problem, abilities);
    const listing = find(entity);
    const projects = listing?.projects.map((id) => find({ entity_type: 'project', id })?.label).filter(Boolean);

    return {
        mark: marks[severity],
        title,
        reason: hint,
        facts: [
            ['Di', `${listing?.label ?? label} (${entities[entity.entity_type].label})`],
            ['Project', entity.entity_type === 'project' ? null : projects?.join(', ')],
            ['Runbook', runbook_url],
            ['Insiden', incident_url],
        ],
        href: hrefOf(entity),
    };
}

/** What is wrong with a monitor, or nothing while it is up or paused, when an old failure can still be there. */
export function incidentOfMonitor(monitor: WatchedMonitor): Incident | null {
    const { id, name, place, failure, failing_since, runbook_url, incident_url } = monitor;
    const state = stateOf(monitor);

    if (!failure || state === 'paused' || state === 'up') {
        return null;
    }

    return {
        mark: marks[state === 'down' ? 'error' : 'warning'],
        title: `${name}: ${monitorStates[state].label.toLowerCase()}`,
        reason: failure,
        facts: [
            ['Gagal sejak', failing_since && `${formatDateTime(failing_since)} ${zoneName()}`],
            ['Ada di', place === name ? null : place],
            ['Runbook', runbook_url],
            ['Insiden', incident_url],
        ],
        href: `/monitors?monitor=${id}`,
    };
}

/** An incident as a message for a chat, without markup, because every chat app reads that differently. */
export function summaryOf({ mark, title, reason, facts, href }: Incident, origin: string) {
    return [
        `${mark} ${title}`,
        reason,
        ...facts.filter(([, value]) => value).map(([label, value]) => `${label}: ${value}`),
        `Layer8: ${origin}${href}`,
    ].join('\n');
}

export const questionAbout = ({ title, reason }: Incident) =>
    `${title}\n${reason}\n\nKenapa ini terjadi, dan apa yang harus dicek duluan?`;
