import { useForm } from '@inertiajs/react';
import type { SubmitEvent } from 'react';

/** Changing one's own password, which takes the one that is used now. */
export function usePasswordForm(onSaved?: () => void) {
    const form = useForm({ current_password: '', password: '', password_confirmation: '' });
    const { data, put, reset } = form;

    return {
        ...form,
        isComplete: Object.values(data).every(Boolean),
        save: (event: SubmitEvent<HTMLFormElement>) => {
            event.preventDefault();
            put('/password', {
                preserveScroll: true,
                onSuccess: () => {
                    reset();
                    onSaved?.();
                },
            });
        },
    };
}

export type PasswordForm = ReturnType<typeof usePasswordForm>;
