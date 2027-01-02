import { useForm } from '@inertiajs/react';
import type { SubmitEvent } from 'react';

import { FormField } from '@/components/form-field';
import { EntitySelect } from '@/components/inventory/entity-picker';
import { SshKeyCommand } from '@/components/ssh-key-command';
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
import type { Item } from '@/types/inventory';

interface Props {
    /** The server to connect, or nothing to add one by connecting to it. */
    server?: Item;
    onClose: () => void;
    /** Once it was saved, which closes the form when nothing else is given. */
    onSaved?: () => void;
}

export function ServerConnectionForm({ server, onClose, onSaved = onClose }: Props) {
    const connection = server?.facts?.connection;
    const address = server?.values.attributes.recorded_public_ip ?? server?.facts?.specs?.addresses[0];
    const { data, setData, errors, processing, post } = useForm({
        compute_node_id: server?.id ?? null,
        provider_id: null as number | null,
        host: connection?.host ?? String(address ?? ''),
        port: String(connection?.port ?? 22),
        username: connection?.username ?? 'root',
    });

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        post('/server-connections', { preserveScroll: true, preserveState: true, onSuccess: onSaved });
    };

    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent showCloseButton={false}>
                <DialogHeader>
                    <DialogTitle>{server ? `Hubungkan ${server.label}` : 'Hubungkan server'}</DialogTitle>
                    <DialogDescription>
                        {server
                            ? 'Speknya dibaca langsung dari server ini tiap jam.'
                            : 'Untuk VPS di penyedia mana pun. Nama dan speknya dibaca langsung dari servernya.'}
                    </DialogDescription>
                </DialogHeader>
                <form noValidate onSubmit={save} className="flex flex-col gap-4">
                    <div className="flex flex-col gap-1.5">
                        <Label>1. Jalankan ini sekali di servernya</Label>
                        <SshKeyCommand />
                    </div>
                    <div className="grid grid-cols-[minmax(0,1fr)_5rem] gap-3">
                        <FormField id="host" label="2. Alamat server" error={errors.host}>
                            <Input
                                id="host"
                                autoComplete="off"
                                placeholder="192.0.2.10"
                                value={data.host}
                                aria-invalid={Boolean(errors.host)}
                                onChange={(event) => setData('host', event.target.value.trim())}
                            />
                        </FormField>
                        <FormField id="port" label="Port" error={errors.port}>
                            <Input
                                id="port"
                                inputMode="numeric"
                                autoComplete="off"
                                value={data.port}
                                aria-invalid={Boolean(errors.port)}
                                onChange={(event) => setData('port', event.target.value.trim())}
                            />
                        </FormField>
                    </div>
                    <FormField
                        id="username"
                        label="3. User"
                        hint="User yang menjalankan perintah tadi, misalnya root atau ubuntu."
                        error={errors.username}
                    >
                        <Input
                            id="username"
                            autoComplete="off"
                            value={data.username}
                            aria-invalid={Boolean(errors.username)}
                            onChange={(event) => setData('username', event.target.value.trim())}
                        />
                    </FormField>
                    {!server && (
                        <FormField
                            id="provider_id"
                            label="Provider"
                            hint="Tempat servernya disewa. Boleh dikosongkan."
                            error={errors.provider_id}
                        >
                            <EntitySelect
                                id="provider_id"
                                type="provider"
                                value={data.provider_id}
                                isInvalid={Boolean(errors.provider_id)}
                                onChange={(value) => setData('provider_id', value)}
                            />
                        </FormField>
                    )}
                    <DialogFooter>
                        <Button type="button" variant="outline" onClick={onClose}>
                            Batal
                        </Button>
                        <Button type="submit" disabled={processing}>
                            {processing ? 'Menghubungi server...' : 'Hubungkan'}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}
