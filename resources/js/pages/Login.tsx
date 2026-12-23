import { Head, useForm } from '@inertiajs/react';
import type { SubmitEvent } from 'react';

import { FormField } from '@/components/form-field';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';

export default function Login() {
    const { data, setData, errors, processing, post, reset } = useForm({ email: '', password: '', remember: false });

    const logIn = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        post('/login', { onFinish: () => reset('password') });
    };

    return (
        <main className="flex min-h-svh items-center justify-center bg-sidebar p-4">
            <Head title="Masuk - Layer8" />
            <form
                noValidate
                onSubmit={logIn}
                className="flex w-full max-w-sm flex-col gap-4 rounded-lg border bg-background p-6"
            >
                <div className="mb-2 flex flex-col gap-3">
                    <span className="flex size-8 items-center justify-center rounded-md bg-foreground font-semibold text-background">
                        8
                    </span>
                    <h1 className="text-lg font-semibold">Masuk ke Layer8</h1>
                </div>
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
                    <Input
                        id="password"
                        type="password"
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
        </main>
    );
}
