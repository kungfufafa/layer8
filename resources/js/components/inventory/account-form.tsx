import { useForm } from '@inertiajs/react';
import { IconExternalLink } from '@tabler/icons-react';
import { type SubmitEvent, useState } from 'react';

import { CopyBlock } from '@/components/copy-block';
import { Choice, FormField } from '@/components/form-field';
import { SourceIcon } from '@/components/inventory/source-icon';
import { PasswordInput } from '@/components/password-input';
import { Button } from '@/components/ui/button';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { sources } from '@/lib/differences';
import { suggestName } from '@/lib/inventory';
import type { LinkedAccount, Source } from '@/types/inventory';

const choices = Object.fromEntries(
    Object.entries(sources).map(([source, { label }]) => [
        source,
        <span key={source} className="flex items-center gap-2">
            <SourceIcon source={source as Source} className="size-4" /> {label}
        </span>,
    ]),
);

/** Makes a token that can look at everything, and change nothing. */
const proxmoxCommand = [
    'pveum user add layer8@pve',
    'pveum acl modify / --users layer8@pve --roles PVEAuditor',
    'pveum user token add layer8@pve baca --privsep 0',
].join(' && ');

/** What a provider needs besides a token, when everyone runs it at an address of their own. */
const ownServers = {
    proxmox: {
        address: 'https://192.0.2.10:8006',
        addressHint: 'Yang biasa dibuka di browser.',
        user: 'ID token (full-tokenid)',
        userExample: 'layer8@pve!baca',
        token: 'Isi token (value)',
        separator: '=',
        unknownCertificate:
            'Sertifikatnya buatan Proxmox sendiri, jadi cuma Anda yang bisa memastikan ini memang servernya. Tokennya belum dikirim.',
        whereToCompare:
            'Di Proxmox, klik node-nya, lalu System → Certificates, dan bandingkan dengan kolom Fingerprint.',
    },
    cpanel: {
        address: 'https://server.example.net:2083',
        addressHint: 'Alamat cPanel yang biasa dibuka di browser, cukup nama servernya.',
        user: 'Username cPanel',
        userExample: 'namaakun',
        token: 'Token API',
        separator: ':',
        unknownCertificate:
            'Sertifikat di alamat itu tidak cocok dengan namanya atau tidak dikenal. Tokennya belum dikirim.',
        whereToCompare:
            'Kalau tadi yang diisi alamat IP atau nama domain Anda, kembali dan isi nama server dari penyedia hostingnya. Lanjutkan hanya kalau sidik jari ini memang milik server mereka.',
    },
};

interface Props {
    /** The account to change, or nothing to link a new one. */
    account?: LinkedAccount;
    /** The provider that is chosen at first for a new account. */
    initialSource?: Source;
    accounts: LinkedAccount[];
    onClose: () => void;
}

export function AccountForm({ account, initialSource = 'hostinger', accounts, onClose }: Props) {
    const { data, setData, transform, errors, clearErrors, processing, post, put } = useForm(() => {
        const source: Source = account?.source ?? initialSource;

        return {
            source,
            name: account?.name ?? suggestName(sources[source].label, accounts),
            address: account?.address ?? '',
            user: '',
            token: '',
            fingerprint: '',
        };
    });
    const { label, tokenUrl, permissions } = sources[data.source];
    const server = data.source === 'proxmox' || data.source === 'cpanel' ? ownServers[data.source] : null;
    /** The certificate that only a person can recognize, which takes a step of its own. */
    const fingerprint = errors.fingerprint;
    const [trusted, setTrusted] = useState('');

    transform(({ user, ...input }) => ({
        ...input,
        address: server ? input.address : '',
        token: server && (user || input.token) ? `${user.trim()}${server.separator}${input.token.trim()}` : input.token,
        fingerprint: fingerprint ?? trusted,
    }));

    const changeSource = (source: Source) =>
        setData((current) => ({
            ...current,
            source,
            name:
                current.name === suggestName(sources[current.source].label, accounts)
                    ? suggestName(sources[source].label, accounts)
                    : current.name,
        }));

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        setTrusted(fingerprint ?? trusted);
        const options = { preserveScroll: true, onSuccess: onClose };

        if (account) {
            put(`/linked-accounts/${account.id}`, options);
        } else {
            post('/linked-accounts', options);
        }
    };

    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent showCloseButton={false}>
                <DialogHeader>
                    <DialogTitle>
                        {fingerprint ? 'Cocokkan sidik jarinya' : account ? `Ubah ${account.name}` : 'Hubungkan akun'}
                    </DialogTitle>
                    <DialogDescription>
                        {fingerprint
                            ? server?.unknownCertificate
                            : 'Tokennya disimpan terenkripsi di database dan tidak ditampilkan lagi.'}
                    </DialogDescription>
                </DialogHeader>
                <form noValidate onSubmit={save} className="flex flex-col gap-4">
                    {fingerprint ? (
                        <div className="flex flex-col gap-1.5">
                            <code className="rounded-md border bg-background-secondary p-2.5 font-mono text-xs break-all">
                                {fingerprint}
                            </code>
                            <p className="text-xs text-foreground-light">{server?.whereToCompare}</p>
                        </div>
                    ) : (
                        <>
                            {!account && (
                                <FormField id="source" label="Penyedia" error={errors.source}>
                                    <Choice
                                        id="source"
                                        value={data.source}
                                        choices={choices}
                                        onChange={(source) => changeSource(source as Source)}
                                    />
                                </FormField>
                            )}
                            <FormField
                                id="name"
                                label="Nama akun"
                                hint={`Untuk membedakan, misalnya ${label} kantor.`}
                                error={errors.name}
                            >
                                <Input
                                    id="name"
                                    autoComplete="off"
                                    value={data.name}
                                    aria-invalid={Boolean(errors.name)}
                                    onChange={(event) => setData('name', event.target.value)}
                                />
                            </FormField>
                            {server && (
                                <>
                                    <FormField
                                        id="address"
                                        label="Alamat"
                                        hint={server.addressHint}
                                        error={errors.address}
                                    >
                                        <Input
                                            id="address"
                                            autoComplete="off"
                                            placeholder={server.address}
                                            value={data.address}
                                            aria-invalid={Boolean(errors.address)}
                                            onChange={(event) => setData('address', event.target.value)}
                                        />
                                    </FormField>
                                    {!account && data.source === 'proxmox' && (
                                        <div className="flex flex-col gap-1.5">
                                            <Label>Buat token</Label>
                                            <CopyBlock label="Perintah untuk Proxmox" text={proxmoxCommand} />
                                            <p className="text-xs text-foreground-light">
                                                Jalankan sekali di Shell salah satu node. Tokennya cuma bisa membaca.
                                            </p>
                                        </div>
                                    )}
                                    <FormField id="user" label={server.user}>
                                        <Input
                                            id="user"
                                            autoComplete="off"
                                            placeholder={server.userExample}
                                            value={data.user}
                                            onChange={(event) => setData('user', event.target.value)}
                                        />
                                    </FormField>
                                </>
                            )}
                            <FormField
                                id="token"
                                label={account ? 'Token baru' : (server?.token ?? 'Token API')}
                                hint={account ? 'Kosongkan kalau tokennya tidak diganti.' : permissions}
                                error={errors.token}
                                action={
                                    tokenUrl && (
                                        <a
                                            href={tokenUrl}
                                            target="_blank"
                                            rel="noreferrer"
                                            className="inline-flex items-center gap-0.5 text-xs text-primary hover:underline"
                                        >
                                            Buat token <IconExternalLink className="size-3.5" />
                                        </a>
                                    )
                                }
                            >
                                <PasswordInput
                                    id="token"
                                    autoComplete="off"
                                    value={data.token}
                                    aria-invalid={Boolean(errors.token)}
                                    onChange={(event) => setData('token', event.target.value)}
                                />
                            </FormField>
                        </>
                    )}
                    <DialogFooter>
                        {fingerprint ? (
                            <Button type="button" variant="outline" onClick={() => clearErrors('fingerprint')}>
                                Kembali
                            </Button>
                        ) : (
                            <Button type="button" variant="outline" onClick={onClose}>
                                Batal
                            </Button>
                        )}
                        <Button type="submit" disabled={processing}>
                            {processing
                                ? 'Mengecek...'
                                : fingerprint
                                  ? 'Cocok, lanjutkan'
                                  : account
                                    ? 'Simpan'
                                    : 'Hubungkan'}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}
