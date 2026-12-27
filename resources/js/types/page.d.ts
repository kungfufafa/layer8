import type { DisclosedKey } from '@/types/backups';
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
            status?: string | null;
        };
        flashDataType: {
            toast?: { message: string; undo: number | null };
            recovery_codes?: string[];
            backup_keys?: { backup_destination_id: number; keys: DisclosedKey[] };
            reset_link?: { user_id: number; url: string; is_emailed: boolean; minutes: number };
        };
    }
}
