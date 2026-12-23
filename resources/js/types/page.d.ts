import type { Listing } from '@/types/inventory';

declare module '@inertiajs/core' {
    interface InertiaConfig {
        sharedPageProps: {
            name: string;
            user: { name: string; email: string } | null;
            directory?: Listing[];
        };
        flashDataType: {
            toast?: { message: string; undo: number | null };
        };
    }
}
