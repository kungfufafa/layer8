import { router, useForm, usePage } from '@inertiajs/react';
import { IconDotsVertical, IconKey, IconPlus, IconShieldOff, IconTrash, IconUsers } from '@tabler/icons-react';
import { type SubmitEvent, useEffect, useState } from 'react';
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
import type { Role } from '@/types/page';

interface User {
    id: number;
    name: string;
    email: string;
    role: Role;
    is_me: boolean;
    has_two_factor: boolean;
}

const roles: Record<Role, string> = { admin: 'Admin', editor: 'Editor', viewer: 'Hanya melihat' };

const refuse = (errors: Record<string, string>) => toast.error(Object.values(errors).join(' '));

type ResetLink = NonNullable<ReturnType<typeof usePage>['flash']['reset_link']>;

export default function Index({ users }: { users: User[] }) {
    const [isAdding, setIsAdding] = useState(false);
    const [resetLink, setResetLink] = useState<ResetLink | null>(null);
    const { flash } = usePage();

    useEffect(() => {
        if (flash.reset_link) {
            setResetLink(flash.reset_link);
        }
    }, [flash.reset_link]);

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
                                    <UserRow key={user.id} user={user} />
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
                        </CardContent>
                    </Card>
                </Section>
            </Sections>
            {isAdding && <UserForm onClose={() => setIsAdding(false)} />}
            {resetLink && (
                <ResetLinkDialog
                    link={resetLink}
                    user={users.find((user) => user.id === resetLink.user_id)}
                    onClose={() => setResetLink(null)}
                />
            )}
        </Page>
    );
}

function UserRow({ user }: { user: User }) {
    const [isRemoving, setIsRemoving] = useState(false);
    const { id, name, email, role, is_me, has_two_factor } = user;

    const changeRole = (role: string) =>
        router.put(`/users/${id}`, { role }, { preserveScroll: true, onError: refuse });

    const resetTwoFactor = () => router.delete(`/users/${id}/two-factor`, { preserveScroll: true, onError: refuse });

    const makeResetLink = () =>
        router.post(`/users/${id}/password-reset`, {}, { preserveScroll: true, onError: refuse });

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
                <p className="truncate text-xs text-muted-foreground">{email}</p>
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

function UserForm({ onClose }: { onClose: () => void }) {
    const { data, setData, post, processing, errors } = useForm({
        name: '',
        email: '',
        role: 'viewer' as Role,
        password: '',
    });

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
                        Beri tahu password ini ke orangnya. Setelah masuk, dia bisa menggantinya sendiri.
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

function ResetLinkDialog({ link, user, onClose }: { link: ResetLink; user?: User; onClose: () => void }) {
    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent className="sm:max-w-[480px]">
                <DialogHeader>
                    <DialogTitle>Link ganti password{user && ` untuk ${user.name}`}</DialogTitle>
                    <DialogDescription>
                        {link.is_emailed
                            ? `Link ini juga dikirim lewat email ke ${user?.email ?? 'orangnya'}.`
                            : 'Email belum diatur di Layer8, jadi kirimkan link ini sendiri ke orangnya.'}{' '}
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
