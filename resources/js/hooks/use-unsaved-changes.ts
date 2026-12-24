import { router } from '@inertiajs/react';
import { useCallback, useEffect, useRef, useState } from 'react';

export function useUnsavedChanges() {
    const hasChanges = useRef(false);
    const [pending, setPending] = useState<(() => void) | null>(null);

    const setHasChanges = useCallback((value: boolean) => {
        hasChanges.current = value;
    }, []);

    const guard = useCallback((action: () => void) => {
        if (hasChanges.current) {
            setPending(() => action);
        } else {
            action();
        }
    }, []);

    const discard = () => {
        hasChanges.current = false;
        setPending(null);
        pending?.();
    };

    useEffect(
        () =>
            router.on('before', ({ detail: { visit } }) => {
                if (!hasChanges.current || visit.method !== 'get' || visit.async || visit.prefetch) {
                    return;
                }

                setPending(() => () => router.visit(visit.url));

                return false;
            }),
        [],
    );

    return { guard, setHasChanges, isAsking: pending !== null, discard, keepEditing: () => setPending(null) };
}
