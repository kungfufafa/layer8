import { usePage } from '@inertiajs/react';
import { IconDeviceFloppy, IconKey } from '@tabler/icons-react';

import { Page, Section, Sections } from '@/components/page';
import { PasswordFields } from '@/components/password-fields';
import { type TwoFactor, TwoFactorSection } from '@/components/two-factor-section';
import { Avatar, AvatarFallback } from '@/components/ui/avatar';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import { usePasswordForm } from '@/hooks/use-password-form';

export default function Edit({ two_factor }: { two_factor: TwoFactor }) {
    const { user } = usePage().props;
    const form = usePasswordForm();
    const { processing, isDirty, isComplete, save, reset, clearErrors } = form;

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
                        <PasswordFields form={form} />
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
