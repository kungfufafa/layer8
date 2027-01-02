import { usePage } from '@inertiajs/react';

import { FormField } from '@/components/form-field';
import { PasswordInput } from '@/components/password-input';
import type { PasswordForm } from '@/hooks/use-password-form';

interface Props {
    form: PasswordForm;
    /** What the password that is used now is called. */
    currentLabel?: string;
}

export function PasswordFields({ form: { data, setData, errors }, currentLabel = 'Password sekarang' }: Props) {
    const { user } = usePage().props;
    const fields = [
        { name: 'current_password', label: currentLabel, autoComplete: 'current-password', hint: undefined },
        { name: 'password', label: 'Password baru', autoComplete: 'new-password', hint: 'Minimal 8 karakter.' },
        {
            name: 'password_confirmation',
            label: 'Ulangi password baru',
            autoComplete: 'new-password',
            hint: undefined,
        },
    ] as const;

    return (
        <>
            {/* Tells password managers which account the new password belongs to. */}
            <input type="hidden" name="username" autoComplete="username" value={user?.email ?? ''} />
            {fields.map(({ name, label, autoComplete, hint }) => (
                <FormField key={name} id={name} label={label} hint={hint} error={errors[name]}>
                    <PasswordInput
                        id={name}
                        autoComplete={autoComplete}
                        value={data[name]}
                        aria-invalid={Boolean(errors[name])}
                        onChange={(event) => setData(name, event.target.value)}
                    />
                </FormField>
            ))}
        </>
    );
}
