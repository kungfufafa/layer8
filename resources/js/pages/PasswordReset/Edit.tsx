import { Head, Link, useForm } from '@inertiajs/react';
import type { SubmitEvent } from 'react';

import { FormField } from '@/components/form-field';
import { LogoMark } from '@/components/logo';
import { PasswordInput } from '@/components/password-input';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';

interface Props {
    email: string | null;
    token: string | null;
    minutes: number;
}

export default function Edit({ email, token, minutes }: Props) {
    const { data, setData, errors, processing, put, reset } = useForm({
        token: token ?? '',
        password: '',
        password_confirmation: '',
    });

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        put('/reset-password', { onFinish: () => reset() });
    };

    return (
        <main className="flex min-h-svh flex-col items-center justify-center gap-8 bg-sidebar px-4 py-12">
            <Head title="Password baru - Layer8" />
            <h1 className="flex items-center gap-3 text-xl font-medium">
                <LogoMark className="size-8" />
                Layer8
            </h1>
            {email ? (
                <form
                    noValidate
                    onSubmit={save}
                    className="flex w-full max-w-90 flex-col gap-4 rounded-lg border bg-background p-6"
                >
                    <p className="text-muted-foreground">
                        Buat password baru. Setelah itu, perangkat lain yang masih masuk ke akun ini akan keluar.
                    </p>
                    <FormField id="email" label="Email">
                        <Input id="email" type="email" autoComplete="username" value={email} readOnly />
                    </FormField>
                    <FormField id="password" label="Password baru" hint="Minimal 8 karakter." error={errors.password}>
                        <PasswordInput
                            id="password"
                            autoFocus
                            autoComplete="new-password"
                            value={data.password}
                            aria-invalid={Boolean(errors.password)}
                            aria-describedby={errors.password ? 'password-error' : undefined}
                            onChange={(event) => setData('password', event.target.value)}
                        />
                    </FormField>
                    <FormField
                        id="password_confirmation"
                        label="Ulangi password baru"
                        error={errors.password_confirmation}
                    >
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
                        Simpan password
                    </Button>
                </form>
            ) : (
                <div className="flex w-full max-w-90 flex-col gap-4 rounded-lg border bg-background p-6">
                    <p className="font-medium">Link ini sudah tidak bisa dipakai</p>
                    <p className="text-muted-foreground">
                        Link untuk mengganti password hanya bisa dipakai sekali, selama {minutes} menit. Minta link baru
                        ke admin.
                    </p>
                    <Button variant="outline" render={<Link href="/login" />}>
                        Ke halaman masuk
                    </Button>
                </div>
            )}
        </main>
    );
}
