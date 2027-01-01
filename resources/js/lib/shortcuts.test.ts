import { afterEach, describe, expect, it } from 'vite-plus/test';

import { isChatShortcut, isFilterShortcut } from '@/lib/shortcuts';

afterEach(() => {
    document.body.innerHTML = '';
});

/** What a shortcut says about a key that reaches the document from the element with the id `at`, or else the body. */
function press(isShortcut: (event: KeyboardEvent) => boolean, init: KeyboardEventInit, html = '<p id="at"></p>') {
    document.body.innerHTML = html;
    let answer = false;
    const listen = (event: KeyboardEvent) => {
        answer = isShortcut(event);
    };

    document.addEventListener('keydown', listen);
    const target = document.getElementById('at') ?? document.body;
    target.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init }));
    document.removeEventListener('keydown', listen);

    return answer;
}

/** A dialog that is open while the focus is not in it. */
const openDialogs = [
    '<div role="dialog"></div>',
    '<div role="alertdialog"></div>',
    '<div id="at" role="presentation"></div><div role="dialog"></div>',
];

describe('isChatShortcut', () => {
    it('takes J with Command or Control, also while typing', () => {
        expect(press(isChatShortcut, { key: 'j', metaKey: true })).toBe(true);
        expect(press(isChatShortcut, { key: 'J', ctrlKey: true })).toBe(true);
        expect(press(isChatShortcut, { key: 'j', ctrlKey: true }, '<textarea id="at"></textarea>')).toBe(true);
    });

    it('leaves plain typing, a held key, composing text, and the shortcuts of the browser alone', () => {
        expect(press(isChatShortcut, { key: 'j' })).toBe(false);
        expect(press(isChatShortcut, { key: 'j', ctrlKey: true, repeat: true })).toBe(false);
        expect(press(isChatShortcut, { key: 'j', ctrlKey: true, isComposing: true })).toBe(false);
        expect(press(isChatShortcut, { key: 'J', ctrlKey: true, shiftKey: true })).toBe(false);
        expect(press(isChatShortcut, { key: 'j', metaKey: true, altKey: true })).toBe(false);
    });

    it('does nothing in a dialog', () => {
        const dialog = '<div role="dialog"><button id="at"></button></div>';

        expect(press(isChatShortcut, { key: 'j', ctrlKey: true }, dialog)).toBe(false);
        expect(press(isChatShortcut, { key: 'j', ctrlKey: true }, dialog.replace('dialog', 'alertdialog'))).toBe(false);
    });

    it.each(openDialogs)('does nothing behind %s', (html) => {
        expect(press(isChatShortcut, { key: 'j', ctrlKey: true }, html)).toBe(false);
    });

    it('lets a list that moves down with the same key go first', () => {
        const event = new KeyboardEvent('keydown', { key: 'j', ctrlKey: true, cancelable: true });
        event.preventDefault();

        expect(isChatShortcut(event)).toBe(false);
    });
});

describe('isFilterShortcut', () => {
    it('takes a slash, also where that needs Shift', () => {
        expect(press(isFilterShortcut, { key: '/' })).toBe(true);
        expect(press(isFilterShortcut, { key: '/', shiftKey: true })).toBe(true);
        expect(press(isFilterShortcut, { key: 'f' })).toBe(false);
    });

    it('leaves a slash with another key, or halfway through composing text, alone', () => {
        for (const init of [{ ctrlKey: true }, { metaKey: true }, { altKey: true }, { isComposing: true }]) {
            expect(press(isFilterShortcut, { key: '/', ...init }), JSON.stringify(init)).toBe(false);
        }
    });

    it.each([
        '<input id="at">',
        '<textarea id="at"></textarea>',
        '<select id="at"></select>',
        '<div contenteditable="true"><b id="at"></b></div>',
        '<div role="dialog"><button id="at"></button></div>',
        '<div role="menu"><div id="at" role="menuitem"></div></div>',
        '<div role="listbox"><div id="at" role="option"></div></div>',
        '<div cmdk-root=""><div id="at"></div></div>',
    ])('leaves a slash alone in %s', (html) => {
        expect(press(isFilterShortcut, { key: '/' }, html)).toBe(false);
    });

    it.each(openDialogs)('does nothing behind %s', (html) => {
        expect(press(isFilterShortcut, { key: '/' }, html)).toBe(false);
    });
});
