import { router } from '@inertiajs/react';
import { useState } from 'react';

import { Choice } from '@/components/form-field';
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { abilities, abilitiesMeaning, type Ability } from '@/lib/storages';
import type { Role } from '@/types/page';
import type { Storage } from '@/types/storages';

/** Someone besides the admins, with what they may do at this storage. */
export interface Person {
    id: number;
    name: string;
    email: string;
    role: Role;
    ability: Ability | null;
}

/** Who besides the admins may look through a storage or write to it, which an admin changes here. */
export function People({ storage, people, onClose }: { storage: Storage; people: Person[]; onClose: () => void }) {
    const [refusal, setRefusal] = useState<{ person: number; message: string } | null>(null);
    // The answer that refuses someone also takes them off the list when they became an admin meanwhile, and then the
    // refusal stands above the list instead.
    const isRefusedListed = people.some(({ id }) => id === refusal?.person);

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
                {refusal && !isRefusedListed && (
                    <p role="alert" className="text-sm wrap-anywhere text-destructive">
                        {refusal.message}
                    </p>
                )}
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
