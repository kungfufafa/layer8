import { useForm, usePage } from '@inertiajs/react';
import { IconDeviceFloppy, IconKey } from '@tabler/icons-react';
import type { SubmitEvent } from 'react';

import { FormField } from '@/components/form-field';
import { Page, Section, Sections } from '@/components/page';
import { PasswordInput } from '@/components/password-input';
import { type TwoFactor, TwoFactorSection } from '@/components/two-factor-section';
import { Avatar, AvatarFallback } from '@/components/ui/avatar';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';

const fields = [
    { name: 'current_password', label: 'Password sekarang', autoComplete: 'current-password' },
    { name: 'password', label: 'Password baru', autoComplete: 'new-password', hint: 'Minimal 8 karakter.' },
    { name: 'password_confirmation', label: 'Ulangi password baru', autoComplete: 'new-password' },
] as const;

export default function Edit({ two_factor }: { two_factor: TwoFactor }) {
    const { user } = usePage().props;
    const { data, setData, errors, processing, isDirty, put, reset, clearErrors } = useForm({
        current_password: '',
        password: '',
        password_confirmation: '',
    });
    const isComplete = fields.every(({ name }) => data[name]);

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        put('/password', { preserveScroll: true, onSuccess: () => reset() });
    };

    const cancel = () => {
        reset();
        clearErrors();
    };

    return (
        <Page
            icon={IconKey}
            title="Password dan login dua langkah"
            parents={[{ label: 'Akun' }]}
            actions={
                <>
                    {isDirty && (
                        <Button variant="ghost" size="sm" className="max-md:hidden" onClick={cancel}>
                            Batal
                        </Button>
                    )}
                    <Button type="submit" form="password-form" size="sm" disabled={processing || !isComplete}>
                        <IconDeviceFloppy /> Simpan
                    </Button>
                </>
            }
        >
            <Sections>
                <Section title="Akun" description="Akun yang sedang Anda pakai.">
                    <Card>
                        <CardContent className="flex items-center gap-3 px-3 py-2.5">
                            <Avatar>
                                <AvatarFallback className="bg-tag-blue text-tag-blue-foreground">
                                    {user?.name.charAt(0).toUpperCase()}
                                </AvatarFallback>
                            </Avatar>
                            <div className="min-w-0">
                                <p className="truncate font-medium">{user?.name}</p>
                                <p className="truncate text-xs text-muted-foreground">{user?.email}</p>
                            </div>
                        </CardContent>
                    </Card>
                </Section>
                <Section
                    title="Ganti password"
                    description="Setelah diganti, perangkat lain yang masih masuk dengan akun ini otomatis keluar."
                >
                    <form id="password-form" noValidate onSubmit={save} className="flex flex-col gap-4">
                        {/* Tells password managers which account the new password belongs to. */}
                        <input type="hidden" name="username" autoComplete="username" value={user?.email ?? ''} />
                        {fields.map(({ name, label, autoComplete, ...field }) => (
                            <FormField
                                key={name}
                                id={name}
                                label={label}
                                hint={'hint' in field && field.hint}
                                error={errors[name]}
                            >
                                <PasswordInput
                                    id={name}
                                    autoComplete={autoComplete}
                                    value={data[name]}
                                    aria-invalid={Boolean(errors[name])}
                                    onChange={(event) => setData(name, event.target.value)}
                                />
                            </FormField>
                        ))}
                    </form>
                </Section>
                <Section
                    title="Login dua langkah"
                    description="Selain password, Layer8 meminta kode dari aplikasi authenticator di HP Anda."
                >
                    <TwoFactorSection twoFactor={two_factor} />
                </Section>
            </Sections>
        </Page>
    );
}
