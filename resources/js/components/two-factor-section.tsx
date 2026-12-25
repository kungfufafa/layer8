import { router, useForm, usePage } from '@inertiajs/react';
import { IconShieldCheck, IconShieldOff } from '@tabler/icons-react';
import { type SubmitEvent, useState } from 'react';

import { CopyBlock } from '@/components/copy-block';
import { FormField } from '@/components/form-field';
import { PasswordInput } from '@/components/password-input';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardFooter } from '@/components/ui/card';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';

export interface TwoFactor {
    is_on: boolean;
    /** The new secret while it isn't confirmed yet. Once two-factor login is on, it isn't shown again. */
    setup: { secret: string; qr_code: string } | null;
}

/** Asking for a code from an authenticator app besides the password. */
export function TwoFactorSection({ twoFactor }: { twoFactor: TwoFactor }) {
    const { flash } = usePage();
    const [asking, setAsking] = useState<'off' | 'renew' | null>(null);
    const start = () => router.post('/two-factor', {}, { preserveScroll: true });

    return (
        <div className="flex flex-col gap-3">
            {flash.recovery_codes && <RecoveryCodes codes={flash.recovery_codes} />}
            {twoFactor.setup ? (
                <Setup setup={twoFactor.setup} />
            ) : (
                <Card>
                    <CardContent className="flex items-center gap-3 px-3 py-2.5">
                        {twoFactor.is_on ? (
                            <IconShieldCheck className="size-4 shrink-0 text-tag-green-foreground" />
                        ) : (
                            <IconShieldOff className="size-4 shrink-0 text-muted-foreground" />
                        )}
                        <p className="min-w-0 flex-1">
                            {twoFactor.is_on
                                ? 'Aktif. Setelah password, Layer8 meminta kode dari aplikasi authenticator Anda.'
                                : 'Belum aktif. Masuk cukup dengan password.'}
                        </p>
                    </CardContent>
                    <CardFooter className="gap-1 px-2 py-1.5">
                        {twoFactor.is_on ? (
                            <>
                                <Button variant="ghost" size="sm" onClick={() => setAsking('renew')}>
                                    Buat kode cadangan baru
                                </Button>
                                <Button variant="ghost" size="sm" onClick={() => setAsking('off')}>
                                    Matikan
                                </Button>
                            </>
                        ) : (
                            <Button variant="ghost" size="sm" onClick={start}>
                                Aktifkan
                            </Button>
                        )}
                    </CardFooter>
                </Card>
            )}
            {asking && <ConfirmPassword action={asking} onClose={() => setAsking(null)} />}
        </div>
    );
}

function Setup({ setup }: { setup: NonNullable<TwoFactor['setup']> }) {
    const { data, setData, errors, processing, put, reset } = useForm({ current_password: '', code: '' });

    const confirm = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        put('/two-factor', { preserveScroll: true, onFinish: () => reset() });
    };

    return (
        <Card>
            <CardContent className="flex flex-col gap-4">
                <p>
                    Pindai QR code ini dengan aplikasi authenticator, misalnya Google Authenticator, Microsoft
                    Authenticator, atau 1Password. Kalau tidak bisa memindai, ketik kodenya.
                </p>
                <img
                    src={setup.qr_code}
                    alt="QR code untuk aplikasi authenticator"
                    className="size-48 rounded-md border bg-white"
                />
                <CopyBlock label="Kode untuk aplikasi authenticator" text={setup.secret} />
                <form noValidate onSubmit={confirm} className="flex flex-col gap-4">
                    <FormField id="code" label="Kode 6 angka dari aplikasi" error={errors.code}>
                        <Input
                            id="code"
                            autoComplete="one-time-code"
                            inputMode="numeric"
                            value={data.code}
                            aria-invalid={Boolean(errors.code)}
                            onChange={(event) => setData('code', event.target.value)}
                        />
                    </FormField>
                    <FormField id="two-factor-password" label="Password sekarang" error={errors.current_password}>
                        <PasswordInput
                            id="two-factor-password"
                            autoComplete="current-password"
                            value={data.current_password}
                            aria-invalid={Boolean(errors.current_password)}
                            onChange={(event) => setData('current_password', event.target.value)}
                        />
                    </FormField>
                    <Button
                        type="submit"
                        className="self-start"
                        disabled={processing || !data.code || !data.current_password}
                    >
                        Aktifkan
                    </Button>
                </form>
            </CardContent>
        </Card>
    );
}

function RecoveryCodes({ codes }: { codes: string[] }) {
    return (
        <Card>
            <CardContent className="flex flex-col gap-3">
                <p>
                    Simpan kode cadangan ini di tempat yang aman, misalnya password manager. Kalau HP Anda hilang, masuk
                    dengan salah satunya. Tiap kode hanya bisa dipakai sekali, dan tidak akan ditampilkan lagi.
                </p>
                <CopyBlock label="Kode cadangan" text={codes.join('\n')} />
            </CardContent>
        </Card>
    );
}

const actions = {
    off: {
        title: 'Matikan login dua langkah?',
        description: 'Setelah ini, masuk cukup dengan password. Kode cadangan yang lama tidak berlaku lagi.',
        confirm: 'Matikan',
    },
    renew: {
        title: 'Buat kode cadangan baru?',
        description: 'Kode cadangan yang lama langsung tidak berlaku lagi.',
        confirm: 'Buat',
    },
};

function ConfirmPassword({ action, onClose }: { action: keyof typeof actions; onClose: () => void }) {
    const { title, description, confirm } = actions[action];
    const form = useForm({ current_password: '' });
    const { data, setData, errors, processing } = form;

    const send = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        const options = { preserveScroll: true, onSuccess: onClose, onFinish: () => form.reset() };

        if (action === 'off') {
            form.delete('/two-factor', options);
        } else {
            form.post('/two-factor/recovery-codes', options);
        }
    };

    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent showCloseButton={false} className="sm:max-w-[420px]">
                <DialogHeader>
                    <DialogTitle>{title}</DialogTitle>
                    <DialogDescription>{description}</DialogDescription>
                </DialogHeader>
                <form noValidate onSubmit={send} className="flex min-w-0 flex-col gap-4">
                    <FormField id="confirm-password" label="Password sekarang" error={errors.current_password}>
                        <PasswordInput
                            id="confirm-password"
                            autoFocus
                            autoComplete="current-password"
                            value={data.current_password}
                            aria-invalid={Boolean(errors.current_password)}
                            onChange={(event) => setData('current_password', event.target.value)}
                        />
                    </FormField>
                    <DialogFooter>
                        <Button type="button" variant="outline" onClick={onClose}>
                            Batal
                        </Button>
                        <Button type="submit" disabled={processing || !data.current_password}>
                            {confirm}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}
