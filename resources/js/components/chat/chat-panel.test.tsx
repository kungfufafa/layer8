import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vite-plus/test';

import ChatPanel from '@/components/chat/chat-panel';
import { ChatPanelContext } from '@/hooks/use-chat-panel';
import type { AiConnection } from '@/types/evaluations';

const mock = vi.hoisted(() => ({ role: 'viewer', connections: [] as AiConnection[], refresh: vi.fn() }));

vi.mock('@inertiajs/react', async (original) => ({
    ...(await original<typeof import('@inertiajs/react')>()),
    usePage: () => ({ url: '/monitors', props: { user: { role: mock.role, closed: [] }, directory: [] } }),
}));
vi.mock('@/hooks/use-chat', () => ({
    useChat: () => ({
        overview: { conversations: [], connections: mock.connections, default_models: {} },
        connection: mock.connections[0],
        chat: { id: null, turns: [] },
        isAnswering: false,
        refresh: mock.refresh,
    }),
}));

const question = 'app.example.com: mati\nTerlalu lama tidak menjawab.\n\nKenapa ini terjadi?';
const draft = { text: question };

const panel = (current: typeof draft | null) => (
    <ChatPanelContext value={{ isChatting: true, setIsChatting: () => {}, draft: current, askAbout: () => {} }}>
        <ChatPanel isOpen onClose={() => {}} />
    </ChatPanelContext>
);

beforeEach(() => {
    mock.role = 'viewer';
    mock.connections = [];
});

afterEach(() => {
    cleanup();
    Reflect.deleteProperty(navigator, 'clipboard');
});

describe('ChatPanel without an AI', () => {
    it('shows the question someone came with, to copy it', async () => {
        const writeText = vi.fn((_text: string) => Promise.resolve());
        Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } });
        render(panel(draft));

        expect(screen.getByText(/Minta admin untuk menghubungkannya/)).toBeTruthy();
        expect(screen.getByLabelText('Pertanyaan Anda').textContent).toBe(question);

        await act(async () => {
            fireEvent.click(screen.getByRole('button', { name: 'Salin' }));
        });
        expect(writeText).toHaveBeenCalledWith(question);
    });

    it('says nothing about a question when there is none', () => {
        render(panel(null));

        expect(screen.getByText(/Belum ada AI yang terhubung/)).toBeTruthy();
        expect(screen.queryByLabelText('Pertanyaan Anda')).toBeNull();
    });

    it('puts the question in the message box once an admin connects one', () => {
        mock.role = 'admin';
        const { rerender } = render(panel(draft));
        expect(screen.getByRole('button', { name: 'Hubungkan AI' })).toBeTruthy();
        expect(screen.getByLabelText('Pertanyaan Anda')).toBeTruthy();

        mock.connections = [{ id: 1, name: 'Claude', model: 'claude' } as AiConnection];
        rerender(panel(draft));

        expect(screen.getByLabelText<HTMLTextAreaElement>('Pesan').value).toBe(question);
        expect(screen.queryByLabelText('Pertanyaan Anda')).toBeNull();
    });
});
