import { useForm } from '@inertiajs/react';
import { IconKey } from '@tabler/icons-react';
import type { SubmitEvent } from 'react';

import { FormField } from '@/components/form-field';
import { Page } from '@/components/page';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';

const fields = [
    { name: 'current_password', label: 'Password sekarang', autoComplete: 'current-password' },
    { name: 'password', label: 'Password baru', autoComplete: 'new-password' },
    { name: 'password_confirmation', label: 'Ulangi password baru', autoComplete: 'new-password' },
] as const;

export default function Edit() {
    const { data, setData, errors, processing, put, reset } = useForm({
        current_password: '',
        password: '',
        password_confirmation: '',
    });

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        put('/password', { preserveScroll: true, onSuccess: () => reset() });
    };

    return (
        <Page icon={IconKey} title="Ganti password">
            <form noValidate onSubmit={save} className="flex max-w-sm flex-col gap-4 p-4">
                {fields.map(({ name, label, autoComplete }) => (
                    <FormField key={name} id={name} label={label} error={errors[name]}>
                        <Input
                            id={name}
                            type="password"
                            autoComplete={autoComplete}
                            value={data[name]}
                            aria-invalid={Boolean(errors[name])}
                            onChange={(event) => setData(name, event.target.value)}
                        />
                    </FormField>
                ))}
                <Button type="submit" size="sm" className="self-start" disabled={processing}>
                    Simpan
                </Button>
            </form>
        </Page>
    );
}
