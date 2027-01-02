import { useForm } from '@inertiajs/react';
import { IconExternalLink } from '@tabler/icons-react';
import { type SubmitEvent, useState } from 'react';

import { CopyBlock } from '@/components/copy-block';
import { FormField } from '@/components/form-field';
import { SourcePicker } from '@/components/inventory/source-picker';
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
import { suggestName } from '@/lib/inventory';
import { sources } from '@/lib/sources';
import type { LinkedAccount, Source } from '@/types/inventory';

interface Props {
    /** The account to change, or nothing to link a new one. */
    account?: LinkedAccount;
    accounts: LinkedAccount[];
    /** What a new account starts out as. */
    initialSource?: Source;
    /** Whether the person looks at what was read before it's recorded. */
    needsReview?: boolean;
    onClose: () => void;
    /** Once it was saved, which closes the form when nothing else is given. */
    onSaved?: () => void;
}

export function AccountForm({
    account,
    accounts,
    initialSource,
    needsReview = false,
    onClose,
    onSaved = onClose,
}: Props) {
    const { data, setData, transform, errors, clearErrors, processing, post, put } = useForm(() => {
        const source = account?.source ?? initialSource ?? null;

        return {
            source,
            name: account?.name ?? (source ? suggestName(sources[source].label, accounts) : ''),
            address: account?.address ?? '',
            /** The parts that it consists of, until they're sent as one. */
            token: source ? sources[source].credentials.map(() => '') : [],
            fingerprint: '',
        };
    });
    const details = data.source ? sources[data.source] : null;
    const { server, command, tokenUrl } = details ?? {};
    const keepToken =
        data.token.length > 1
            ? 'Kosongkan semuanya kalau tidak diganti. Kalau diganti, isi semuanya.'
            : 'Kosongkan kalau tidak diganti.';
    /** The certificate that only a person can recognize, which takes a step of its own. */
    const fingerprint = errors.fingerprint;
    const [trusted, setTrusted] = useState('');

    transform(({ token, ...input }) => ({
        ...input,
        address: server ? input.address : '',
        token: token.some(Boolean) ? token.map((part) => part.trim()).join(details?.separator ?? ':') : '',
        fingerprint: fingerprint ?? trusted,
        ...(needsReview && { review: true }),
    }));

    const changeSource = (source: Source) => {
        const suggestion = data.source && suggestName(sources[data.source].label, accounts);

        clearErrors();
        setTrusted('');
        setData((current) => ({
            ...current,
            source,
            name:
                !current.name || current.name === suggestion
                    ? suggestName(sources[source].label, accounts)
                    : current.name,
            address: '',
            token: sources[source].credentials.map(() => ''),
        }));
    };

    const changePart = (changed: number, value: string) =>
        setData(
            'token',
            data.token.map((part, index) => (index === changed ? value : part)),
        );

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        setTrusted(fingerprint ?? trusted);
        const options = { preserveScroll: true, onSuccess: onSaved };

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
                            ? `Sertifikat di alamat itu tidak dikenal atau tidak cocok dengan namanya, jadi cuma Anda yang bisa memastikan ini memang ${details?.label} Anda. Tokennya belum dikirim.`
                            : 'Tokennya disimpan terenkripsi di database dan tidak ditampilkan lagi.'}
                    </DialogDescription>
                </DialogHeader>
                <form noValidate onSubmit={save} className="flex flex-col gap-4">
                    {fingerprint ? (
                        <div className="flex flex-col gap-1.5">
                            <code className="rounded-md border bg-background-secondary p-2.5 font-mono text-xs break-all">
                                {fingerprint}
                            </code>
                            <p className="text-xs text-foreground-light">{server?.certificate.hint}</p>
                            {server?.certificate.command && (
                                <CopyBlock
                                    label="Perintah untuk melihat sidik jari"
                                    text={server.certificate.command}
                                />
                            )}
                        </div>
                    ) : (
                        <>
                            {!account && (
                                <FormField id="source" label="Penyedia" error={errors.source}>
                                    <SourcePicker
                                        id="source"
                                        value={data.source}
                                        isInvalid={Boolean(errors.source)}
                                        onChange={changeSource}
                                    />
                                </FormField>
                            )}
                            {details && (
                                <FormField
                                    id="name"
                                    label="Nama akun"
                                    hint={`Untuk membedakan, misalnya ${details.label} kantor.`}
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
                            )}
                            {server && (
                                <FormField id="address" label="Alamat" hint={server.hint} error={errors.address}>
                                    <Input
                                        id="address"
                                        autoComplete="off"
                                        placeholder={server.example}
                                        value={data.address}
                                        aria-invalid={Boolean(errors.address)}
                                        onChange={(event) => setData('address', event.target.value)}
                                    />
                                </FormField>
                            )}
                            {!account && command && (
                                <div className="flex flex-col gap-1.5">
                                    <Label>Buat token</Label>
                                    <CopyBlock label={command.label} text={command.text} />
                                    <p className="text-xs text-foreground-light">{command.hint}</p>
                                </div>
                            )}
                            {details?.credentials.map(({ label, example, isSecret }, index) => {
                                const id = `credential-${index}`;
                                const isLast = index === details.credentials.length - 1;
                                const CredentialInput = isSecret ? PasswordInput : Input;

                                return (
                                    <FormField
                                        key={id}
                                        id={id}
                                        label={label}
                                        // All parts are checked together, so what is said about them comes after the last...
                                        hint={isLast && (account ? keepToken : details.permissions)}
                                        error={isLast ? errors.token : undefined}
                                        action={index === 0 && tokenUrl && <TokenLink href={tokenUrl} />}
                                    >
                                        <CredentialInput
                                            id={id}
                                            autoComplete="off"
                                            placeholder={example}
                                            value={data.token[index]}
                                            aria-invalid={Boolean(errors.token)}
                                            onChange={(event) => changePart(index, event.target.value)}
                                        />
                                    </FormField>
                                );
                            })}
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
                        <Button type="submit" disabled={processing || !details}>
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

function TokenLink({ href }: { href: string }) {
    return (
        <a
            href={href}
            target="_blank"
            rel="noreferrer"
            className="inline-flex items-center gap-0.5 text-xs text-primary hover:underline"
        >
            Buat token <IconExternalLink className="size-3.5" />
        </a>
    );
}
