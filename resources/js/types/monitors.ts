import type { EntityKey } from '@/types/inventory';

export interface Monitor {
    id: number;
    /** What is checked, or nothing to go by the inventory. */
    address: string | null;
    is_paused: boolean;
    status: 'pending' | 'up' | 'down';
    changed_at: string | null;
    checked_at: string | null;
    failing_since: string | null;
    failure: string | null;
    response_ms: number | null;
    certificate_expires_at: string | null;
}

/** The checks within an hour or a day. */
export interface Period {
    checks: number;
    failures: number;
    /** The average, or nothing when it never answered. */
    response_ms: number | null;
}

export interface Outage {
    id: number;
    reason: string;
    started_at: string;
    ended_at: string | null;
    /** Whether it began in a maintenance window. */
    is_planned: boolean;
}

export interface WatchedMonitor extends Monitor {
    name: string;
    entity: EntityKey | null;
    place: string | null;
    runbook_url: string | null;
    incident_url: string | null;
    /** Whether the person may change it, which they may not for an item that another client uses too. */
    changeable: boolean;
    /** From the oldest to the latest, with nothing for when it wasn't checked. */
    hours: (Period | null)[];
    days: (Period | null)[];
    /** The latest one first. */
    outages: Outage[];
}

export type AlertKind = 'down' | 'up' | 'certificate' | 'problem';

export type ChannelKind = 'telegram' | 'webhook' | 'email';

export interface Channel {
    id: number;
    name: string;
    kind: ChannelKind;
    chat_id: string;
    chat_name: string;
    topic_id: number | null;
    is_silent: boolean;
    is_paused: boolean;
    timezone: string;
    down_message: string;
    up_message: string;
    certificate_message: string;
    problem_message: string;
    sent_at: string | null;
    failure: string | null;
    failed_at: string | null;
    /** The first of the failures since something last arrived. */
    failing_since: string | null;
    /** When what failed is tried again. */
    retry_at: string | null;
    /** Whether anything waits to go out to it. */
    is_waiting: boolean;
}

export interface KnownChat {
    id: number;
    name: string;
    topic_id: number | null;
}
