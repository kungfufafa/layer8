import { router } from '@inertiajs/react';
import { useSyncExternalStore } from 'react';
import { toast } from 'sonner';

const checking = new Set<number>();
const listeners = new Set<() => void>();

function subscribe(listener: () => void) {
    listeners.add(listener);

    return () => listeners.delete(listener);
}

function setChecking(id: number, isChecking: boolean) {
    if (isChecking) {
        checking.add(id);
    } else {
        checking.delete(id);
    }

    listeners.forEach((listener) => listener());
}

/** Checks a monitor right away, once at a time, also when its menu is both in the list and in the panel. */
export function useMonitorCheck(id: number) {
    const isChecking = useSyncExternalStore(
        subscribe,
        () => checking.has(id),
        () => false,
    );

    const check = () => {
        if (checking.has(id)) {
            return;
        }

        router.post(
            `/monitors/${id}/check`,
            {},
            {
                preserveScroll: true,
                only: ['monitors', 'checked_at'],
                onStart: () => setChecking(id, true),
                onFinish: () => setChecking(id, false),
                onError: (errors) => toast.error(Object.values(errors).join(' ') || 'Gagal mengecek sekarang.'),
            },
        );
    };

    return { isChecking, check };
}
