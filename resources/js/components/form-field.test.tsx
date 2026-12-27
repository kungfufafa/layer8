import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vite-plus/test';

import { FormField } from '@/components/form-field';
import { PasswordInput } from '@/components/password-input';
import { Input } from '@/components/ui/input';

afterEach(cleanup);

describe('FormField', () => {
    it('names its input', () => {
        render(
            <FormField id="name" label="Nama">
                <Input id="name" />
            </FormField>,
        );

        expect(screen.getByLabelText('Nama').id).toBe('name');
    });

    it('shows the error instead of the hint', () => {
        const { rerender } = render(
            <FormField id="name" label="Nama" hint="Boleh pakai spasi.">
                <Input id="name" />
            </FormField>,
        );
        expect(screen.getByText('Boleh pakai spasi.')).toBeTruthy();

        rerender(
            <FormField id="name" label="Nama" hint="Boleh pakai spasi." error="Nama sudah dipakai.">
                <Input id="name" />
            </FormField>,
        );
        expect(screen.getByText('Nama sudah dipakai.')).toBeTruthy();
        expect(screen.queryByText('Boleh pakai spasi.')).toBeNull();
    });
});

describe('PasswordInput', () => {
    it('hides what is typed until someone asks to see it', () => {
        render(
            <FormField id="password" label="Password">
                <PasswordInput id="password" defaultValue="rahasia" />
            </FormField>,
        );
        const input = screen.getByLabelText<HTMLInputElement>('Password');

        expect(input.type).toBe('password');

        fireEvent.click(screen.getByRole('button', { name: 'Tampilkan' }));
        expect(input.type).toBe('text');
        expect(input.value).toBe('rahasia');

        fireEvent.click(screen.getByRole('button', { name: 'Sembunyikan' }));
        expect(input.type).toBe('password');
    });

    it('doesn’t submit the form when the secret is shown', () => {
        let submitted = false;
        render(
            <form
                onSubmit={(event) => {
                    event.preventDefault();
                    submitted = true;
                }}
            >
                <PasswordInput id="password" />
            </form>,
        );

        fireEvent.click(screen.getByRole('button', { name: 'Tampilkan' }));

        expect(submitted).toBe(false);
    });
});
