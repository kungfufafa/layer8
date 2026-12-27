import { Deferred, Link, router } from '@inertiajs/react';
import { IconChevronLeft, IconChevronRight, IconCloud, IconSearch, IconUpload, IconX } from '@tabler/icons-react';
import { useEffect, useRef, useState } from 'react';

import { Empty, Page, Sections } from '@/components/page';
import { FileRow } from '@/components/storages/file-row';
import { Usage } from '@/components/storages/storage-card';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Skeleton } from '@/components/ui/skeleton';
import { Status } from '@/components/ui/status';
import { useUploads } from '@/hooks/use-uploads';
import { accesses, healthOf } from '@/lib/backups';
import { folderUrl, namesOf, type Place } from '@/lib/storages';
import type { Listing, Storage } from '@/types/storages';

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
    /** Nothing where its files aren't shown. */
    listing?: Listing | null;
}

export default function Show(props: Props) {
    const { storage, path, filter, search, may_manage, upload_limit, listing } = props;
    const go = (place: Place) => router.get(folderUrl(storage.id, place), {}, { preserveState: true, replace: true });
    const known = listing && 'entries' in listing && !search && !filter ? listing.entries.map(({ name }) => name) : [];
    const uploads = useUploads({ storage: storage.id, folder: path, limit: upload_limit, names: known });
    const [isDropping, setIsDropping] = useState(false);
    const mayUpload = storage.may_browse && may_manage && !search;

    return (
        <Page
            icon={IconCloud}
            title={storage.name}
            parents={[{ label: 'Penyimpanan', href: '/backup-destinations' }]}
            actions={
                mayUpload && (
                    <Button size="sm" onClick={uploads.choose}>
                        <IconUpload /> <span className="max-md:sr-only">Unggah</span>
                    </Button>
                )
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
                            uploads.add([...event.dataTransfer.files]);
                        }
                    }}
                >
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
        </Page>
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

function Files({
    storage,
    path,
    filter,
    search,
    may_manage,
    deletes_to_trash,
    listing,
    onGo,
}: Props & { onGo: (place: Place) => void }) {
    if (!listing) {
        return null;
    }

    if ('failure' in listing) {
        return (
            <Empty>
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

/** A storage whose files aren't shown, with how it's doing and why that is. */
function Closed({ storage, is_admin }: Props) {
    const health = healthOf(storage);
    const isBackupsOnly = storage.access === 'backups_only';

    return (
        <Sections>
            <Card>
                <CardContent className="flex flex-col gap-3 p-4">
                    <div className="flex flex-wrap items-center gap-2">
                        <Status color={health.color}>{health.label}</Status>
                        <Badge variant={isBackupsOnly ? 'gray' : 'sky'}>{accesses[storage.access]}</Badge>
                    </div>
                    {storage.checked_at && <Usage storage={storage} />}
                    <p>
                        {isBackupsOnly
                            ? 'Penyimpanan ini hanya untuk backup, jadi isinya tidak ditampilkan di sini.'
                            : 'Penyimpanan ini belum tersambung, jadi isinya belum bisa ditampilkan.'}{' '}
                        {is_admin ? (
                            <>
                                {isBackupsOnly ? 'Ubah ke Semua file' : 'Sambungkan atau cek lagi'} di halaman{' '}
                                <Link href="/backup-destinations" className="text-primary hover:underline">
                                    Penyimpanan
                                </Link>
                                .
                            </>
                        ) : isBackupsOnly ? (
                            'Hanya admin yang bisa mengubahnya ke Semua file.'
                        ) : (
                            'Minta admin menyambungkannya.'
                        )}
                    </p>
                </CardContent>
            </Card>
        </Sections>
    );
}
