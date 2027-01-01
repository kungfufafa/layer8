const dialogs = '[role="dialog"], [role="alertdialog"]';

/** Where a key types or picks something, so that it can't be a shortcut. */
const takesKeys = `input, textarea, select, [contenteditable]:not([contenteditable="false"]), ${dialogs}, [role="menu"], [role="listbox"], [cmdk-root]`;

const isInside = ({ target }: KeyboardEvent, selector: string) =>
    target instanceof Element && target.closest(selector) !== null;

/** Whether a key opens or closes the chat: ⌘J or Ctrl+J, unless a list already moved down with it. */
export function isChatShortcut(event: KeyboardEvent) {
    const { key, metaKey, ctrlKey, shiftKey, altKey, repeat, defaultPrevented } = event;

    return (
        key.toLowerCase() === 'j' &&
        (metaKey || ctrlKey) &&
        !shiftKey &&
        !altKey &&
        !repeat &&
        !defaultPrevented &&
        !isInside(event, dialogs)
    );
}

/** Whether a key goes to the filter of a table. Shift is fine, because some keyboards need it to type a slash. */
export function isFilterShortcut(event: KeyboardEvent) {
    const { key, metaKey, ctrlKey, altKey, isComposing, defaultPrevented } = event;

    return (
        key === '/' &&
        !metaKey &&
        !ctrlKey &&
        !altKey &&
        !isComposing &&
        !defaultPrevented &&
        !isInside(event, takesKeys)
    );
}
