import type { SyncFailure } from '@/types/inventory';

/** Something that keeps Layer8 from staying up to date, so that what it shows can be old. */
export type Interruption = {
    /** When it last worked, or nothing when it never did. */
    since: string | null;
} & (
    | { kind: 'process'; process: 'scheduler' | 'worker' | 'web' }
    | { kind: 'account'; id: number; name: string; failure: SyncFailure | null }
    | { kind: 'server'; id: number; name: string; failure: SyncFailure | null }
);
