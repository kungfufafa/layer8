import { useForm } from '@inertiajs/react';
import { IconExternalLink } from '@tabler/icons-react';
import type { SubmitEvent } from 'react';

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
import { sources } from '@/lib/differences';
import type { LinkedAccount, Source } from '@/types/inventory';

const choices = Object.fromEntries(
    Object.entries(sources).map(([source, { label }]) => [
        source,
        <span key={source} className="flex items-center gap-2">
            <SourceIcon source={source as Source} className="size-4" /> {label}
        </span>,
    ]),
);

/** Suggests the provider's name, with a number when another account already has it. */
function suggestName(source: Source, accounts: LinkedAccount[]) {
    const { label } = sources[source];
    const isTaken = (name: string) => accounts.some((account) => account.name.toLowerCase() === name.toLowerCase());
    let name = label;

    for (let number = 2; isTaken(name); number++) {
        name = `${label} ${number}`;
    }

    return name;
}

interface Props {
    /** The account to change, or nothing to link a new one. */
    account?: LinkedAccount;
    /** The provider that is chosen at first for a new account. */
    initialSource?: Source;
    accounts: LinkedAccount[];
    onClose: () => void;
}

export function AccountForm({ account, initialSource = 'hostinger', accounts, onClose }: Props) {
    const { data, setData, errors, processing, post, put } = useForm(() => {
        const source: Source = account?.source ?? initialSource;

        return { source, name: account?.name ?? suggestName(source, accounts), token: '' };
    });
    const { label, tokenUrl, permissions } = sources[data.source];

    const changeSource = (source: Source) =>
        setData((current) => ({
            ...current,
            source,
            name: current.name === suggestName(current.source, accounts) ? suggestName(source, accounts) : current.name,
        }));

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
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
                    <DialogTitle>{account ? `Ubah ${account.name}` : 'Hubungkan akun'}</DialogTitle>
                    <DialogDescription>
                        Tokennya disimpan terenkripsi di database dan tidak ditampilkan lagi.
                    </DialogDescription>
                </DialogHeader>
                <form noValidate onSubmit={save} className="flex flex-col gap-4">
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
                    <FormField
                        id="token"
                        label={account ? 'Token baru' : 'Token API'}
                        hint={account ? 'Kosongkan kalau tokennya tidak diganti.' : permissions}
                        error={errors.token}
                        action={
                            <a
                                href={tokenUrl}
                                target="_blank"
                                rel="noreferrer"
                                className="inline-flex items-center gap-0.5 text-xs text-primary hover:underline"
                            >
                                Buat token <IconExternalLink className="size-3.5" />
                            </a>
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
                    <DialogFooter>
                        <Button type="button" variant="outline" onClick={onClose}>
                            Batal
                        </Button>
                        <Button type="submit" disabled={processing}>
                            {processing ? 'Mengecek...' : account ? 'Simpan' : 'Hubungkan'}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}
