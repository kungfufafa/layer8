import { router, usePage } from '@inertiajs/react';
import { IconCircleCheck, IconCircleX, IconEye } from '@tabler/icons-react';

import { type Fact, Facts, places } from '@/components/onboarding/facts';
import { FinishButton, Screen, ScreenActions } from '@/components/onboarding/screen';
import { PasswordFields } from '@/components/password-fields';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import { usePasswordForm } from '@/hooks/use-password-form';
import { useRole } from '@/hooks/use-role';
import { queryOf } from '@/lib/navigation';
import { linkToStep } from '@/lib/onboarding';
import type { Role } from '@/types/page';

const may = (title: string, description: string): Fact => ({ icon: IconCircleCheck, title, description });
const mayNot = (title: string, description: string): Fact => ({ icon: IconCircleX, title, description });

const roles: Record<Role, { title: string; description: string; abilities: Fact[] }> = {
    admin: {
        title: 'Anda admin di sini',
        description: 'Anda boleh semuanya, jadi ada dua hal yang perlu diingat.',
        abilities: [
            may(
                'Salah ubah bisa dikembalikan',
                'Yang diubah atau dihapus di inventaris tersimpan di Riwayat, dan bisa dikembalikan dari sana.',
            ),
            mayNot(
                'DNS yang diterapkan langsung berlaku',
                'Kalau Anda memilih menerapkan DNS ke penyedia, situs yang memakainya ikut berubah saat itu juga.',
            ),
        ],
    },
    editor: {
        title: 'Anda editor di sini',
        description: 'Anda menjaga catatannya tetap benar.',
        abilities: [
            may(
                'Boleh mengubah inventaris',
                'Domain, server, aplikasi, klien, dan langganan. Yang salah bisa dikembalikan dari Riwayat.',
            ),
            mayNot(
                'Tidak mengubah apa pun di luar Layer8',
                'DNS di penyedia, akun yang terhubung, dan backup diatur admin.',
            ),
        ],
    },
    viewer: {
        title: 'Akun Anda hanya untuk melihat',
        description: 'Silakan menjelajah. Tidak ada yang bisa rusak karena salah klik.',
        abilities: [
            may('Boleh membuka dan bertanya', 'Isi inventaris, status, masalah, dan Tanya AI.'),
            mayNot('Tidak bisa mengubah apa pun', 'Kalau ada yang salah catat, beri tahu admin atau editor.'),
        ],
    },
};

const limited: Fact = {
    icon: IconEye,
    title: 'Yang terlihat hanya bagian Anda',
    description: 'Admin memilih klien dan project mana yang Anda lihat. Kalau ada yang kurang, minta ke admin.',
};

const steps = ['Password', 'Peran Anda'];

/** For someone whom an admin added: a password that only they know, and what they may do here. */
export default function Joining() {
    const { url, props } = usePage();
    const isAsked = queryOf(url).get('step') === 'role';

    return isAsked ? <RoleStep /> : <PasswordStep name={props.user?.name ?? ''} />;
}

function PasswordStep({ name }: { name: string }) {
    const goOn = () => router.visit(linkToStep('role'));
    const form = usePasswordForm(goOn);

    return (
        <Screen
            steps={steps}
            current={0}
            title={`Selamat datang, ${name}`}
            description="Password yang tadi Anda pakai dibuatkan admin, jadi bukan cuma Anda yang tahu. Ganti dengan milik Anda sendiri."
        >
            <form noValidate onSubmit={form.save} className="flex flex-col gap-6">
                <Card>
                    <CardContent className="flex flex-col gap-4">
                        <PasswordFields form={form} currentLabel="Password dari admin" />
                    </CardContent>
                </Card>
                <ScreenActions>
                    <Button type="button" variant="ghost" onClick={goOn}>
                        Nanti saja
                    </Button>
                    <Button type="submit" disabled={form.processing || !form.isComplete}>
                        {form.processing ? 'Menyimpan...' : 'Ganti password'}
                    </Button>
                </ScreenActions>
            </form>
        </Screen>
    );
}

function RoleStep() {
    const { role, seesEveryClient } = useRole();
    const { title, description, abilities } = roles[role];

    return (
        <Screen steps={steps} current={1} canSkip={false} title={title} description={description}>
            <Facts label="Yang boleh dan tidak" facts={seesEveryClient ? abilities : [...abilities, limited]} />
            <section className="flex flex-col gap-2">
                <h2 className="text-xs font-medium text-muted-foreground">Mulai dari sini</h2>
                <Facts label="Mulai dari sini" facts={places} />
            </section>
            <ScreenActions>
                <FinishButton>Buka Beranda</FinishButton>
            </ScreenActions>
        </Screen>
    );
}
