import { router, useForm } from '@inertiajs/react';
import { IconPlus, IconSettings, IconX } from '@tabler/icons-react';
import type { ReactNode, SubmitEvent } from 'react';

import { Choice, FormField } from '@/components/form-field';
import { Page } from '@/components/page';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import type { Kind } from '@/types/inventory';

const categories: Record<string, string> = {
    hop: 'Hop',
    compute: 'Fungsi server',
    framework: 'Framework',
    runtime: 'Runtime',
    data_store: 'Penyimpanan data',
    data_resource: 'Database',
    external_service: 'Layanan luar',
    policy: 'Policy',
    provider: 'Provider',
};

interface Props {
    kinds: Kind[];
    domain_expiry_warn_days: number;
    restore_test_max_days: number;
}

function Section({ title, description, children }: { title: string; description: string; children: ReactNode }) {
    return (
        <section className="flex flex-col gap-4">
            <div>
                <h2 className="font-medium">{title}</h2>
                <p className="text-muted-foreground">{description}</p>
            </div>
            {children}
        </section>
    );
}

function Limits({ domain_expiry_warn_days, restore_test_max_days }: Omit<Props, 'kinds'>) {
    const { data, setData, errors, processing, transform, put } = useForm({
        domain_expiry_warn_days: String(domain_expiry_warn_days),
        restore_test_max_days: String(restore_test_max_days),
    });

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();

        transform(
            (current) =>
                Object.fromEntries(
                    Object.entries(current).map(([name, days]) => [name, days ? Number(days) : null]),
                ) as never,
        );
        put('/settings', { preserveScroll: true });
    };

    const input = (name: keyof typeof data, label: string) => (
        <FormField id={name} label={label} error={errors[name]}>
            <Input
                id={name}
                className="w-32"
                inputMode="numeric"
                autoComplete="off"
                value={data[name]}
                aria-invalid={Boolean(errors[name])}
                onChange={(event) => setData(name, event.target.value.replace(/\D/g, ''))}
            />
        </FormField>
    );

    return (
        <form noValidate onSubmit={save} className="flex flex-col gap-4">
            {input('domain_expiry_warn_days', 'Ingatkan sebelum langganan habis (hari)')}
            {input('restore_test_max_days', 'Uji restore dianggap usang setelah (hari)')}
            <Button type="submit" size="sm" className="self-start" disabled={processing}>
                Simpan
            </Button>
        </form>
    );
}

function Kinds({ kinds }: { kinds: Kind[] }) {
    const { data, setData, errors, processing, post } = useForm({ category: 'hop', label: '' });

    const add = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        post('/kinds', { preserveScroll: true, onSuccess: () => setData('label', '') });
    };

    return (
        <>
            <form noValidate onSubmit={add} className="flex flex-wrap items-start gap-2">
                <div className="w-44">
                    <Choice
                        aria-label="Untuk"
                        value={data.category}
                        choices={categories}
                        onChange={(category) => setData('category', category)}
                    />
                </div>
                <div className="w-52">
                    <Input
                        aria-label="Nama jenis"
                        autoComplete="off"
                        placeholder="Nama jenis"
                        value={data.label}
                        aria-invalid={Boolean(errors.label)}
                        onChange={(event) => setData('label', event.target.value)}
                    />
                    {errors.label && <p className="mt-1.5 text-xs text-destructive">{errors.label}</p>}
                </div>
                <Button type="submit" variant="outline" disabled={processing}>
                    <IconPlus /> Tambah
                </Button>
            </form>
            <dl className="flex flex-col gap-3">
                {Object.entries(categories).map(([category, label]) => (
                    <div key={category} className="flex flex-col gap-1.5">
                        <dt className="text-xs text-muted-foreground">{label}</dt>
                        <dd className="flex flex-wrap gap-1">
                            {kinds
                                .filter((kind) => kind.category === category)
                                .map((kind) => (
                                    <Badge key={kind.id} className="pr-0.5">
                                        {kind.label}
                                        <Button
                                            variant="ghost"
                                            size="icon-xs"
                                            className="size-4 text-current"
                                            aria-label={`Hapus ${kind.label}`}
                                            onClick={() => router.delete(`/kinds/${kind.id}`, { preserveScroll: true })}
                                        >
                                            <IconX />
                                        </Button>
                                    </Badge>
                                ))}
                        </dd>
                    </div>
                ))}
            </dl>
        </>
    );
}

export default function Edit({ kinds, ...limits }: Props) {
    return (
        <Page icon={IconSettings} title="Pengaturan">
            <div className="min-h-0 flex-1 overflow-y-auto p-4">
                <div className="flex max-w-2xl flex-col gap-8">
                    <Section title="Batas waktu" description="Dipakai untuk menentukan apa yang masuk ke Masalah.">
                        <Limits
                            domain_expiry_warn_days={limits.domain_expiry_warn_days}
                            restore_test_max_days={limits.restore_test_max_days}
                        />
                    </Section>
                    <Section
                        title="Daftar jenis"
                        description="Pilihan yang muncul di form. Menghapus dari sini tidak mengubah data yang sudah memakainya."
                    >
                        <Kinds kinds={kinds} />
                    </Section>
                </div>
            </div>
        </Page>
    );
}
