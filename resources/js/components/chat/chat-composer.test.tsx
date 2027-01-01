import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vite-plus/test';

import { ChatComposer } from '@/components/chat/chat-composer';
import { ChatPanelContext } from '@/hooks/use-chat-panel';
import type { AiConnection } from '@/types/evaluations';

vi.mock('@inertiajs/react', async (original) => ({
    ...(await original<typeof import('@inertiajs/react')>()),
    usePage: () => ({ url: '/monitors', props: { user: { role: 'viewer', closed: [] } } }),
}));

const connection = { id: 1, name: 'Claude', model: 'claude' } as AiConnection;

function Composer({ draft }: { draft: string | null }) {
    return (
        <ChatPanelContext
            value={{
                isChatting: true,
                setIsChatting: () => {},
                draft: draft === null ? null : { text: draft },
                askAbout: () => {},
            }}
        >
            <ChatComposer
                isOpen
                connections={[connection]}
                connection={connection}
                isAnswering={false}
                onPick={() => {}}
                onSetUp={() => {}}
                onSend={() => Promise.resolve(null)}
                onStop={() => {}}
            />
        </ChatPanelContext>
    );
}

afterEach(cleanup);

describe('ChatComposer', () => {
    it('keeps a question below a long message within what the server takes', () => {
        const typed = 'a'.repeat(9_990);
        const { rerender } = render(<Composer draft={null} />);
        const message = screen.getByLabelText<HTMLTextAreaElement>('Pesan');
        fireEvent.change(message, { target: { value: typed } });

        rerender(<Composer draft={'b'.repeat(20)} />);

        expect(message.value).toBe(`${typed}\n\n${'b'.repeat(8)}`);
        expect(message.value).toHaveLength(10_000);
    });
});
