import { Link, useForm, usePage } from '@inertiajs/react';
import { IconFileImport } from '@tabler/icons-react';
import type { SubmitEvent } from 'react';

import { Choice, FormField } from '@/components/form-field';
import { Page, Section, Sections } from '@/components/page';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { entities } from '@/lib/entities';
import { queryOf } from '@/lib/navigation';
import type { EntityType } from '@/types/inventory';

/** A zone file holds DNS records, written as a DNS server reads them rather than as a spreadsheet. */
const zone = 'zone';

const contents: Record<string, string> = {
    [zone]: 'File zona DNS (BIND)',
    ...Object.fromEntries(Object.entries(entities).map(([type, { label }]) => [type, `Spreadsheet ${label}`])),
};

/** Files that a spreadsheet program keeps in its own format, which the import can't read. */
const workbook = /\.(xlsx|xlsm|xls|ods|numbers)$/i;

interface Draft {
    id: number;
    file_name: string;
    kind: EntityType;
    rows: number;
    saved: number;
    unsaved: number;
}

interface Props {
    drafts: Draft[];
    order: EntityType[];
}

const thousands = (count: number) => count.toLocaleString('id-ID');

export default function Create({ drafts, order }: Props) {
    const given = queryOf(usePage().url).get('kind') ?? '';
    const { data, setData, errors, processing, transform, post } = useForm({
        kind: Object.hasOwn(contents, given) ? given : '',
        origin: '',
        file: null as File | null,
    });
    const isZone = data.kind === zone;
    const isWorkbook = workbook.test(data.file?.name ?? '');

    const read = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();

        transform(
            ({ kind, origin, file }) => (kind === zone ? { origin: origin || null, file } : { kind, file }) as never,
        );
        post('/imports');
    };

    return (
        <Page icon={IconFileImport} title="Impor dari file">
            <Sections>
                <Section
                    title="Impor dari file"
                    description="Layer8 membaca file dulu dan menunjukkan apa yang akan berubah di setiap baris. Belum ada yang disimpan sampai Anda menyetujuinya."
                >
                    <Card>
                        <CardContent>
                            <form noValidate onSubmit={read} className="flex flex-col gap-4">
                                <FormField id="kind" label="Isi file" error={errors.kind}>
                                    <Choice
                                        id="kind"
                                        value={data.kind}
                                        choices={contents}
                                        onChange={(value) => setData('kind', value)}
                                    />
                                </FormField>
                                {isZone && (
                                    <FormField
                                        id="origin"
                                        label="Domain zona"
                                        hint="Isi kalau file menulis nama tanpa domainnya dan tidak punya $ORIGIN."
                                        error={errors.origin}
                                    >
                                        <Input
                                            id="origin"
                                            value={data.origin}
                                            placeholder="contoh.com"
                                            onChange={(event) => setData('origin', event.target.value)}
                                        />
                                    </FormField>
                                )}
                                <FormField
                                    id="file"
                                    label="File"
                                    hint={
                                        isZone
                                            ? 'File maksimal 5 MB dan 1.000 record.'
                                            : 'CSV dengan pemisah koma atau titik koma. File maksimal 5 MB dan 1.000 baris. Judul kolomnya sama dengan nama isian di form, seperti di file yang diunduh dari Layer8. Tautan memakai nama item. Beberapa tautan dalam satu sel ditulis satu per baris.'
                                    }
                                    error={
                                        errors.file ??
                                        (isWorkbook
                                            ? 'Simpan dulu sebagai CSV UTF-8 dari program spreadsheet Anda, lalu pilih file CSV-nya.'
                                            : undefined)
                                    }
                                >
                                    <Input
                                        id="file"
                                        type="file"
                                        accept={isZone ? '.zone,.txt,.db' : '.csv,.txt'}
                                        onChange={(event) => setData('file', event.target.files?.[0] ?? null)}
                                    />
                                </FormField>
                                {isZone && (
                                    <p className="text-muted-foreground">
                                        Impor zona hanya mengisi inventaris Layer8. DNS di provider tidak diubah, dan
                                        tidak ada record yang dihapus. SOA dan TTL tidak ikut diimpor, karena Layer8
                                        tidak menyimpannya.
                                    </p>
                                )}
                                <Button
                                    type="submit"
                                    className="self-start"
                                    disabled={processing || !data.kind || !data.file || isWorkbook}
                                >
                                    Periksa file
                                </Button>
                            </form>
                        </CardContent>
                    </Card>
                    <p className="text-muted-foreground">
                        Urutan yang disarankan, supaya setiap file menemukan item yang ditunjuknya:{' '}
                        {order.map((kind) => entities[kind].label).join(' → ')}.
                    </p>
                </Section>
                {drafts.length > 0 && (
                    <Section
                        title="File yang belum selesai"
                        description="Buka lagi untuk menyimpan sisanya atau memeriksa lagi baris yang ditolak."
                    >
                        <Card>
                            <CardContent className="flex flex-col divide-y divide-border-light p-0">
                                {drafts.map((draft) => (
                                    <Link
                                        key={draft.id}
                                        href={`/imports/${draft.id}`}
                                        className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1 px-4 py-3 hover:bg-accent"
                                    >
                                        <span className="min-w-0 truncate font-medium">{draft.file_name}</span>
                                        <span className="text-xs text-muted-foreground">
                                            {entities[draft.kind].label} · {thousands(draft.rows)} baris
                                            {draft.saved > 0 &&
                                                ` · ${thousands(draft.saved)} tersimpan, ${thousands(draft.unsaved)} belum`}
                                        </span>
                                    </Link>
                                ))}
                            </CardContent>
                        </Card>
                    </Section>
                )}
            </Sections>
        </Page>
    );
}
