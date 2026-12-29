/** A time in which nothing that a window covers is alerted. */
export interface MaintenanceWindow {
    id: number;
    /**
     * The client, project, or server that it's for, or nothing for everything. One that the reader doesn't see,
     * which mutes something that they do see, comes without its id and name.
     */
    target: { entity_type: WindowTargetType; id: number | null; label: string | null } | null;
    starts_at: string;
    ends_at: string;
    /** Whether it was planned, open, or over when the server answered. */
    state: WindowState;
    /** Free text, which only those who see every client and who answers for it read. */
    reason: string | null;
    /** Who made it or changed it last, and so answers for it, while they are there. */
    author: string | null;
    /** How much of what it's for it mutes, for those who see what it's for. */
    reach: WindowReach | null;
    may_change: boolean;
}

export type WindowTargetType = 'client' | 'project' | 'compute_node';

export type WindowState = 'planned' | 'open' | 'over';

/** A window mutes only what whoever answers for it may change. */
export type WindowReach = 'whole' | 'part' | 'nothing';

/** What someone may mute, by kind. */
export type WindowTargets = Record<WindowTargetType, { id: number; label: string }[]>;
