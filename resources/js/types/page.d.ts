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
                /** The pages that someone who sees only some clients may not open. */
                closed: string[];
            } | null;
            directory?: Listing[];
            /** Until when what the page lists is muted, by what it's about, such as `subscription:3/subscription_expiry` or `data_store:5`. */
            muted?: Record<string, string>;
            status?: string | null;
        };
        flashDataType: {
            toast?: { message: string; undo: number | null };
        };
    }
}
