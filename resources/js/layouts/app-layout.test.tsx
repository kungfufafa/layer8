import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vite-plus/test';

import { ChatComposer } from '@/components/chat/chat-composer';
import { IncidentItems } from '@/components/incident-items';
import { DropdownMenu, DropdownMenuContent, DropdownMenuTrigger } from '@/components/ui/dropdown-menu';
import { AppLayout } from '@/layouts/app-layout';
import type { AiConnection } from '@/types/evaluations';

const mock = vi.hoisted(() => ({ send: vi.fn() }));

vi.mock('@inertiajs/react', async (original) => ({
    ...(await original<typeof import('@inertiajs/react')>()),
    usePage: () => ({ url: '/monitors', props: { user: { role: 'viewer', closed: [] } } }),
}));
vi.mock('@/components/app-sidebar', () => ({ AppSidebar: () => null }));
vi.mock('@/components/chat/chat-panel', () => {
    const connection = { id: 1, name: 'Claude', model: 'claude' } as AiConnection;

    return {
        default: ({ isOpen }: { isOpen: boolean }) => (
            <aside aria-label="Tanya AI" hidden={!isOpen}>
                <ChatComposer
                    isOpen={isOpen}
                    connections={[connection]}
                    connection={connection}
                    isAnswering={false}
                    onPick={() => {}}
                    onSetUp={() => {}}
                    onSend={mock.send}
                    onStop={() => {}}
                />
            </aside>
        ),
    };
});

beforeEach(() => {
    vi.stubGlobal('matchMedia', () => ({
        matches: false,
        addEventListener: () => {},
        removeEventListener: () => {},
    }));
});

afterEach(() => {
    cleanup();
    vi.clearAllMocks();
    vi.unstubAllGlobals();
});

function Layout({ hasDialog = false }: { hasDialog?: boolean }) {
    return (
        <AppLayout>
            {['app.example.com mati', 'db-1 mati'].map((question) => (
                <DropdownMenu key={question}>
                    <DropdownMenuTrigger>{question}</DropdownMenuTrigger>
                    <DropdownMenuContent>
                        <IncidentItems incident={null} question={question} />
                    </DropdownMenuContent>
                </DropdownMenu>
            ))}
            {hasDialog && (
                <div role="dialog">
                    <button type="button">Simpan</button>
                </div>
            )}
        </AppLayout>
    );
}

async function askAbout(question: string) {
    fireEvent.click(screen.getByRole('button', { name: question }));
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Tanya AI' }));
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());

    return screen.findByLabelText<HTMLTextAreaElement>('Pesan');
}

describe('asking the AI about something', () => {
    it('opens the chat with the question ready to send, and the cursor after it', async () => {
        render(<Layout />);
        const message = await askAbout('app.example.com mati');

        expect(message.value).toBe('app.example.com mati');
        await waitFor(() => expect(document.activeElement).toBe(message));
        expect(message.selectionStart).toBe(message.value.length);
        expect(mock.send).not.toHaveBeenCalled();
    });

    it('goes below what was typed already, and keeps the focus when the menu closes', async () => {
        render(<Layout />);
        const message = await askAbout('app.example.com mati');
        fireEvent.change(message, { target: { value: 'Tolong cek dulu  ' } });

        await askAbout('db-1 mati');

        expect(message.value).toBe('Tolong cek dulu\n\ndb-1 mati');
        await waitFor(() => expect(document.activeElement).toBe(message));
    });

    it('does not bring back a question that was taken out when the chat opens again', async () => {
        render(<Layout />);
        const message = await askAbout('app.example.com mati');
        fireEvent.change(message, { target: { value: '' } });

        fireEvent.keyDown(document.body, { key: 'j', ctrlKey: true });
        fireEvent.keyDown(document.body, { key: 'j', ctrlKey: true });

        expect(message.value).toBe('');
    });
});

describe('the shortcut for the chat', () => {
    it('opens and closes it', async () => {
        render(<Layout />);

        fireEvent.keyDown(document.body, { key: 'j', metaKey: true });
        const message = await screen.findByLabelText('Pesan');
        expect(message.closest('aside')!.hidden).toBe(false);

        act(() => message.focus());
        fireEvent.keyDown(message, { key: 'j', metaKey: true });
        expect(message.closest('aside')!.hidden).toBe(true);
    });

    it('leaves the chat closed when a dialog is open, wherever the focus is', () => {
        render(<Layout hasDialog />);

        for (const target of [screen.getByRole('button', { name: 'Simpan' }), document.body]) {
            expect(fireEvent.keyDown(target, { key: 'j', ctrlKey: true })).toBe(true);
        }
        expect(screen.queryByLabelText('Pesan')).toBeNull();
    });
});
