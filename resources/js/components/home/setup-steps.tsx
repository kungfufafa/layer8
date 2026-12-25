import { Link } from '@inertiajs/react';
import { IconCircleCheckFilled } from '@tabler/icons-react';

import { CardRow } from '@/components/card-row';
import { Section } from '@/components/page';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import { hideSetup } from '@/hooks/use-setup-hidden';
import { type Connectable, connectLinks } from '@/lib/navigation';

/** What is connected already. */
export type Setup = Record<Connectable, boolean>;

interface Step {
    what: Connectable;
    title: string;
    description: string;
    action: string;
}

const steps: Step[] = [
    {
        what: 'account',
        title: 'Hubungkan akun penyedia',
        description:
            'Domain, DNS, server, dan langganan terisi sendiri dari Cloudflare, Hostinger, cPanel, MikroTik, Coolify, dan belasan lainnya.',
        action: 'Hubungkan',
    },
    {
        what: 'server',
        title: 'Hubungkan server lewat SSH',
        description: 'Spesifikasi, reverse proxy, aplikasi, dan database di dalamnya ikut terbaca.',
        action: 'Hubungkan',
    },
    {
        what: 'telegram',
        title: 'Pasang kabar ke Telegram',
        description:
            'Anda dikabari saat ada yang mati atau nyala lagi, langganan atau SSL hampir habis, backup gagal, dan datanya berhenti diperbarui.',
        action: 'Pasang',
    },
    {
        what: 'backup',
        title: 'Jadwalkan backup database',
        description: 'Disalin ke penyimpanan Anda sendiri, lalu dicoba dipulihkan.',
        action: 'Jadwalkan',
    },
    {
        what: 'ai',
        title: 'Hubungkan AI',
        description: 'Untuk Tanya AI dan Evaluasi AI, memakai API key Anda sendiri. Boleh dilewati.',
        action: 'Hubungkan',
    },
];

export const isSetUp = (setup: Setup) => steps.every(({ what }) => setup[what]);

interface Props {
    setup: Setup;
    /** Whether there is something else to see here, so that this can go. */
    canHide: boolean;
}

export function SetupSteps({ setup, canHide }: Props) {
    const done = steps.filter(({ what }) => setup[what]).length;
    const next = steps.find(({ what }) => !setup[what]);

    return (
        <Section
            title="Siapkan Layer8"
            description={
                done === 0
                    ? 'Mulai dari yang pertama. Setelah itu sebagian besar data terisi sendiri, jadi tidak perlu diketik.'
                    : `${done} dari ${steps.length} selesai.`
            }
            action={
                canHide && (
                    <Button variant="ghost" size="sm" onClick={hideSetup}>
                        Sembunyikan
                    </Button>
                )
            }
        >
            <Card>
                <CardContent className="p-0">
                    <ol className="divide-y">
                        {steps.map((step) => (
                            <li key={step.what} className="flex items-center gap-3 px-3 py-2.5">
                                <CardRow
                                    icon={connectLinks[step.what].icon}
                                    title={step.title}
                                    description={step.description}
                                >
                                    <StepAction step={step} setup={setup} isNext={step === next} />
                                </CardRow>
                            </li>
                        ))}
                    </ol>
                </CardContent>
            </Card>
        </Section>
    );
}

function StepAction({ step: { what, title, action }, setup, isNext }: { step: Step; setup: Setup; isNext: boolean }) {
    if (setup[what]) {
        return (
            <span className="flex shrink-0 items-center gap-1 text-xs text-muted-foreground">
                <IconCircleCheckFilled className="size-4 text-tag-green-foreground" /> Selesai
            </span>
        );
    }

    if (what === 'backup' && !setup.server) {
        return <span className="shrink-0 text-xs text-foreground-light">Setelah server</span>;
    }

    // A backup needs a place to be kept first...
    const link = connectLinks[what === 'backup' && !setup.storage ? 'storage' : what];

    return (
        <Button
            variant={isNext ? 'default' : 'outline'}
            size="sm"
            aria-label={title}
            nativeButton={false}
            render={<Link href={link.href} />}
        >
            {action}
        </Button>
    );
}
