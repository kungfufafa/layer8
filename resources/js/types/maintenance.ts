/** A time in which nothing that a window covers is alerted. */
export interface MaintenanceWindow {
    id: number;
    /** The client, project, or server that it's for, or nothing for everything. */
    target: { entity_type: WindowTargetType; id: number; label: string } | null;
    starts_at: string;
    ends_at: string;
    /** Free text, which only those who see every client and its author read. */
    reason: string | null;
    may_change: boolean;
}

export type WindowTargetType = 'client' | 'project' | 'compute_node';

/** What someone may mute, by kind. */
export type WindowTargets = Record<WindowTargetType, { id: number; label: string }[]>;
