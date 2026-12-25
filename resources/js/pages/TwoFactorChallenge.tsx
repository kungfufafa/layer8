import { Head, Link, useForm } from '@inertiajs/react';
import { type SubmitEvent, useState } from 'react';

import { FormField } from '@/components/form-field';
import { LogoMark } from '@/components/logo';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';

export default function TwoFactorChallenge() {
    const [usesRecoveryCode, setUsesRecoveryCode] = useState(false);
    const { data, setData, errors, processing, post, reset, clearErrors } = useForm({ code: '', recovery_code: '' });
    const field = usesRecoveryCode ? 'recovery_code' : 'code';

    const send = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        post('/two-factor-challenge', { onFinish: () => reset() });
    };

    const switchField = () => {
        setUsesRecoveryCode(!usesRecoveryCode);
        reset();
        clearErrors();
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
                onSubmit={send}
                className="flex w-full max-w-90 flex-col gap-4 rounded-lg border bg-background p-6"
            >
                <p className="text-muted-foreground">
                    {usesRecoveryCode
                        ? 'Ketik salah satu kode cadangan yang Anda simpan waktu mengaktifkan login dua langkah.'
                        : 'Buka aplikasi authenticator di HP Anda, lalu ketik kode 6 angka untuk Layer8.'}
                </p>
                <FormField id={field} label={usesRecoveryCode ? 'Kode cadangan' : 'Kode'} error={errors[field]}>
                    <Input
                        key={field}
                        id={field}
                        autoFocus
                        autoComplete={usesRecoveryCode ? 'off' : 'one-time-code'}
                        inputMode={usesRecoveryCode ? 'text' : 'numeric'}
                        value={data[field]}
                        aria-invalid={Boolean(errors[field])}
                        onChange={(event) => setData(field, event.target.value)}
                    />
                </FormField>
                <Button type="submit" disabled={processing || !data[field].trim()}>
                    Masuk
                </Button>
                <div className="flex justify-between gap-2 text-xs">
                    <button type="button" className="text-primary hover:underline" onClick={switchField}>
                        {usesRecoveryCode ? 'Pakai kode dari aplikasi' : 'Pakai kode cadangan'}
                    </button>
                    <Link href="/login" className="text-muted-foreground hover:underline">
                        Mulai lagi
                    </Link>
                </div>
            </form>
        </main>
    );
}
