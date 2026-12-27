import { describe, expect, it } from 'vite-plus/test';

import { addEvent, ask, groupParts, readKey } from '@/lib/chat';
import type { StepPart } from '@/types/chat';

const step = (id: string): StepPart => ({ type: 'step', id, name: 'search', arguments: {} });

describe('addEvent', () => {
    it('joins the letters of one text as they stream in', () => {
        let turn = ask('Apa yang mati?');

        for (const text of ['Ser', 'ver ', 'web']) {
            turn = addEvent(turn, { type: 'text', text });
        }

        expect(turn.parts).toEqual([{ type: 'text', text: 'Server web' }]);
    });

    it('starts a new text after a step, and keeps every step apart', () => {
        let turn = ask('Apa yang mati?');

        turn = addEvent(turn, { type: 'thought', text: 'Cek' });
        turn = addEvent(turn, step('a'));
        turn = addEvent(turn, step('b'));
        turn = addEvent(turn, { type: 'text', text: 'Semua ' });
        turn = addEvent(turn, { type: 'text', text: 'aman' });

        expect(turn.parts).toEqual([
            { type: 'thought', text: 'Cek' },
            step('a'),
            step('b'),
            { type: 'text', text: 'Semua aman' },
        ]);
    });

    it('keeps what was said when the answer fails', () => {
        const turn = addEvent(addEvent(ask('?'), { type: 'text', text: 'Sebentar' }), {
            type: 'failure',
            message: 'AI-nya tidak menjawab.',
        });

        expect(turn.parts).toEqual([{ type: 'text', text: 'Sebentar' }]);
        expect(turn.failure).toBe('AI-nya tidak menjawab.');
    });
});

describe('groupParts', () => {
    it('puts the steps between two texts together', () => {
        const thought = { type: 'thought', text: 'Cek' } as const;

        expect(
            groupParts([{ type: 'text', text: 'A' }, thought, step('a'), { type: 'text', text: 'B' }, step('b')]),
        ).toEqual([
            { type: 'text', text: 'A' },
            { type: 'steps', parts: [thought, step('a')] },
            { type: 'text', text: 'B' },
            { type: 'steps', parts: [step('b')] },
        ]);
    });
});

describe('readKey', () => {
    it('reads the key of an item', () => {
        expect(readKey('domain:3')).toEqual({ entity_type: 'domain', id: 3 });
    });

    it.each(['domain:0', 'domain:-1', 'domain:x', 'domain', 'password:3', 'constructor:1'])('refuses %s', (text) => {
        expect(readKey(text)).toBeNull();
    });
});
