import { useSyncExternalStore } from 'react';

const storageKey = 'layer8:setup-hidden';
const listeners = new Set<() => void>();

function subscribe(listener: () => void) {
    listeners.add(listener);

    return () => listeners.delete(listener);
}

export function hideSetup() {
    localStorage.setItem(storageKey, '1');
    listeners.forEach((listener) => listener());
}

/** Whether someone doesn't want to be reminded of what isn't set up yet. */
export const useSetupHidden = () =>
    useSyncExternalStore(
        subscribe,
        () => localStorage.getItem(storageKey) !== null,
        () => false,
    );
