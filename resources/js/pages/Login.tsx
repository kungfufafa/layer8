import { Head, useForm, usePage } from '@inertiajs/react';
import type { SubmitEvent } from 'react';

import { FormField } from '@/components/form-field';
import { LogoMark } from '@/components/logo';
import { PasswordInput } from '@/components/password-input';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';

export default function Login() {
    const { status } = usePage().props;
    const { data, setData, errors, processing, post, reset } = useForm({ email: '', password: '', remember: false });

    const logIn = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        post('/login', { onFinish: () => reset('password') });
    };

    return (
        <main className="flex min-h-svh flex-col items-center justify-center gap-8 bg-sidebar px-4 py-12">
            <Head title="Masuk - Layer8" />
            <h1 className="flex items-center gap-3 text-xl font-medium">
                <LogoMark className="size-8" />
                Layer8
            </h1>
            <form
                noValidate
                onSubmit={logIn}
                className="flex w-full max-w-90 flex-col gap-4 rounded-lg border bg-background p-6"
            >
                {status && <p className="text-foreground-secondary">{status}</p>}
                <FormField id="email" label="Email" error={errors.email}>
                    <Input
                        id="email"
                        type="email"
                        autoFocus
                        autoComplete="username"
                        value={data.email}
                        aria-invalid={Boolean(errors.email)}
                        onChange={(event) => setData('email', event.target.value)}
                    />
                </FormField>
                <FormField id="password" label="Password" error={errors.password}>
                    <PasswordInput
                        id="password"
                        autoComplete="current-password"
                        value={data.password}
                        aria-invalid={Boolean(errors.password)}
                        onChange={(event) => setData('password', event.target.value)}
                    />
                </FormField>
                <label className="flex w-fit cursor-pointer items-center gap-2 text-foreground-secondary">
                    <Checkbox checked={data.remember} onCheckedChange={(checked) => setData('remember', checked)} />
                    Ingat saya di perangkat ini
                </label>
                <Button type="submit" disabled={processing}>
                    Masuk
                </Button>
            </form>
            <p className="max-w-90 text-center text-xs text-foreground-secondary">
                Lupa password? Minta admin membuatkan link untuk menggantinya.
            </p>
        </main>
    );
}
