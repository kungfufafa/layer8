import { act, renderHook } from '@testing-library/react';
import { beforeEach, expect, it, vi } from 'vite-plus/test';

import { useConnecting } from '@/hooks/use-connecting';

const mock = vi.hoisted(() => ({ url: '', role: 'admin', replace: vi.fn(), visit: vi.fn() }));

vi.mock('@inertiajs/react', () => ({
    usePage: () => ({ url: mock.url, props: { user: { role: mock.role } } }),
    router: { replace: mock.replace, visit: mock.visit },
}));

beforeEach(() => {
    vi.clearAllMocks();
    mock.role = 'admin';
});

it('leads back to where the person came from once something was connected', () => {
    mock.url = '/syncs?connect=account&source=cloudflare&back=%2F';
    const { result } = renderHook(() => useConnecting('account'));
    expect(result.current[0]).toBe(true);

    act(() => result.current[2]());
    expect(result.current[0]).toBe(false);
    expect(mock.visit).toHaveBeenCalledExactlyOnceWith('/');
});

it('stays on the page when the form is only closed, or was opened there', () => {
    mock.url = '/syncs?connect=account&back=%2F';
    const asked = renderHook(() => useConnecting('account'));
    act(() => asked.result.current[1](false));
    expect(asked.result.current[0]).toBe(false);

    mock.url = '/syncs';
    const opened = renderHook(() => useConnecting('account'));
    act(() => opened.result.current[1](true));
    act(() => opened.result.current[2]());
    expect(opened.result.current[0]).toBe(false);
    expect(mock.visit).not.toHaveBeenCalled();
});

it('opens no form for someone who may not connect anything', () => {
    mock.role = 'editor';
    mock.url = '/syncs?connect=account&back=%2F';

    expect(renderHook(() => useConnecting('account')).result.current[0]).toBe(false);
});
