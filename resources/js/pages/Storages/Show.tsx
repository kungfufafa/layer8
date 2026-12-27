import { Deferred, Link, router } from '@inertiajs/react';
import {
    IconChevronLeft,
    IconChevronRight,
    IconCloud,
    IconSearch,
    IconUpload,
    IconUsers,
    IconX,
} from '@tabler/icons-react';
import { useEffect, useRef, useState } from 'react';

import { Choice } from '@/components/form-field';
import { Empty, Page, Sections } from '@/components/page';
import { FileRow } from '@/components/storages/file-row';
import { StorageCard } from '@/components/storages/storage-card';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Skeleton } from '@/components/ui/skeleton';
import { useUploads } from '@/hooks/use-uploads';
import { abilities, abilitiesMeaning, type Ability, folderUrl, namesOf, type Place } from '@/lib/storages';
import type { Role } from '@/types/page';
import type { Listing, Storage } from '@/types/storages';

/** Someone besides the admins, with what they may do at this storage. */
interface Person {
    id: number;
    name: string;
    email: string;
    role: Role;
    ability: Ability | null;
}

interface Props {
    storage: Storage;
    path: string;
    filter: string | null;
    search: string | null;
    may_manage: boolean;
    is_admin: boolean;
    /** Google and Microsoft keep what is deleted in their trash. */
    deletes_to_trash: boolean;
    /** How large an uploaded file may be, in bytes. */
    upload_limit: number;
    /** The server showed another key than when it was first connected, which only admins are told. */
    has_new_host_key: boolean;
    /** Who besides the admins may use it, which only admins are told. */
    people: Person[] | null;
    /** How many encryption keys it keeps, for admins. */
    key_count: number;
    /** Whether Layer8 backs up its own database, where the encryption keys are. */
    has_self_backup: boolean;
    google_callback: string;
    microsoft_callback: string;
    /** Nothing where its files aren't shown. */
    listing?: Listing | null;
}

export default function Show(props: Props) {
    const { storage, path, filter, search, may_manage, upload_limit, listing, people } = props;
    const go = (place: Place) => router.get(folderUrl(storage.id, place), {}, { preserveState: true, replace: true });
    const uploads = useUploads({ storage: storage.id, folder: path, limit: upload_limit });
    const [isDropping, setIsDropping] = useState(false);
    const [isSharing, setIsSharing] = useState(false);
    // Only a folder that was read, and that isn't one of backups, takes files...
    const mayUpload =
        storage.may_browse && may_manage && !search && !!listing && 'may_upload' in listing && listing.may_upload;

    return (
        <Page
            icon={IconCloud}
            title={storage.name}
            parents={[{ label: 'Penyimpanan', href: '/backup-destinations' }]}
            actions={
                <>
                    {people && (
                        <Button variant="outline" size="sm" onClick={() => setIsSharing(true)}>
                            <IconUsers /> <span className="max-md:sr-only">Akses</span>
                        </Button>
                    )}
                    {mayUpload && (
                        <Button size="sm" onClick={uploads.choose}>
                            <IconUpload /> <span className="max-md:sr-only">Unggah</span>
                        </Button>
                    )}
                </>
            }
        >
            {storage.may_browse ? (
                <div
                    className="flex min-h-0 flex-1 flex-col"
                    onDragOver={(event) => {
                        if (mayUpload) {
                            event.preventDefault();
                            setIsDropping(true);
                        }
                    }}
                    onDragLeave={() => setIsDropping(false)}
                    onDrop={(event) => {
                        if (mayUpload) {
                            event.preventDefault();
                            setIsDropping(false);
                            void uploads.add([...event.dataTransfer.files]);
                        }
                    }}
                >
                    {storage.failure && (
                        <div className="shrink-0 border-b border-border-light p-3">
                            <Trouble {...props} />
                        </div>
                    )}
                    {storage.encryption_key_id !== null && (
                        <p className="shrink-0 border-b border-border-light px-3 py-2 text-xs text-muted-foreground">
                            Enkripsi di sini hanya untuk backup. File yang diunggah dan dibuka di halaman ini tidak
                            terenkripsi.
                        </p>
                    )}
                    <Bar storage={storage} path={path} filter={filter} search={search} onGo={go} />
                    {uploads.progress}
                    <div
                        className={
                            isDropping ? 'min-h-0 flex-1 overflow-y-auto bg-accent' : 'min-h-0 flex-1 overflow-y-auto'
                        }
                    >
                        <Deferred data="listing" fallback={<Loading />}>
                            <Files {...props} onGo={go} />
                        </Deferred>
                    </div>
                </div>
            ) : (
                <Closed {...props} />
            )}
            {people && isSharing && <People storage={storage} people={people} onClose={() => setIsSharing(false)} />}
        </Page>
    );
}

/** How a storage is doing, with what an admin can do about it where it fails. */
function Trouble({
    storage,
    has_new_host_key,
    key_count,
    has_self_backup,
    google_callback,
    microsoft_callback,
}: Props) {
    return (
        <StorageCard
            storage={storage}
            storages={[storage]}
            hasNewHostKey={has_new_host_key}
            usedBy={[]}
            keyCount={key_count}
            removal={null}
            hasSelfBackup={has_self_backup}
            callbacks={{ google: google_callback, microsoft: microsoft_callback }}
            isOwnPage
        />
    );
}

/** Who besides the admins may look through a storage or write to it, which an admin changes here. */
function People({ storage, people, onClose }: { storage: Storage; people: Person[]; onClose: () => void }) {
    const [refusal, setRefusal] = useState<{ person: number; message: string } | null>(null);

    const choose = (person: Person, ability: string) =>
        router.put(
            `/backup-destinations/${storage.id}/access`,
            { user_id: person.id, ability: ability || null },
            {
                preserveScroll: true,
                preserveState: true,
                only: ['people'],
                onSuccess: () => setRefusal(null),
                onError: (errors) => setRefusal({ person: person.id, message: Object.values(errors).join(' ') }),
            },
        );

    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent className="sm:max-w-[520px]">
                <DialogHeader>
                    <DialogTitle>Akses ke {storage.name}</DialogTitle>
                    <DialogDescription>
                        Admin selalu bisa membuka semua penyimpanan. {abilitiesMeaning}
                    </DialogDescription>
                </DialogHeader>
                {people.length > 0 ? (
                    <ul className="flex flex-col gap-2">
                        {people.map((person) => (
                            <li key={person.id} className="flex flex-col gap-1">
                                <div className="flex items-center justify-between gap-3">
                                    <div className="min-w-0">
                                        <p className="truncate">{person.name}</p>
                                        <p className="truncate text-xs text-muted-foreground">{person.email}</p>
                                    </div>
                                    <Choice
                                        aria-label={`Akses ${person.name}`}
                                        className="w-40"
                                        value={person.ability ?? ''}
                                        blank="Tidak boleh"
                                        choices={person.role === 'viewer' ? { view: abilities.view } : abilities}
                                        onChange={(ability) => choose(person, ability)}
                                    />
                                </div>
                                {refusal?.person === person.id && (
                                    <p role="alert" className="text-xs wrap-anywhere text-destructive">
                                        {refusal.message}
                                    </p>
                                )}
                            </li>
                        ))}
                    </ul>
                ) : (
                    <p className="text-sm text-muted-foreground">Belum ada pengguna selain admin.</p>
                )}
            </DialogContent>
        </Dialog>
    );
}

interface BarProps {
    storage: Storage;
    path: string;
    filter: string | null;
    search: string | null;
    onGo: (place: Place) => void;
}

/** Where someone is, with a filter for the open folder and a search below it. */
function Bar({ storage, path, filter, search, onGo }: BarProps) {
    const [words, setWords] = useState(search ?? filter ?? '');
    const typing = useRef<ReturnType<typeof setTimeout>>(undefined);
    const names = namesOf(path);

    useEffect(() => {
        if (search || words.trim() === (filter ?? '')) {
            return;
        }

        typing.current = setTimeout(() => onGo({ path, filter: words.trim() }), 300);

        return () => clearTimeout(typing.current);
    }, [words]);

    return (
        <div className="flex shrink-0 flex-wrap items-center gap-x-2 gap-y-1.5 border-b border-border-light px-3 py-2">
            <nav
                aria-label="Folder"
                className="flex min-w-0 flex-1 basis-60 items-center gap-1 overflow-x-auto text-sm"
            >
                <Link href={folderUrl(storage.id, { path: '' })} className="shrink-0 font-medium hover:underline">
                    {storage.name}
                </Link>
                {names.map((name, index) => (
                    <span key={index} className="flex shrink-0 items-center gap-1">
                        <span aria-hidden className="text-muted-foreground">
                            /
                        </span>
                        <Link
                            href={folderUrl(storage.id, { path: names.slice(0, index + 1).join('/') })}
                            className="hover:underline"
                        >
                            {name}
                        </Link>
                    </span>
                ))}
            </nav>
            <form
                className="flex items-center gap-1 max-md:w-full"
                onSubmit={(event) => {
                    event.preventDefault();
                    // A filter that is still waiting for the typing to stop would replace the search...
                    clearTimeout(typing.current);
                    if (words.trim()) {
                        onGo({ path, search: words.trim() });
                    }
                }}
            >
                <Input
                    aria-label="Saring atau cari"
                    placeholder="Saring folder ini"
                    className="h-7 w-48 text-xs max-md:flex-1"
                    value={words}
                    onChange={(event) => setWords(event.target.value)}
                />
                <Button type="submit" variant="outline" size="sm" disabled={!words.trim()}>
                    <IconSearch /> <span className="max-md:sr-only">Cari di subfolder</span>
                </Button>
                {(search || filter) && (
                    <Button
                        type="button"
                        variant="ghost"
                        size="icon-sm"
                        aria-label="Hapus pencarian"
                        onClick={() => {
                            setWords('');
                            onGo({ path });
                        }}
                    >
                        <IconX />
                    </Button>
                )}
            </form>
        </div>
    );
}

function Files({ onGo, ...props }: Props & { onGo: (place: Place) => void }) {
    const { storage, path, filter, search, may_manage, deletes_to_trash, listing } = props;

    if (!listing) {
        return null;
    }

    if ('failure' in listing) {
        return (
            <Empty>
                {!storage.failure && (
                    <div className="w-full max-w-xl text-left">
                        <Trouble {...props} />
                    </div>
                )}
                <p className="font-medium text-foreground">Isinya tidak bisa dibuka sekarang</p>
                <p role="alert" className="max-w-xl wrap-anywhere">
                    {listing.failure}
                </p>
            </Empty>
        );
    }

    const isFound = 'is_complete' in listing;

    return (
        <>
            {isFound && !listing.is_complete && (
                <p className="border-b border-border-light px-3 py-2 text-xs text-muted-foreground">
                    Pencarian berhenti sebelum memeriksa semua subfolder. Pakai kata yang lebih khusus, atau buka
                    subfoldernya dulu.
                </p>
            )}
            {listing.entries.length > 0 ? (
                <ul aria-label={isFound ? 'Hasil pencarian' : 'Isi folder'} className="divide-y divide-border-light">
                    {listing.entries.map((entry) => (
                        <FileRow
                            key={entry.path}
                            storage={storage}
                            entry={entry}
                            mayManage={may_manage}
                            deletesToTrash={deletes_to_trash}
                            isFound={isFound}
                        />
                    ))}
                </ul>
            ) : (
                <Empty>
                    <p>
                        {search
                            ? `Tidak ada yang namanya memuat “${search}”.`
                            : filter
                              ? `Tidak ada yang namanya memuat “${filter}” di folder ini.`
                              : 'Folder ini kosong.'}
                    </p>
                </Empty>
            )}
            {'pages' in listing && listing.pages > 1 && (
                <div className="flex h-9 items-center justify-between gap-2 border-t border-border-light px-3 text-xs text-muted-foreground">
                    <span>{listing.total} file dan folder</span>
                    <div className="flex items-center gap-2">
                        <span>
                            Hal. {listing.page} / {listing.pages}
                        </span>
                        <Button
                            variant="ghost"
                            size="icon-sm"
                            aria-label="Halaman sebelumnya"
                            disabled={listing.page <= 1}
                            onClick={() => onGo({ path, filter, page: listing.page - 1 })}
                        >
                            <IconChevronLeft />
                        </Button>
                        <Button
                            variant="ghost"
                            size="icon-sm"
                            aria-label="Halaman berikutnya"
                            disabled={listing.page >= listing.pages}
                            onClick={() => onGo({ path, filter, page: listing.page + 1 })}
                        >
                            <IconChevronRight />
                        </Button>
                    </div>
                </div>
            )}
        </>
    );
}

function Loading() {
    return (
        <div aria-label="Memuat isi folder" className="flex flex-col gap-3 p-3">
            {[0, 1, 2, 3].map((row) => (
                <Skeleton key={row} className="h-5 w-full" />
            ))}
        </div>
    );
}

/** A storage whose files aren't shown, with how it's doing, why that is, and what an admin can do about it. */
function Closed(props: Props) {
    const { storage, is_admin } = props;
    const isBackupsOnly = storage.access === 'backups_only';

    return (
        <Sections>
            <div className="flex flex-col gap-3">
                <Trouble {...props} />
                <p>
                    {isBackupsOnly
                        ? 'Penyimpanan ini hanya untuk backup, jadi isinya tidak ditampilkan di sini.'
                        : 'Penyimpanan ini belum tersambung, jadi isinya belum bisa ditampilkan.'}{' '}
                    {is_admin
                        ? isBackupsOnly
                            ? 'Pilih Ubah di menu kartunya, lalu Semua file.'
                            : 'Sambungkan atau cek lagi dari kartunya.'
                        : isBackupsOnly
                          ? 'Hanya admin yang bisa mengubahnya ke Semua file.'
                          : 'Minta admin menyambungkannya.'}
                </p>
            </div>
        </Sections>
    );
}
