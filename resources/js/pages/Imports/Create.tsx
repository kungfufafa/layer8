import { useForm, usePage } from '@inertiajs/react';
import { IconFileImport } from '@tabler/icons-react';
import type { SubmitEvent } from 'react';

import { Choice, FormField } from '@/components/form-field';
import { Page, Section, Sections } from '@/components/page';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { entities } from '@/lib/entities';
import { queryOf } from '@/lib/navigation';

/** A zone file holds DNS records, written as a DNS server reads them rather than as a spreadsheet. */
const zone = 'zone';

const contents: Record<string, string> = {
    [zone]: 'File zona DNS (BIND)',
    ...Object.fromEntries(Object.entries(entities).map(([type, { label }]) => [type, `Spreadsheet ${label}`])),
};

export default function Create() {
    const given = queryOf(usePage().url).get('kind') ?? '';
    const { data, setData, errors, processing, transform, post } = useForm({
        kind: Object.hasOwn(contents, given) ? given : '',
        origin: '',
        file: null as File | null,
    });
    const isZone = data.kind === zone;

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
                    description="Layer8 membaca file dulu dan menunjukkan apa yang akan berubah di setiap baris. Belum ada yang disimpan sampai kamu menyetujuinya."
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
                                            ? 'Paling besar 5 MB dan 1.000 record.'
                                            : 'CSV dengan pemisah koma atau titik koma, paling besar 5 MB dan 1.000 baris. Judul kolomnya sama dengan nama isian di form, seperti di file yang diunduh dari Layer8.'
                                    }
                                    error={errors.file}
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
                                        tidak ada record yang dihapus.
                                    </p>
                                )}
                                <Button
                                    type="submit"
                                    className="self-start"
                                    disabled={processing || !data.kind || !data.file}
                                >
                                    Periksa file
                                </Button>
                            </form>
                        </CardContent>
                    </Card>
                </Section>
            </Sections>
        </Page>
    );
}
