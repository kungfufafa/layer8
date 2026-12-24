import { useForm } from '@inertiajs/react';
import { IconExternalLink } from '@tabler/icons-react';
import type { ComponentProps, ReactNode, SubmitEvent } from 'react';

import { GoogleSteps } from '@/components/backups/google-steps';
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
import { destinationKinds } from '@/lib/backups';
import { suggestName } from '@/lib/inventory';
import type { Destination, DestinationKind } from '@/types/backups';

const choices = Object.fromEntries(
    Object.entries(destinationKinds).map(([kind, { label, icon: Icon }]) => [
        kind,
        <span key={kind} className="flex items-center gap-2">
            <Icon className="size-4" /> {label}
        </span>,
    ]),
);

/** The fields that each kind has besides a name and a folder. */
const fields = {
    drive: ['client_id', 'client_secret'],
    s3: ['endpoint', 'region', 'access_key_id', 'secret_access_key'],
    sftp: ['host', 'port', 'username', 'password'],
    ftp: ['host', 'port', 'username', 'password', 'uses_tls'],
    other: ['config'],
} as const satisfies Record<DestinationKind, string[]>;

type TextField = 'name' | 'folder' | Exclude<(typeof fields)[DestinationKind][number], 'uses_tls'>;

const unchanged = 'Kosongkan kalau cuma namanya yang diganti.';

interface Props {
    /** The destination to change, or nothing to add one. */
    destination?: Destination;
    /** The kind that is chosen at first for a new destination. */
    initialKind?: DestinationKind;
    destinations: Destination[];
    /** Where Google sends people back to after they log in. */
    googleCallback: string;
    onClose: () => void;
}

export function DestinationForm({ destination, initialKind = 'drive', destinations, googleCallback, onClose }: Props) {
    const { data, setData, transform, errors, processing, post, put } = useForm(() => {
        const kind = destination?.kind ?? initialKind;
        const settings = destination?.settings;

        return {
            kind,
            name: destination?.name ?? suggestName(destinationKinds[kind].label, destinations),
            folder: destination?.folder ?? (kind === 's3' ? '' : 'layer8'),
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
    const { kind } = data;
    const messages = errors as Partial<Record<string, string>>;

    transform((input) => ({
        kind: input.kind,
        name: input.name,
        folder: input.folder,
        ...Object.fromEntries(fields[input.kind].map((field) => [field, input[field]])),
    }));

    const changeKind = (kind: DestinationKind) =>
        setData((current) => ({
            ...current,
            kind,
            name:
                current.name === suggestName(destinationKinds[current.kind].label, destinations)
                    ? suggestName(destinationKinds[kind].label, destinations)
                    : current.name,
            folder: kind === 's3' ? '' : current.folder || 'layer8',
        }));

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        const options = { preserveScroll: true, onSuccess: onClose };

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

    const forms: Record<DestinationKind, ReactNode> = {
        drive: (
            <>
                {!destination && <GoogleSteps callback={googleCallback} />}
                {field('client_id', 'Client ID', { placeholder: '….apps.googleusercontent.com' })}
                {field('client_secret', 'Client secret', { isSecret: true, hint: destination && unchanged })}
                {field('folder', 'Folder', {
                    hint: 'Dibuat otomatis. Layer8 cuma bisa melihat file yang dibuatnya sendiri di Drive Anda.',
                })}
            </>
        ),
        s3: (
            <>
                {field('endpoint', 'Endpoint', {
                    placeholder: 'https://….r2.cloudflarestorage.com',
                    hint: 'Alamat S3 API dari penyedianya, tanpa nama bucket.',
                    action: (
                        <a
                            href="https://dash.cloudflare.com/?to=/:account/r2/api-tokens"
                            target="_blank"
                            rel="noreferrer"
                            className="inline-flex items-center gap-0.5 text-xs text-primary hover:underline"
                        >
                            Buat token R2 <IconExternalLink className="size-3.5" />
                        </a>
                    ),
                })}
                {field('folder', 'Bucket', {
                    placeholder: 'nama-bucket',
                    hint: 'Harus sudah ada. Boleh ditambah folder, misalnya nama-bucket/layer8.',
                })}
                {field('access_key_id', 'Access key ID')}
                {field('secret_access_key', 'Secret access key', {
                    isSecret: true,
                    hint: destination ? unchanged : 'Izinnya cukup Object Read & Write untuk bucket itu.',
                })}
                {!data.endpoint.includes('r2.cloudflarestorage.com') &&
                    field('region', 'Region', {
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
                                Untuk Dropbox, OneDrive, Backblaze, dan puluhan lainnya. Jalankan{' '}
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
                        {kind === 'drive'
                            ? 'Setelah ini Anda masuk di Google untuk memberi izin.'
                            : 'Langsung dicoba dengan menyimpan lalu menghapus satu file kecil. Password dan kuncinya disimpan terenkripsi.'}
                    </DialogDescription>
                </DialogHeader>
                <form noValidate onSubmit={save} className="flex flex-col gap-4">
                    {!destination && (
                        <FormField id="kind" label="Jenis" error={errors.kind}>
                            <Choice
                                id="kind"
                                value={kind}
                                choices={choices}
                                onChange={(kind) => changeKind(kind as DestinationKind)}
                            />
                        </FormField>
                    )}
                    {field('name', 'Nama')}
                    {forms[kind]}
                    {messages.destination && (
                        <p role="alert" className="text-xs wrap-anywhere text-destructive">
                            {messages.destination}
                            {kind === 'ftp' &&
                                data.uses_tls &&
                                ' Kalau servernya tidak mendukung TLS, matikan enkripsinya.'}
                        </p>
                    )}
                    <DialogFooter>
                        <Button type="button" variant="outline" onClick={onClose}>
                            Batal
                        </Button>
                        <Button type="submit" disabled={processing}>
                            {processing ? 'Mencoba...' : kind === 'drive' ? 'Lanjut ke Google' : 'Simpan'}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}
