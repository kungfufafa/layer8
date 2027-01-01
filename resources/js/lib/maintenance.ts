import { keyOf } from '@/lib/inventory';
import type { EntityKey, Listing } from '@/types/inventory';
import type { MaintenanceWindow, WindowState, WindowTargetType } from '@/types/maintenance';

const pad = (number: number) => String(number).padStart(2, '0');

/** A moment as the value of a date and time field, in the reader's time zone. */
export function localValue(at: Date) {
    const date = `${at.getFullYear()}-${pad(at.getMonth() + 1)}-${pad(at.getDate())}`;

    return `${date}T${pad(at.getHours())}:${pad(at.getMinutes())}`;
}

/**
 * The moment that someone means with a date and time typed in their own time zone. On the night that the
 * clocks go forward an hour doesn't exist, which the browser moves on by an hour, so that is said.
 */
export function momentOf(local: string) {
    const at = new Date(local);
    if (!local || Number.isNaN(at.getTime())) {
        return null;
    }

    return { at, isMoved: localValue(at) !== local.slice(0, 16) };
}

const states: WindowState[] = ['planned', 'open', 'over'];

/**
 * Open from its start until just before its end. The reader's clock only moves a window on from what the server
 * answered, so that one ended with a click is over at once, also when that clock is behind.
 */
export function stateOf({ starts_at, ends_at, state }: MaintenanceWindow, now: number): WindowState {
    const byClock = Date.parse(ends_at) <= now ? 'over' : Date.parse(starts_at) <= now ? 'open' : 'planned';

    return states[Math.max(states.indexOf(byClock), states.indexOf(state))];
}

/** What a window is for, or only its kind when the reader doesn't see it. */
const unseen = { client: 'Klien lain', project: 'Project klien lain', compute_node: 'Server yang dipakai bersama' };

export const targetLabel = ({ target }: MaintenanceWindow) =>
    target ? (target.label ?? unseen[target.entity_type]) : 'Semua';

/** What a window doesn't mute of what it's for, because whoever answers for it may not change that. */
export function reachNote({ reach, author }: MaintenanceWindow) {
    switch (reach) {
        case 'part':
            return `Yang tidak boleh diubah ${author}, seperti milik klien lain di server yang sama, tetap dikabari.`;
        case 'nothing':
            return author
                ? `Tidak membisukan apa pun, karena ${author} tidak boleh mengubah yang dicakupnya.`
                : 'Tidak membisukan apa pun, karena pembuatnya sudah tidak ada.';
        default:
            return null;
    }
}

const momentFormat = new Intl.DateTimeFormat('id', {
    weekday: 'short',
    day: 'numeric',
    month: 'short',
    hour: '2-digit',
    minute: '2-digit',
    timeZoneName: 'short',
});

/** A moment with its day and the name of its time zone, which tells an hour that happens twice apart. */
export const formatMoment = (at: Date) => momentFormat.format(at);

const targetTypes: WindowTargetType[] = ['client', 'project', 'compute_node'];

/**
 * What a window for an item is for: the item itself where that is possible, or else the only project that it's in.
 * Otherwise it's left open, because a guess would mute the wrong things.
 */
export function windowTargetOf(entity: EntityKey | null, find: (key: EntityKey) => Listing | undefined) {
    if (!entity) {
        return undefined;
    }
    if (targetTypes.some((type) => type === entity.entity_type)) {
        return keyOf(entity);
    }

    const projects = find(entity)?.projects ?? [];

    return projects.length === 1 ? keyOf({ entity_type: 'project', id: projects[0] }) : undefined;
}

/** How long the server lets a reason be. */
const LONGEST_REASON = 500;

/** Links to the form for a new window, filled in, with the way back to where it was asked for. */
export function windowHref({ target, reason, back }: { target?: string; reason: string; back: string }) {
    const query = new URLSearchParams({
        ...(target && { target }),
        // By character, so that an emoji at the end isn't cut in half.
        reason: Array.from(reason).slice(0, LONGEST_REASON).join(''),
        back,
    });

    return `/maintenance-windows?add&${query}`;
}
