import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vite-plus/test';

import { DataTableFilter } from '@/components/ui/data-table';
import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog';

function Filter() {
    const [text, setText] = useState('');

    return <DataTableFilter value={text} onChange={setText} />;
}

afterEach(cleanup);

describe('DataTableFilter', () => {
    it('takes the focus with a slash, without typing it', () => {
        render(<Filter />);
        const input = screen.getByLabelText<HTMLInputElement>('Saring');

        expect(fireEvent.keyDown(document.body, { key: '/' })).toBe(false);
        expect(document.activeElement).toBe(input);
        expect(input.getAttribute('aria-keyshortcuts')).toBe('/');
    });

    it('stays as it is behind an open dialog', () => {
        render(
            <>
                <Filter />
                <Dialog open>
                    <DialogContent>
                        <DialogTitle>Ubah monitor</DialogTitle>
                    </DialogContent>
                </Dialog>
            </>,
        );

        expect(fireEvent.keyDown(document.body, { key: '/' })).toBe(true);
        expect(document.activeElement).not.toBe(screen.getByLabelText('Saring'));
    });

    it('lets a slash be typed once it has the focus', () => {
        render(<Filter />);
        const input = screen.getByLabelText('Saring');
        input.focus();

        expect(fireEvent.keyDown(input, { key: '/' })).toBe(true);
    });

    it('gives the focus back with Escape, which then closes nothing else', () => {
        const closePanel = vi.fn();
        const listen = (event: KeyboardEvent) => {
            if (event.key === 'Escape' && !event.defaultPrevented) {
                closePanel();
            }
        };
        document.addEventListener('keydown', listen);
        render(<Filter />);
        const input = screen.getByLabelText<HTMLInputElement>('Saring');
        input.focus();
        fireEvent.change(input, { target: { value: 'web' } });

        fireEvent.keyDown(input, { key: 'Escape' });
        expect(document.activeElement).toBe(document.body);
        expect(input.value).toBe('web');
        expect(closePanel).not.toHaveBeenCalled();

        fireEvent.keyDown(document.body, { key: 'Escape' });
        expect(closePanel).toHaveBeenCalledTimes(1);
        document.removeEventListener('keydown', listen);
    });
});
