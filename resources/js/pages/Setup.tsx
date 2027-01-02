import { Head, useForm } from '@inertiajs/react';
import type { SubmitEvent } from 'react';

import { FormField } from '@/components/form-field';
import { LogoMark } from '@/components/logo';
import { PasswordInput } from '@/components/password-input';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';

export default function Setup() {
    const { data, setData, errors, processing, post, reset } = useForm({
        name: '',
        email: '',
        password: '',
        password_confirmation: '',
    });

    const createAccount = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        post('/setup', { onFinish: () => reset('password', 'password_confirmation') });
    };

    return (
        <main className="flex min-h-svh flex-col items-center justify-center gap-8 bg-sidebar px-4 py-12">
            <Head title="Siapkan akun - Layer8" />
            <div className="flex max-w-90 flex-col items-center gap-3 text-center">
                <h1 className="flex items-center gap-3 text-xl font-medium">
                    <LogoMark className="size-8" />
                    Layer8
                </h1>
                <p className="text-foreground-secondary">
                    Domain, server, aplikasi, dan langganan Anda di satu tempat, dengan kabar kalau ada yang bermasalah.
                </p>
            </div>
            <form
                noValidate
                onSubmit={createAccount}
                className="flex w-full max-w-90 flex-col gap-4 rounded-lg border bg-background p-6"
            >
                <div className="flex flex-col gap-1">
                    <h2 className="font-medium">Buat akun pertama</h2>
                    <p className="text-sm text-foreground-secondary">
                        Akun ini jadi admin Layer8, dan dipakai untuk masuk. Sesudah ini Anda dipandu mengisi datanya.
                    </p>
                </div>
                <FormField id="name" label="Nama" error={errors.name}>
                    <Input
                        id="name"
                        autoFocus
                        autoComplete="name"
                        value={data.name}
                        aria-invalid={Boolean(errors.name)}
                        aria-describedby={errors.name ? 'name-error' : undefined}
                        onChange={(event) => setData('name', event.target.value)}
                    />
                </FormField>
                <FormField id="email" label="Email" error={errors.email}>
                    <Input
                        id="email"
                        type="email"
                        autoComplete="username"
                        value={data.email}
                        aria-invalid={Boolean(errors.email)}
                        aria-describedby={errors.email ? 'email-error' : undefined}
                        onChange={(event) => setData('email', event.target.value)}
                    />
                </FormField>
                <FormField id="password" label="Password" hint="Minimal 8 karakter." error={errors.password}>
                    <PasswordInput
                        id="password"
                        autoComplete="new-password"
                        value={data.password}
                        aria-invalid={Boolean(errors.password)}
                        aria-describedby={errors.password ? 'password-error' : undefined}
                        onChange={(event) => setData('password', event.target.value)}
                    />
                </FormField>
                <FormField id="password_confirmation" label="Ulangi password" error={errors.password_confirmation}>
                    <PasswordInput
                        id="password_confirmation"
                        autoComplete="new-password"
                        value={data.password_confirmation}
                        aria-invalid={Boolean(errors.password_confirmation)}
                        aria-describedby={errors.password_confirmation ? 'password_confirmation-error' : undefined}
                        onChange={(event) => setData('password_confirmation', event.target.value)}
                    />
                </FormField>
                <Button type="submit" disabled={processing}>
                    Buat akun
                </Button>
            </form>
        </main>
    );
}
