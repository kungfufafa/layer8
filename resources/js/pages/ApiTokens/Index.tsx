import { router } from '@inertiajs/react';
import { IconApi, IconPlus, IconTrash, IconX } from '@tabler/icons-react';
import { type SubmitEvent, useState } from 'react';

import { CopyBlock } from '@/components/copy-block';
import { Choice, FormField } from '@/components/form-field';
import { Page, Section, Sections } from '@/components/page';
import {
    AlertDialog,
    AlertDialogAction,
    AlertDialogCancel,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogFooter,
    AlertDialogHeader,
    AlertDialogTitle,
} from '@/components/ui/alert-dialog';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import { Checkbox } from '@/components/ui/checkbox';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { request } from '@/lib/http';
import { formatDateTime } from '@/lib/inventory';

interface Client {
    id: number;
    name: string;
}

interface Token {
    id: number;
    name: string;
    owner: string | null;
    is_own: boolean;
    /** Null for a token that reads every client its owner sees. */
    clients: Client[] | null;
    expires_at: string | null;
    has_expired: boolean;
    last_used_at: string | null;
    created_at: string;
    /** When an admin took it back, which its owner sees until they clear it. */
    revoked_at: string | null;
    revoked_by: string | null;
}

const API_GUIDE = 'https://github.com/kungfufafa/layer8/blob/main/docs/api.md';

const lifetimes: Record<string, string> = { '30': '30 hari', '90': '90 hari', '365': '1 tahun' };

export default function Index({ tokens, clients }: { tokens: Token[]; clients: Client[] }) {
    const [isMaking, setIsMaking] = useState(false);
    const own = tokens.filter((token) => token.is_own);
    const others = tokens.filter((token) => !token.is_own);

    return (
        <Page
            icon={IconApi}
            title="Token API"
            parents={[{ label: 'Akun' }]}
            actions={
                <Button size="sm" onClick={() => setIsMaking(true)}>
                    <IconPlus /> Buat token
                </Button>
            }
        >
            <Sections>
                <Section
                    title="Token Anda"
                    description="Skrip, Ansible, dan Terraform membaca Layer8 dengan token. Token hanya bisa membaca, dan tidak pernah melihat lebih dari yang boleh Anda lihat saat itu."
                >
                    <TokenList tokens={own} empty="Belum ada token." />
                </Section>
                {others.length > 0 && (
                    <Section
                        title="Token orang lain"
                        description="Sebagai admin, Anda bisa mencabut token siapa pun. Pemiliknya melihat siapa yang mencabutnya."
                    >
                        <TokenList tokens={others} empty="" />
                    </Section>
                )}
                <Section title="Cara memakai" description="Kirim token di header Authorization.">
                    <CopyBlock
                        label="Contoh perintah"
                        text={`curl -H "Authorization: Bearer $LAYER8_TOKEN" ${window.location.origin}/api/v1/inventory`}
                    />
                    <p>
                        <a href={API_GUIDE} target="_blank" rel="noreferrer" className="text-primary hover:underline">
                            Panduan lengkap, juga untuk Ansible dan Terraform
                        </a>
                    </p>
                </Section>
            </Sections>
            {isMaking && <TokenForm clients={clients} onClose={() => setIsMaking(false)} />}
        </Page>
    );
}

function TokenList({ tokens, empty }: { tokens: Token[]; empty: string }) {
    return (
        <Card>
            <CardContent className="p-0">
                {tokens.length === 0 && <p className="px-3 py-2.5 text-muted-foreground">{empty}</p>}
                <ul className="divide-y">
                    {tokens.map((token) => (
                        <TokenRow key={token.id} token={token} />
                    ))}
                </ul>
            </CardContent>
        </Card>
    );
}

function TokenRow({ token }: { token: Token }) {
    const [isTakingBack, setIsTakingBack] = useState(false);
    const { id, name, owner, is_own, clients, expires_at, has_expired, last_used_at, revoked_at, revoked_by } = token;
    const reads =
        clients === null ? 'Semua klien' : clients.map((client) => client.name).join(', ') || 'Tidak ada klien';
    const ends = has_expired ? null : expires_at ? `berakhir ${formatDateTime(expires_at)}` : 'tanpa batas waktu';
    const used = last_used_at ? `terakhir dipakai ${formatDateTime(last_used_at)}` : 'belum pernah dipakai';

    const takeBack = () =>
        router.delete(`/api-tokens/${id}`, { preserveScroll: true, onFinish: () => setIsTakingBack(false) });

    if (revoked_at) {
        return (
            <li aria-label={name} className="flex items-center gap-3 py-2.5 pr-2 pl-3">
                <div className="min-w-0 flex-1">
                    <p className="flex items-center gap-2 truncate font-medium text-muted-foreground">
                        {name}
                        <Badge variant="secondary">Dicabut</Badge>
                    </p>
                    <p className="text-xs text-muted-foreground">
                        Dicabut oleh {revoked_by ?? 'admin'} pada {formatDateTime(revoked_at)}. Skrip yang memakainya
                        tidak bisa membaca Layer8 lagi.
                    </p>
                </div>
                <Button variant="ghost" size="icon-sm" aria-label={`Hapus ${name} dari daftar`} onClick={takeBack}>
                    <IconX />
                </Button>
            </li>
        );
    }

    return (
        <li aria-label={name} className="flex items-center gap-3 py-2.5 pr-2 pl-3">
            <div className="min-w-0 flex-1">
                <p className="flex items-center gap-2 truncate font-medium">
                    {name}
                    {has_expired && <Badge variant="secondary">Sudah berakhir</Badge>}
                </p>
                <p className="text-xs text-muted-foreground">
                    {[!is_own && owner, reads, ends, used].filter(Boolean).join(' · ')}
                </p>
            </div>
            <Button variant="ghost" size="icon-sm" aria-label={`Cabut ${name}`} onClick={() => setIsTakingBack(true)}>
                <IconTrash />
            </Button>
            {isTakingBack && (
                <AlertDialog open onOpenChange={(isOpen) => !isOpen && setIsTakingBack(false)}>
                    <AlertDialogContent>
                        <AlertDialogHeader>
                            <AlertDialogTitle>Cabut {name}?</AlertDialogTitle>
                            <AlertDialogDescription>
                                Skrip yang memakai token ini langsung tidak bisa membaca Layer8 lagi.
                            </AlertDialogDescription>
                        </AlertDialogHeader>
                        <AlertDialogFooter>
                            <AlertDialogCancel>Batal</AlertDialogCancel>
                            <AlertDialogAction variant="destructive" onClick={takeBack}>
                                Cabut
                            </AlertDialogAction>
                        </AlertDialogFooter>
                    </AlertDialogContent>
                </AlertDialog>
            )}
        </li>
    );
}

function TokenForm({ clients, onClose }: { clients: Client[]; onClose: () => void }) {
    const [name, setName] = useState('');
    const [lifetime, setLifetime] = useState('90');
    const [isForSome, setIsForSome] = useState(false);
    const [chosen, setChosen] = useState<number[]>([]);
    const [refusal, setRefusal] = useState('');
    const [isSaving, setIsSaving] = useState(false);
    const [value, setValue] = useState('');

    const make = async (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        setIsSaving(true);
        setRefusal('');
        try {
            const response = await request('POST', '/api-tokens', {
                name,
                expires_in_days: lifetime ? Number(lifetime) : null,
                clients: isForSome ? chosen.map((id) => ({ entity_type: 'client', id })) : null,
            });
            const { token } = (await response.json()) as { token: string };
            setValue(token);
            router.reload({ only: ['tokens'] });
        } catch (error) {
            setRefusal(error instanceof Error ? error.message : String(error));
        } finally {
            setIsSaving(false);
        }
    };

    if (value) {
        return (
            <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
                <DialogContent className="sm:max-w-[480px]">
                    <DialogHeader>
                        <DialogTitle>Token {name}</DialogTitle>
                        <DialogDescription>
                            Salin token ini sekarang. Layer8 tidak menyimpannya, jadi token ini tidak bisa ditampilkan
                            lagi.
                        </DialogDescription>
                    </DialogHeader>
                    <CopyBlock label="Token" text={value} />
                    <DialogFooter>
                        <Button onClick={onClose}>Selesai</Button>
                    </DialogFooter>
                </DialogContent>
            </Dialog>
        );
    }

    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent showCloseButton={false} className="sm:max-w-[420px]">
                <DialogHeader>
                    <DialogTitle>Buat token</DialogTitle>
                    <DialogDescription>Token hanya bisa membaca. Beri nama sesuai yang memakainya.</DialogDescription>
                </DialogHeader>
                <form noValidate onSubmit={make} className="flex min-w-0 flex-col gap-4">
                    <FormField id="name" label="Nama" hint="Misalnya: Ansible produksi.">
                        <Input
                            id="name"
                            autoComplete="off"
                            maxLength={100}
                            value={name}
                            onChange={(event) => setName(event.target.value)}
                        />
                    </FormField>
                    <FormField id="lifetime" label="Berlaku">
                        <Choice
                            id="lifetime"
                            value={lifetime}
                            blank="Tanpa batas waktu"
                            choices={lifetimes}
                            onChange={setLifetime}
                        />
                    </FormField>
                    <FormField id="clients" label="Klien yang dibaca">
                        <Choice
                            id="clients"
                            value={isForSome ? 'some' : 'all'}
                            choices={{ all: 'Semua klien yang boleh Anda lihat', some: 'Klien tertentu saja' }}
                            onChange={(choice) => setIsForSome(choice === 'some')}
                        />
                    </FormField>
                    {isForSome && (
                        <div className="max-h-56 divide-y overflow-y-auto rounded-md border">
                            {clients.length === 0 && (
                                <p className="px-3 py-2 text-muted-foreground">Belum ada klien.</p>
                            )}
                            {clients.map((client) => (
                                <label key={client.id} className="flex cursor-pointer items-center gap-2 px-3 py-2">
                                    <Checkbox
                                        checked={chosen.includes(client.id)}
                                        onCheckedChange={(isOn) =>
                                            setChosen((ids) =>
                                                isOn ? [...ids, client.id] : ids.filter((id) => id !== client.id),
                                            )
                                        }
                                    />
                                    {client.name}
                                </label>
                            ))}
                        </div>
                    )}
                    {refusal && (
                        <p role="alert" className="text-destructive">
                            {refusal}
                        </p>
                    )}
                    <DialogFooter>
                        <Button type="button" variant="outline" onClick={onClose}>
                            Batal
                        </Button>
                        <Button type="submit" disabled={isSaving || !name.trim()}>
                            {isSaving ? 'Membuat...' : 'Buat'}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}
