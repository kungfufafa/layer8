import { useForm } from '@inertiajs/react';
import { IconExternalLink } from '@tabler/icons-react';
import type { ComponentProps, ReactNode, SubmitEvent } from 'react';

import type { Callbacks } from '@/components/storages/storage-card';
import { GoogleSteps } from '@/components/storages/google-steps';
import { MicrosoftSteps } from '@/components/storages/microsoft-steps';
import { Choice, FormField } from '@/components/form-field';
import { PasswordInput } from '@/components/password-input';
import { SshKeyCommand } from '@/components/ssh-key-command';
import { Button } from '@/components/ui/button';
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
import { Textarea } from '@/components/ui/textarea';
import {
    accesses,
    choiceOf,
    describeAccess,
    logins,
    r2AccountOf,
    r2Endpoint,
    type StorageChoice,
    storageChoices,
} from '@/lib/backups';
import { suggestName } from '@/lib/inventory';
import type { Access, Destination } from '@/types/backups';

const choices = Object.fromEntries(
    Object.entries(storageChoices).map(([choice, { label, icon: Icon }]) => [
        choice,
        <span key={choice} className="flex items-center gap-2">
            <Icon className="size-4" /> {label}
        </span>,
    ]),
);

/** The fields that each choice has besides a name, a folder, and an access. */
const fields = {
    drive: ['client_id', 'client_secret'],
    onedrive: ['client_id', 'client_secret'],
    r2: ['access_key_id', 'secret_access_key'],
    s3: ['endpoint', 'region', 'access_key_id', 'secret_access_key'],
    sftp: ['host', 'port', 'username', 'password'],
    ftp: ['host', 'port', 'username', 'password', 'uses_tls'],
    other: ['config'],
} as const satisfies Record<StorageChoice, string[]>;

type TextField = 'name' | 'folder' | 'account_id' | Exclude<(typeof fields)[StorageChoice][number], 'uses_tls'>;

const isBucket = (choice: StorageChoice) => choice === 'r2' || choice === 's3';

const unchanged = 'Kosongkan kalau cuma namanya yang diganti.';

interface Props {
    /** The destination to change, or nothing to add one. */
    destination?: Destination;
    /** What is chosen at first for a new destination. */
    initialChoice?: StorageChoice;
    destinations: Destination[];
    callbacks: Callbacks;
    onClose: () => void;
    /** Once it was saved, which closes the form when nothing else is given. */
    onSaved?: () => void;
}

export function DestinationForm({
    destination,
    initialChoice = 'drive',
    destinations,
    callbacks,
    onClose,
    onSaved = onClose,
}: Props) {
    const { data, setData, transform, errors, setError, processing, post, put } = useForm(() => {
        const choice = destination ? choiceOf(destination) : initialChoice;
        const settings = destination?.settings;

        return {
            choice,
            access: destination?.access ?? ('backups_only' as Access),
            name: destination?.name ?? suggestName(storageChoices[choice].label, destinations),
            folder: destination?.folder ?? (isBucket(choice) ? '' : 'layer8'),
            account_id: r2AccountOf(settings?.endpoint) ?? '',
            client_id: settings?.client_id ?? '',
            client_secret: '',
            endpoint: settings?.endpoint ?? '',
            region: settings?.region ?? '',
            access_key_id: settings?.access_key_id ?? '',
            secret_access_key: '',
            host: settings?.host ?? '',
            port: String(settings?.port ?? ''),
            username: settings?.username ?? '',
            password: '',
            uses_tls: settings?.uses_tls ?? true,
            config: '',
        };
    });
    const { choice } = data;
    const login = logins[choice];
    const isLoggingIn =
        login !== undefined && (!destination || data.access !== destination.access || data.client_secret !== '');
    // Cloudflare R2 is told by its account, which is part of the address that the server checks...
    const messages: Partial<Record<string, string>> = { ...errors, account_id: errors.account_id ?? errors.endpoint };

    transform(({ choice, ...input }) => ({
        kind: choice === 'r2' ? 's3' : choice,
        name: input.name,
        folder: input.folder,
        access: input.access,
        ...(choice === 'r2' && { endpoint: r2Endpoint(input.account_id) }),
        ...Object.fromEntries(fields[choice].map((field) => [field, input[field]])),
    }));

    const changeChoice = (choice: StorageChoice) =>
        setData((current) => ({
            ...current,
            choice,
            name:
                current.name === suggestName(storageChoices[current.choice].label, destinations)
                    ? suggestName(storageChoices[choice].label, destinations)
                    : current.name,
            folder: isBucket(choice) ? '' : current.folder || 'layer8',
        }));

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        const options = { preserveScroll: true, onSuccess: onSaved };

        if (choice === 'r2' && !/^[0-9a-f]{32}$/i.test(data.account_id.trim())) {
            setError('account_id', 'Isi Account ID dari dasbor Cloudflare: 32 huruf dan angka.');
            return;
        }

        if (destination) {
            put(`/backup-destinations/${destination.id}`, options);
        } else {
            post('/backup-destinations', options);
        }
    };

    const field = (
        name: TextField,
        label: string,
        {
            hint,
            action,
            ...props
        }: Pick<ComponentProps<typeof FormField>, 'hint' | 'action'> &
            Omit<ComponentProps<typeof Input>, 'type'> & { isSecret?: boolean } = {},
    ) => {
        const { isSecret, ...rest } = props;
        const Field = isSecret ? PasswordInput : Input;

        return (
            <FormField id={name} label={label} hint={hint} action={action} error={messages[name]}>
                <Field
                    id={name}
                    autoComplete="off"
                    value={data[name]}
                    aria-invalid={Boolean(messages[name])}
                    onChange={(event) => setData(name, event.target.value)}
                    {...rest}
                />
            </FormField>
        );
    };

    const address = (portHint: string) => (
        <div className="grid grid-cols-[minmax(0,1fr)_5rem] gap-3">
            {field('host', 'Alamat', { placeholder: 'backup.example.com' })}
            {field('port', 'Port', { inputMode: 'numeric', placeholder: portHint })}
        </div>
    );

    const r2Token = (
        <a
            href="https://dash.cloudflare.com/?to=/:account/r2/api-tokens"
            target="_blank"
            rel="noreferrer"
            className="inline-flex items-center gap-0.5 text-xs text-primary hover:underline"
        >
            Buat token R2 <IconExternalLink className="size-3.5" />
        </a>
    );

    const keys = (
        <>
            {field('access_key_id', 'Access key ID')}
            {field('secret_access_key', 'Secret access key', {
                isSecret: true,
                hint: destination ? unchanged : 'Izinnya cukup Object Read & Write untuk bucket itu.',
            })}
        </>
    );

    const forms: Record<StorageChoice, ReactNode> = {
        drive: (
            <>
                {!destination && <GoogleSteps callback={callbacks.google} />}
                {field('client_id', 'Client ID', { placeholder: '….apps.googleusercontent.com' })}
                {field('client_secret', 'Client secret', { isSecret: true, hint: destination && unchanged })}
                {field('folder', 'Folder', { hint: 'Dibuat otomatis.' })}
            </>
        ),
        onedrive: (
            <>
                {!destination && <MicrosoftSteps callback={callbacks.microsoft} />}
                {field('client_id', 'Application (client) ID', { placeholder: '00000000-0000-0000-0000-000000000000' })}
                {field('client_secret', 'Client secret', { isSecret: true, hint: destination && unchanged })}
                {field('folder', 'Folder', { hint: 'Dibuat otomatis di OneDrive.' })}
            </>
        ),
        r2: (
            <>
                {field('account_id', 'Account ID', {
                    placeholder: '32 huruf dan angka',
                    hint: 'Ada di dasbor Cloudflare, di halaman R2.',
                    action: r2Token,
                })}
                {field('folder', 'Bucket', {
                    placeholder: 'nama-bucket',
                    hint: 'Harus sudah ada. Boleh ditambah folder, misalnya nama-bucket/layer8.',
                })}
                {keys}
            </>
        ),
        s3: (
            <>
                {field('endpoint', 'Endpoint', {
                    placeholder: 'https://s3.example.com',
                    hint: 'Alamat S3 API dari penyedianya, tanpa nama bucket.',
                })}
                {field('folder', 'Bucket', {
                    placeholder: 'nama-bucket',
                    hint: 'Harus sudah ada. Boleh ditambah folder, misalnya nama-bucket/layer8.',
                })}
                {keys}
                {field('region', 'Region', {
                    placeholder: 'us-east-1',
                    hint: 'Kosongkan kalau penyedianya tidak memakai region.',
                })}
            </>
        ),
        sftp: (
            <>
                {address('22')}
                {field('username', 'User')}
                {field('password', 'Password', {
                    isSecret: true,
                    hint: destination
                        ? 'Isi lagi kalau ada yang diubah selain namanya. Kalau kosong, Layer8 masuk dengan kuncinya sendiri.'
                        : 'Kosongkan untuk masuk dengan kunci milik Layer8.',
                })}
                {!data.password && !destination && (
                    <div className="flex flex-col gap-1.5">
                        <p className="text-xs text-muted-foreground">Jalankan ini sekali di server itu:</p>
                        <SshKeyCommand />
                    </div>
                )}
                {field('folder', 'Folder', { hint: 'Dibuat otomatis. Awali dengan / kalau bukan di folder user-nya.' })}
            </>
        ),
        ftp: (
            <>
                {address('21')}
                {field('username', 'User')}
                {field('password', 'Password', { isSecret: true, hint: destination && unchanged })}
                {field('folder', 'Folder', { hint: 'Dibuat otomatis.' })}
                <label className="flex items-start gap-2">
                    <Checkbox
                        className="mt-0.5"
                        checked={data.uses_tls}
                        onCheckedChange={(uses_tls) => setData('uses_tls', uses_tls)}
                    />
                    <span>
                        Enkripsi koneksinya (TLS)
                        <span className="block text-xs text-foreground-light">
                            Tanpa ini, password dan isi backup bisa dibaca di jalan.
                        </span>
                    </span>
                </label>
            </>
        ),
        other: (
            <>
                <FormField
                    id="config"
                    label="Pengaturan rclone"
                    hint={
                        destination ? (
                            unchanged
                        ) : (
                            <>
                                Untuk Dropbox, Backblaze, dan puluhan lainnya. Jalankan{' '}
                                <code className="font-mono">rclone config</code>, lalu tempel hasil{' '}
                                <code className="font-mono">rclone config show nama</code>.
                            </>
                        )
                    }
                    error={messages.config}
                >
                    <Textarea
                        id="config"
                        autoComplete="off"
                        spellCheck={false}
                        placeholder={'[nama]\ntype = dropbox\ntoken = …'}
                        className="max-h-48 font-mono"
                        value={data.config}
                        aria-invalid={Boolean(messages.config)}
                        onChange={(event) => setData('config', event.target.value)}
                    />
                </FormField>
                {field('folder', 'Folder', { hint: 'Untuk jenis S3, awali dengan nama bucket.' })}
            </>
        ),
    };

    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent showCloseButton={false}>
                <DialogHeader>
                    <DialogTitle>{destination ? `Ubah ${destination.name}` : 'Tambah penyimpanan'}</DialogTitle>
                    <DialogDescription>
                        {login
                            ? `Setelah ini Anda masuk di ${login} untuk memberi izin.`
                            : 'Langsung dicoba dengan menyimpan lalu menghapus satu file kecil. Password dan kuncinya disimpan terenkripsi.'}
                    </DialogDescription>
                </DialogHeader>
                <form noValidate onSubmit={save} className="flex flex-col gap-4">
                    {!destination && (
                        <FormField id="kind" label="Jenis" error={messages.kind}>
                            <Choice
                                id="kind"
                                value={choice}
                                choices={choices}
                                onChange={(choice) => changeChoice(choice as StorageChoice)}
                            />
                        </FormField>
                    )}
                    {field('name', 'Nama')}
                    {forms[choice]}
                    <FormField
                        id="access"
                        label="Akses"
                        hint={describeAccess(choice, data.access)}
                        error={messages.access}
                    >
                        <Choice
                            id="access"
                            value={data.access}
                            choices={accesses}
                            onChange={(access) => setData('access', access as Access)}
                        />
                    </FormField>
                    {messages.destination && (
                        <p role="alert" className="text-xs wrap-anywhere text-destructive">
                            {messages.destination}
                            {choice === 'ftp' &&
                                data.uses_tls &&
                                ' Kalau servernya tidak mendukung TLS, matikan enkripsinya.'}
                        </p>
                    )}
                    <DialogFooter>
                        <Button type="button" variant="outline" onClick={onClose}>
                            Batal
                        </Button>
                        <Button type="submit" disabled={processing}>
                            {processing ? 'Mencoba...' : isLoggingIn ? `Lanjut ke ${login}` : 'Simpan'}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}
