import { router } from '@inertiajs/react';
import { afterEach, beforeEach, expect, it, vi } from 'vite-plus/test';

import { refreshRestoredStorages } from '@/lib/storage-history';

const reload = vi.fn();

beforeEach(() => {
    vi.spyOn(router, 'reload').mockImplementation(reload);
    return refreshRestoredStorages();
});

afterEach(() => {
    reload.mockClear();
    vi.restoreAllMocks();
    window.history.replaceState(null, '', '/');
});

function navigate(type: string, component: string) {
    document.dispatchEvent(new CustomEvent('inertia:navigate', { detail: { type, page: { component } } }));
}

it('requests current grants only when history restores the storage list', () => {
    navigate('initial', 'Storages/Index');
    navigate('visit', 'Storages/Index');
    navigate('history', 'Storages/Show');
    expect(reload).not.toHaveBeenCalled();

    navigate('history', 'Storages/Index');
    expect(reload).toHaveBeenCalledTimes(1);
});

it('also refreshes a storage list restored from the browser cache without Inertia navigation', () => {
    window.dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true }));
    window.history.replaceState(null, '', '/backup-destinations?connect=storage');
    window.dispatchEvent(new PageTransitionEvent('pageshow'));
    expect(reload).not.toHaveBeenCalled();

    window.dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true }));
    expect(reload).toHaveBeenCalledTimes(1);
});
