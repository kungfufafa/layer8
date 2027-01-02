import type { Listing } from '@/types/inventory';

/** What someone may do: everything, keeping the inventory up to date, or only looking. */
export type Role = 'admin' | 'editor' | 'viewer';

declare module '@inertiajs/core' {
    interface InertiaConfig {
        sharedPageProps: {
            name: string;
            user: {
                name: string;
                email: string;
                role: Role;
                sees_every_client: boolean;
                /** Whether they're still being walked through the first steps. */
                is_new: boolean;
                /** The pages that someone who sees only some clients may not open. */
                closed: string[];
            } | null;
            directory?: Listing[];
            /** Until when what the page lists is muted, by what it's about, such as `subscription:3`, and the problem. */
            muted?: { subject: string; code: string | null; until: string }[];
            status?: string | null;
        };
        flashDataType: {
            toast?: { message: string; undo: number | null };
        };
    }
}
