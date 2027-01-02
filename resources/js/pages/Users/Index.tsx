import { router, useForm, useHttp } from '@inertiajs/react';
import { IconDotsVertical, IconEye, IconKey, IconPlus, IconShieldOff, IconTrash, IconUsers } from '@tabler/icons-react';
import { type SubmitEvent, useState } from 'react';
import { toast } from 'sonner';

import { CopyBlock } from '@/components/copy-block';
import { Choice, FormField } from '@/components/form-field';
import { Page, Section, Sections } from '@/components/page';
import { PasswordInput } from '@/components/password-input';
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
import { Avatar, AvatarFallback } from '@/components/ui/avatar';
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
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Input } from '@/components/ui/input';
import { abilities, abilitiesMeaning, type Ability } from '@/lib/storages';
import type { Role } from '@/types/page';

interface User {
    id: number;
    name: string;
    email: string;
    role: Role;
    is_me: boolean;
    has_two_factor: boolean;
    sees_all_clients: boolean;
    client_ids: number[];
    project_ids: number[];
    storages: StorageGrant[];
}

interface ClientChoice {
    id: number;
    name: string;
    projects: { id: number; name: string }[];
}

interface Storage {
    id: number;
    name: string;
}

interface StorageGrant {
    id: number;
    ability: Ability;
}

interface Access {
    sees_all_clients: boolean | null;
    client_ids: number[];
    project_ids: number[];
    storages: StorageGrant[];
}

interface Choices {
    clients: ClientChoice[];
    storages: Storage[];
}

const roles: Record<Role, string> = { admin: 'Admin', editor: 'Editor', viewer: 'Hanya melihat' };

const refuse = (errors: Record<string, string>) => toast.error(Object.values(errors).join(' '));

/** A link to choose a new password, which only the answer to the request that made it carries. */
interface ResetLink {
    url: string;
    is_emailed: boolean;
    minutes: number;
    message: string;
}

export default function Index({ users, clients, storages }: { users: User[] } & Choices) {
    const [isAdding, setIsAdding] = useState(false);

    return (
        <Page
            icon={IconUsers}
            title="Pengguna"
            actions={
                <Button size="sm" onClick={() => setIsAdding(true)}>
                    <IconPlus /> Tambah
                </Button>
            }
        >
            <Sections>
                <Section
                    title="Pengguna"
                    description="Siapa saja yang bisa masuk, dan apa yang boleh dilakukannya. Perubahan berlaku sejak klik berikutnya orang itu."
                >
                    <Card>
                        <CardContent className="p-0">
                            <ul className="divide-y">
                                {users.map((user) => (
                                    <UserRow key={user.id} user={user} clients={clients} storages={storages} />
                                ))}
                            </ul>
                        </CardContent>
                    </Card>
                </Section>
                <Section title="Peran" description="Apa yang boleh dilakukan tiap peran.">
                    <Card>
                        <CardContent className="divide-y p-0">
                            <p className="px-3 py-2.5">
                                <span className="font-medium">Admin</span>
                                <span className="text-muted-foreground">
                                    {' '}
                                    boleh semuanya: akun dan server yang terhubung, backup, notifikasi, AI, pengaturan,
                                    pengguna, dan perubahan di provider, seperti DNS.
                                </span>
                            </p>
                            <p className="px-3 py-2.5">
                                <span className="font-medium">Editor</span>
                                <span className="text-muted-foreground">
                                    {' '}
                                    merapikan inventaris, tanpa menyentuh login yang disimpan dan tanpa mengubah apa pun
                                    di luar Layer8.
                                </span>
                            </p>
                            <p className="px-3 py-2.5">
                                <span className="font-medium">Hanya melihat</span>
                                <span className="text-muted-foreground">
                                    {' '}
                                    bisa melihat dan bertanya ke AI, tapi tidak bisa mengubah apa-apa.
                                </span>
                            </p>
                            <p className="px-3 py-2.5 text-muted-foreground">
                                Editor dan yang hanya melihat bisa dibatasi ke klien dan project tertentu. Penyimpanan
                                hanya untuk admin, kecuali diberikan ke orangnya.
                            </p>
                        </CardContent>
                    </Card>
                </Section>
            </Sections>
            {isAdding && <UserForm clients={clients} storages={storages} onClose={() => setIsAdding(false)} />}
        </Page>
    );
}

function UserRow({ user, ...choices }: { user: User } & Choices) {
    const [isRemoving, setIsRemoving] = useState(false);
    const [isLimiting, setIsLimiting] = useState(false);
    const [isUndecided, setIsUndecided] = useState(false);
    const [resetLink, setResetLink] = useState<ResetLink | null>(null);
    const resetLinkRequest = useHttp<Record<string, never>, ResetLink>({});
    const { id, name, email, role, is_me, has_two_factor } = user;

    // An admin saw every client by being one, so whoever stops being one sees none until it's chosen...
    const changeRole = (next: string) =>
        router.put(
            `/users/${id}`,
            { role: next },
            {
                preserveScroll: true,
                onError: refuse,
                onSuccess: () => {
                    if (role === 'admin' && next !== 'admin') {
                        setIsUndecided(true);
                        setIsLimiting(true);
                    }
                },
            },
        );
    const stopLimiting = () => {
        setIsLimiting(false);
        setIsUndecided(false);
    };

    const resetTwoFactor = () => router.delete(`/users/${id}/two-factor`, { preserveScroll: true, onError: refuse });

    const makeResetLink = async () => {
        try {
            await resetLinkRequest.post(`/users/${id}/password-reset`, {
                onSuccess: (link) => {
                    setResetLink(link);
                    toast.success(link.message);
                },
                onError: (errors) => refuse(errors as Record<string, string>),
            });
        } catch {
            toast.error('Link-nya tidak bisa dibuat. Coba lagi.');
        }
    };

    const remove = () =>
        router.delete(`/users/${id}`, {
            preserveScroll: true,
            onError: refuse,
            onFinish: () => setIsRemoving(false),
        });

    return (
        <li aria-label={name} className="flex flex-wrap items-center gap-x-3 gap-y-2 py-2.5 pr-2 pl-3">
            <Avatar>
                <AvatarFallback className="bg-tag-blue text-tag-blue-foreground">
                    {name.charAt(0).toUpperCase()}
                </AvatarFallback>
            </Avatar>
            <div className="min-w-0 flex-1 basis-48">
                <p className="flex items-center gap-2 truncate font-medium">
                    {name}
                    {is_me && <Badge variant="secondary">Anda</Badge>}
                    {has_two_factor && <Badge variant="secondary">2FA</Badge>}
                </p>
                <p className="truncate text-xs text-muted-foreground">
                    {email}
                    {role !== 'admin' && ` · ${summary(user)}`}
                </p>
            </div>
            <div className="ml-auto flex items-center gap-1">
                <Choice
                    aria-label={`Peran ${name}`}
                    className="w-36"
                    value={role}
                    choices={roles}
                    onChange={changeRole}
                />
                <DropdownMenu>
                    <DropdownMenuTrigger render={<Button variant="ghost" size="icon-sm" aria-label={`Atur ${name}`} />}>
                        <IconDotsVertical />
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="end" className="w-auto">
                        {role !== 'admin' && (
                            <DropdownMenuItem onClick={() => setIsLimiting(true)}>
                                <IconEye /> Atur akses
                            </DropdownMenuItem>
                        )}
                        {!is_me && (
                            <DropdownMenuItem onClick={makeResetLink}>
                                <IconKey /> Buat link ganti password
                            </DropdownMenuItem>
                        )}
                        {has_two_factor && !is_me && (
                            <DropdownMenuItem onClick={resetTwoFactor}>
                                <IconShieldOff /> Matikan login dua langkah
                            </DropdownMenuItem>
                        )}
                        <DropdownMenuItem variant="destructive" onClick={() => setIsRemoving(true)}>
                            <IconTrash /> Hapus
                        </DropdownMenuItem>
                    </DropdownMenuContent>
                </DropdownMenu>
            </div>
            {isLimiting && <AccessForm user={user} isUndecided={isUndecided} {...choices} onClose={stopLimiting} />}
            {resetLink && <ResetLinkDialog link={resetLink} user={user} onClose={() => setResetLink(null)} />}
            {isRemoving && (
                <AlertDialog open onOpenChange={(isOpen) => !isOpen && setIsRemoving(false)}>
                    <AlertDialogContent>
                        <AlertDialogHeader>
                            <AlertDialogTitle>Hapus {name}?</AlertDialogTitle>
                            <AlertDialogDescription>
                                {name} tidak bisa masuk lagi, dan obrolannya dengan AI ikut dihapus. Yang sudah
                                diubahnya di inventaris tetap ada.
                            </AlertDialogDescription>
                        </AlertDialogHeader>
                        <AlertDialogFooter>
                            <AlertDialogCancel>Batal</AlertDialogCancel>
                            <AlertDialogAction variant="destructive" onClick={remove}>
                                Hapus
                            </AlertDialogAction>
                        </AlertDialogFooter>
                    </AlertDialogContent>
                </AlertDialog>
            )}
        </li>
    );
}

/** What someone sees, for the list of people. */
function summary({ sees_all_clients, client_ids, project_ids, storages }: User) {
    const clients = sees_all_clients
        ? 'semua klien'
        : [
              client_ids.length > 0 && `${client_ids.length} klien`,
              project_ids.length > 0 && `${project_ids.length} project`,
          ]
              .filter(Boolean)
              .join(', ') || 'belum ada klien';

    return storages.length > 0 ? `${clients}, ${storages.length} penyimpanan` : clients;
}

function UserForm({ onClose, ...choices }: { onClose: () => void } & Choices) {
    const { data, setData, post, processing, errors } = useForm({
        name: '',
        email: '',
        role: 'viewer' as Role,
        password: '',
        access: { sees_all_clients: null, client_ids: [], project_ids: [], storages: [] } as Access,
    });
    const accessErrors = Object.fromEntries(
        Object.entries(errors as Record<string, string>)
            .filter(([name]) => name.startsWith('access.'))
            .map(([name, message]) => [name.split('.')[1], message]),
    );

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        post('/users', { preserveScroll: true, onSuccess: onClose });
    };

    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent showCloseButton={false} className="sm:max-w-[420px]">
                <DialogHeader>
                    <DialogTitle>Tambah pengguna</DialogTitle>
                    <DialogDescription>
                        Beri tahu password ini ke orangnya. Saat pertama masuk, dia diajak menggantinya sendiri.
                    </DialogDescription>
                </DialogHeader>
                <form noValidate onSubmit={save} className="flex min-w-0 flex-col gap-4">
                    <FormField id="name" label="Nama" error={errors.name}>
                        <Input
                            id="name"
                            autoComplete="off"
                            value={data.name}
                            aria-invalid={Boolean(errors.name)}
                            onChange={(event) => setData('name', event.target.value)}
                        />
                    </FormField>
                    <FormField id="email" label="Email" error={errors.email}>
                        <Input
                            id="email"
                            type="email"
                            autoComplete="off"
                            value={data.email}
                            aria-invalid={Boolean(errors.email)}
                            onChange={(event) => setData('email', event.target.value)}
                        />
                    </FormField>
                    <FormField id="role" label="Peran" error={errors.role}>
                        <Choice
                            id="role"
                            value={data.role}
                            choices={roles}
                            aria-invalid={Boolean(errors.role)}
                            onChange={(role) => setData('role', role as Role)}
                        />
                    </FormField>
                    {data.role !== 'admin' && (
                        <AccessFields
                            role={data.role}
                            access={data.access}
                            errors={accessErrors}
                            onChange={(access) => setData('access', { ...data.access, ...access })}
                            {...choices}
                        />
                    )}
                    <FormField id="password" label="Password" hint="Minimal 8 karakter." error={errors.password}>
                        <PasswordInput
                            id="password"
                            autoComplete="new-password"
                            value={data.password}
                            aria-invalid={Boolean(errors.password)}
                            onChange={(event) => setData('password', event.target.value)}
                        />
                    </FormField>
                    <DialogFooter>
                        <Button type="button" variant="outline" onClick={onClose}>
                            Batal
                        </Button>
                        <Button type="submit" disabled={processing}>
                            {processing ? 'Menyimpan...' : 'Simpan'}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}

function AccessForm({
    user,
    isUndecided,
    onClose,
    ...choices
}: { user: User; isUndecided: boolean; onClose: () => void } & Choices) {
    const { data, setData, put, processing, errors } = useForm<Access>({
        sees_all_clients: isUndecided ? null : user.sees_all_clients,
        client_ids: user.client_ids,
        project_ids: user.project_ids,
        storages: user.storages,
    });

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        put(`/users/${user.id}/access`, { preserveScroll: true, onSuccess: onClose });
    };

    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent showCloseButton={false} className="sm:max-w-[480px]">
                <DialogHeader>
                    <DialogTitle>Akses {user.name}</DialogTitle>
                    <DialogDescription>
                        {isUndecided
                            ? `${user.name} bukan admin lagi. Sampai Anda memilih, ${user.name} tidak melihat klien mana pun.`
                            : `Klien dan project yang boleh dilihat ${user.name}, dan penyimpanan yang boleh dipakainya.`}
                    </DialogDescription>
                </DialogHeader>
                <form noValidate onSubmit={save} className="flex min-w-0 flex-col gap-4">
                    <AccessFields
                        role={user.role}
                        access={data}
                        errors={errors}
                        onChange={(access) => setData((data) => ({ ...data, ...access }))}
                        {...choices}
                    />
                    <DialogFooter>
                        <Button type="button" variant="outline" onClick={onClose}>
                            Batal
                        </Button>
                        <Button type="submit" disabled={processing}>
                            {processing ? 'Menyimpan...' : 'Simpan'}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}

const toggled = (ids: number[], id: number, isOn: boolean) =>
    isOn ? [...ids.filter((other) => other !== id), id] : ids.filter((other) => other !== id);

function AccessFields({
    role,
    access,
    errors,
    clients,
    storages,
    onChange,
}: {
    role: Role;
    access: Access;
    errors: Partial<Record<string, string>>;
    onChange: (access: Partial<Access>) => void;
} & Choices) {
    const { sees_all_clients, client_ids, project_ids } = access;
    const abilityOf = (id: number) => {
        const ability = access.storages.find((grant) => grant.id === id)?.ability;
        return role === 'viewer' && ability === 'manage' ? 'view' : (ability ?? '');
    };
    const grant = (id: number, ability: string) =>
        onChange({
            storages: [
                ...access.storages.filter((grant) => grant.id !== id),
                ...(ability ? [{ id, ability: ability as Ability }] : []),
            ],
        });

    return (
        <>
            <FormField
                id="sees_all_clients"
                label="Klien yang terlihat"
                error={errors.sees_all_clients ?? errors.client_ids ?? errors.project_ids}
            >
                <Choice
                    id="sees_all_clients"
                    value={sees_all_clients === null ? '' : sees_all_clients ? 'all' : 'chosen'}
                    choices={{ all: 'Semua klien', chosen: 'Klien dan project tertentu' }}
                    aria-invalid={Boolean(errors.sees_all_clients)}
                    onChange={(choice) => onChange({ sees_all_clients: choice === 'all' })}
                />
            </FormField>
            {sees_all_clients === false && (
                <div className="max-h-56 divide-y overflow-y-auto rounded-md border">
                    {clients.length === 0 && <p className="px-3 py-2 text-muted-foreground">Belum ada klien.</p>}
                    {clients.map((client) => {
                        const hasClient = client_ids.includes(client.id);

                        return (
                            <div key={client.id} className="flex flex-col gap-1.5 px-3 py-2">
                                <label className="flex w-fit cursor-pointer items-center gap-2 font-medium">
                                    <Checkbox
                                        checked={hasClient}
                                        onCheckedChange={(isOn) =>
                                            onChange({ client_ids: toggled(client_ids, client.id, isOn) })
                                        }
                                    />
                                    {client.name}
                                </label>
                                {client.projects.map((project) => (
                                    <label
                                        key={project.id}
                                        className="ml-5 flex w-fit cursor-pointer items-center gap-2 text-muted-foreground"
                                    >
                                        <Checkbox
                                            disabled={hasClient}
                                            checked={hasClient || project_ids.includes(project.id)}
                                            onCheckedChange={(isOn) =>
                                                onChange({ project_ids: toggled(project_ids, project.id, isOn) })
                                            }
                                        />
                                        {project.name}
                                    </label>
                                ))}
                            </div>
                        );
                    })}
                </div>
            )}
            {storages.length > 0 && (
                <div className="flex flex-col gap-2">
                    <div>
                        <p className="font-medium">Penyimpanan</p>
                        <p className="text-xs text-muted-foreground">{abilitiesMeaning}</p>
                    </div>
                    {storages.map((storage) => (
                        <div key={storage.id} className="flex items-center justify-between gap-3">
                            <span className="truncate">{storage.name}</span>
                            <Choice
                                aria-label={`Akses ke ${storage.name}`}
                                className="w-40"
                                value={abilityOf(storage.id)}
                                blank="Tidak boleh"
                                choices={role === 'viewer' ? { view: abilities.view } : abilities}
                                onChange={(ability) => grant(storage.id, ability)}
                            />
                        </div>
                    ))}
                </div>
            )}
        </>
    );
}

function ResetLinkDialog({ link, user, onClose }: { link: ResetLink; user: User; onClose: () => void }) {
    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent className="sm:max-w-[480px]">
                <DialogHeader>
                    <DialogTitle>Link ganti password untuk {user.name}</DialogTitle>
                    <DialogDescription>
                        {link.is_emailed
                            ? `Link ini juga dikirim lewat email ke ${user.email}.`
                            : 'Link ini tidak dikirim lewat email, jadi kirimkan sendiri ke orangnya.'}{' '}
                        Link ini hanya muncul sekarang, berlaku {link.minutes} menit, dan hanya bisa dipakai sekali.
                    </DialogDescription>
                </DialogHeader>
                <CopyBlock label="Link ganti password" text={link.url} />
                <DialogFooter>
                    <Button onClick={onClose}>Selesai</Button>
                </DialogFooter>
            </DialogContent>
        </Dialog>
    );
}
