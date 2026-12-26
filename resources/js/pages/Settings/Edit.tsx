import { Link, router, useForm, usePage } from '@inertiajs/react';
import {
    IconCalendarDue,
    IconChecklist,
    IconChevronRight,
    IconCode,
    IconDatabaseImport,
    IconDeviceFloppy,
    IconMinus,
    IconPlayerPlay,
    IconPlus,
    IconRefresh,
    IconSettings,
    IconTrash,
    type Icon as TablerIcon,
} from '@tabler/icons-react';
import { type SubmitEvent, useEffect } from 'react';

import { CardRow } from '@/components/card-row';
import { DiscardChanges } from '@/components/inventory/discard-changes';
import { Page, Section, Sections } from '@/components/page';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { useRole } from '@/hooks/use-role';
import { useUnsavedChanges } from '@/hooks/use-unsaved-changes';
import { entities } from '@/lib/entities';
import type { Kind } from '@/types/inventory';

const path = '/settings/edit';

const categories: Record<string, { label: string; icon: TablerIcon }> = {
    hop: { label: 'Hop', icon: entities.hop.icon },
    compute: { label: 'Fungsi server', icon: entities.compute_node.icon },
    framework: { label: 'Framework', icon: IconCode },
    runtime: { label: 'Runtime', icon: IconPlayerPlay },
    data_store: { label: 'Penyimpanan data', icon: entities.data_store.icon },
    data_resource: { label: 'Database', icon: entities.data_resource.icon },
    external_service: { label: 'Layanan luar', icon: entities.external_service.icon },
    policy: { label: 'Kebijakan', icon: entities.policy.icon },
    provider: { label: 'Provider', icon: entities.provider.icon },
};

const limits = [
    {
        name: 'domain_expiry_warn_days',
        icon: IconCalendarDue,
        title: 'Masa berlaku langganan',
        description: 'Masuk ke Masalah kalau sisa waktunya tinggal segini atau kurang.',
    },
    {
        name: 'restore_test_max_days',
        icon: IconDatabaseImport,
        title: 'Uji restore',
        description: 'Masuk ke Masalah kalau uji terakhirnya sudah lebih lama dari ini.',
    },
    {
        name: 'verification_max_days',
        icon: IconChecklist,
        title: 'Data yang diisi manual',
        description: 'Masuk ke Masalah kalau terakhir dicek atau diubah sudah lebih lama dari ini.',
    },
] as const;

type Limits = Record<(typeof limits)[number]['name'], number>;

interface Props extends Limits {
    kinds: Kind[];
    auto_apply_sync?: boolean;
}

export default function Edit({ kinds, auto_apply_sync = true, ...days }: Props) {
    const { url } = usePage();
    const category = new URLSearchParams(url.split('?')[1]).get('category') ?? '';

    return Object.hasOwn(categories, category) ? (
        <Kinds key={category} category={category} kinds={kinds.filter((kind) => kind.category === category)} />
    ) : (
        <Overview kinds={kinds} days={days} autoApplySync={auto_apply_sync} />
    );
}

function Overview({ kinds, days, autoApplySync }: { kinds: Kind[]; days: Limits; autoApplySync: boolean }) {
    const { data, setData, errors, processing, isDirty, transform, put, reset, clearErrors } = useForm({
        domain_expiry_warn_days: String(days.domain_expiry_warn_days),
        restore_test_max_days: String(days.restore_test_max_days),
        verification_max_days: String(days.verification_max_days),
        auto_apply_sync: autoApplySync,
    });
    const { setHasChanges, isAsking, discard, keepEditing } = useUnsavedChanges();
    const { isAdmin } = useRole();

    useEffect(() => setHasChanges(isDirty), [setHasChanges, isDirty]);

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();

        transform(
            (current) =>
                ({
                    domain_expiry_warn_days: current.domain_expiry_warn_days
                        ? Number(current.domain_expiry_warn_days)
                        : null,
                    restore_test_max_days: current.restore_test_max_days ? Number(current.restore_test_max_days) : null,
                    verification_max_days: current.verification_max_days ? Number(current.verification_max_days) : null,
                    auto_apply_sync: current.auto_apply_sync,
                }) as never,
        );
        put('/settings', { preserveScroll: true });
    };

    const cancel = () => {
        reset();
        clearErrors();
    };

    return (
        <Page
            icon={IconSettings}
            title="Pengaturan"
            actions={
                isAdmin && (
                    <>
                        {isDirty && (
                            <Button variant="ghost" size="sm" className="max-md:hidden" onClick={cancel}>
                                Batal
                            </Button>
                        )}
                        <Button type="submit" form="settings-form" size="sm" disabled={processing || !isDirty}>
                            <IconDeviceFloppy /> Simpan
                        </Button>
                    </>
                )
            }
        >
            <Sections>
                <Section title="Batas waktu" description="Menentukan kapan sesuatu mulai dianggap masalah.">
                    <form id="settings-form" noValidate onSubmit={save}>
                        <Card>
                            <CardContent className="divide-y p-0">
                                {limits.map(({ name, title, ...row }) => (
                                    <div key={name} className="px-3 py-2.5">
                                        <div className="flex items-center gap-x-3 gap-y-2 max-md:flex-wrap">
                                            <CardRow title={title} {...row}>
                                                <Days
                                                    label={title}
                                                    value={data[name]}
                                                    isInvalid={Boolean(errors[name])}
                                                    onChange={(value) => setData(name, value)}
                                                />
                                            </CardRow>
                                        </div>
                                        {errors[name] && (
                                            <p className="mt-1.5 text-right text-xs text-destructive">{errors[name]}</p>
                                        )}
                                    </div>
                                ))}
                                <div className="px-3 py-2.5">
                                    <div className="flex items-center gap-x-3 gap-y-2 max-md:flex-wrap">
                                        <CardRow
                                            icon={IconRefresh}
                                            title="Samakan otomatis"
                                            description="Terapkan otomatis item baru dan perubahan dari akun serta server tiap jam. Penghapusan tetap menunggu konfirmasi."
                                        >
                                            <Checkbox
                                                aria-label="Samakan otomatis"
                                                checked={data.auto_apply_sync}
                                                onCheckedChange={(checked) =>
                                                    setData('auto_apply_sync', checked === true)
                                                }
                                            />
                                        </CardRow>
                                    </div>
                                </div>
                            </CardContent>
                        </Card>
                    </form>
                </Section>
                <Section
                    title="Daftar jenis"
                    description="Pilihan yang muncul di form. Buka salah satu untuk mengubahnya."
                >
                    <Card>
                        <CardContent className="p-0">
                            <ul className="divide-y">
                                {Object.entries(categories).map(([category, { label, icon }]) => {
                                    const labels = kinds
                                        .filter((kind) => kind.category === category)
                                        .map((kind) => kind.label);

                                    return (
                                        <li key={category}>
                                            <Link
                                                href={`${path}?category=${category}`}
                                                className="flex items-center gap-3 px-3 py-2.5 hover:bg-accent-lighter focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring"
                                            >
                                                <CardRow
                                                    icon={icon}
                                                    title={label}
                                                    description={
                                                        <p className="truncate">
                                                            {labels.join(', ') || 'Masih kosong'}
                                                        </p>
                                                    }
                                                >
                                                    <span className="text-muted-foreground">{labels.length}</span>
                                                    <IconChevronRight className="size-4 shrink-0 text-foreground-light" />
                                                </CardRow>
                                            </Link>
                                        </li>
                                    );
                                })}
                            </ul>
                        </CardContent>
                    </Card>
                </Section>
            </Sections>
            <DiscardChanges isOpen={isAsking} onDiscard={discard} onKeep={keepEditing} />
        </Page>
    );
}

interface DaysProps {
    label: string;
    value: string;
    isInvalid: boolean;
    onChange: (value: string) => void;
}

function Days({ label, value, isInvalid, onChange }: DaysProps) {
    const days = Number(value);

    return (
        <div className="flex shrink-0 items-center gap-1 max-md:basis-full max-md:pl-11">
            <Button
                variant="outline"
                size="icon-sm"
                aria-label={`Kurangi ${label}`}
                disabled={days <= 1}
                onClick={() => onChange(String(days - 1))}
            >
                <IconMinus />
            </Button>
            <Input
                aria-label={`${label} (hari)`}
                className="h-6 w-11 px-1 text-center"
                inputMode="numeric"
                autoComplete="off"
                value={value}
                aria-invalid={isInvalid}
                onChange={(event) => onChange(event.target.value.replace(/\D/g, ''))}
            />
            <Button
                variant="outline"
                size="icon-sm"
                aria-label={`Tambah ${label}`}
                onClick={() => onChange(String(days + 1))}
            >
                <IconPlus />
            </Button>
            <span className="ml-1 text-muted-foreground">hari</span>
        </div>
    );
}

function Kinds({ category, kinds }: { category: string; kinds: Kind[] }) {
    const { label, icon } = categories[category];
    const { data, setData, errors, processing, post } = useForm({ category, label: '' });
    const { isAdmin } = useRole();

    const add = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        post('/kinds', { preserveScroll: true, onSuccess: () => setData('label', '') });
    };

    return (
        <Page icon={icon} title={label} parents={[{ label: 'Pengaturan', href: path }]}>
            <Sections>
                <Section
                    title={label}
                    description="Pilihan yang muncul di form. Menghapus dari sini tidak mengubah data yang sudah memakainya."
                >
                    {isAdmin && (
                        <form noValidate onSubmit={add} className="flex items-start gap-2">
                            <div className="flex-1">
                                <Input
                                    aria-label="Nama jenis"
                                    autoComplete="off"
                                    placeholder="Nama jenis baru"
                                    value={data.label}
                                    aria-invalid={Boolean(errors.label)}
                                    onChange={(event) => setData('label', event.target.value)}
                                />
                                {errors.label && <p className="mt-1.5 text-xs text-destructive">{errors.label}</p>}
                            </div>
                            <Button type="submit" variant="outline" disabled={processing || !data.label.trim()}>
                                <IconPlus /> Tambah
                            </Button>
                        </form>
                    )}
                    <Card>
                        <CardContent className="p-0">
                            {kinds.length === 0 && (
                                <p className="px-3 py-2.5 text-muted-foreground">Belum ada jenis di sini.</p>
                            )}
                            <ul className="divide-y">
                                {kinds.map((kind) => (
                                    <li key={kind.id} className="flex h-10 items-center gap-2 pr-2 pl-3">
                                        <span className="min-w-0 flex-1 truncate font-medium">{kind.label}</span>
                                        {isAdmin && (
                                            <Button
                                                variant="ghost"
                                                size="icon-sm"
                                                className="text-muted-foreground"
                                                aria-label={`Hapus ${kind.label}`}
                                                onClick={() =>
                                                    router.delete(`/kinds/${kind.id}`, { preserveScroll: true })
                                                }
                                            >
                                                <IconTrash />
                                            </Button>
                                        )}
                                    </li>
                                ))}
                            </ul>
                        </CardContent>
                    </Card>
                </Section>
            </Sections>
        </Page>
    );
}
