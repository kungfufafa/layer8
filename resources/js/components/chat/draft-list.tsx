import { Link } from '@inertiajs/react';
import { IconPencil } from '@tabler/icons-react';

import { ShortList } from '@/components/evaluations/short-list';
import { Done, ProposalRow } from '@/components/evaluations/suggestion-list';
import { SuggestionValue } from '@/components/evaluations/suggestion-value';
import { EntityChip } from '@/components/inventory/entity-chip';
import { EntityIcon } from '@/components/inventory/entity-icon';
import { Button } from '@/components/ui/button';
import { labelOfField } from '@/lib/differences';
import { entities } from '@/lib/entities';
import { hrefOfDraft, isReady, nameOf } from '@/lib/proposals';
import type { Draft } from '@/types/chat';

interface Props {
    drafts: Draft[];
    isSaving: boolean;
    onSave: (drafts: Draft[]) => void;
}

/** New items that an AI proposed, which are only added once someone agrees. */
export function DraftList({ drafts, isSaving, onSave }: Props) {
    return (
        <ShortList>
            {drafts.map((draft, index) => (
                <DraftRow key={index} draft={draft} isSaving={isSaving} onSave={() => onSave([draft])} />
            ))}
        </ShortList>
    );
}

function DraftRow({ draft, isSaving, onSave }: { draft: Draft; isSaving: boolean; onSave: () => void }) {
    const { entity_type: type, values, saved } = draft;
    const { label } = entities[type];
    const name = nameOf(draft);
    const form = <Link href={hrefOfDraft(draft)} />;

    return (
        <ProposalRow
            actions={
                saved ? (
                    <Done />
                ) : isReady(draft) ? (
                    <span className="flex items-center gap-1">
                        <Button
                            variant="ghost"
                            size="icon-sm"
                            aria-label="Ubah dulu di formulir"
                            title="Ubah dulu di formulir"
                            render={form}
                            nativeButton={false}
                        >
                            <IconPencil />
                        </Button>
                        <Button variant="outline" size="sm" disabled={isSaving} onClick={onSave}>
                            Tambahkan
                        </Button>
                    </span>
                ) : (
                    <Button variant="outline" size="sm" render={form} nativeButton={false}>
                        Buka formulir
                    </Button>
                )
            }
        >
            <span className="flex items-center gap-1.5 text-muted-foreground">
                <EntityIcon type={type} size="md" /> {label} baru{name && ':'}
            </span>
            {saved ? (
                <EntityChip entity={saved} />
            ) : (
                <>
                    {name && <span className="font-medium wrap-anywhere">{name}</span>}
                    {values
                        .filter(({ value }) => value !== name)
                        .map(({ field, value }, index) => (
                            <span key={index} className="flex min-w-0 flex-wrap items-center gap-1.5">
                                <span className="text-muted-foreground">{labelOfField(type, field)}:</span>
                                <SuggestionValue field={field} type={type} value={value} />
                            </span>
                        ))}
                </>
            )}
        </ProposalRow>
    );
}
