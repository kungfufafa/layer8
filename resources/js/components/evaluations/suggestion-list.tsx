import { IconArrowRight, IconCheck } from '@tabler/icons-react';
import type { ReactNode } from 'react';

import { ShortList } from '@/components/evaluations/short-list';
import { SuggestionValue } from '@/components/evaluations/suggestion-value';
import { EntityChip } from '@/components/inventory/entity-chip';
import { Button } from '@/components/ui/button';
import { labelOfField } from '@/lib/differences';
import { useRole } from '@/hooks/use-role';
import { entities } from '@/lib/entities';
import type { Suggestion } from '@/types/evaluations';

interface Props {
    suggestions: Suggestion[];
    isSaving: boolean;
    onSave: (suggestions: Suggestion[]) => void;
}

/** Changes that an AI proposed, next to what is recorded now. */
export function SuggestionList({ suggestions, isSaving, onSave }: Props) {
    return (
        <ShortList>
            {suggestions.map((suggestion, index) => (
                <SuggestionRow
                    key={index}
                    suggestion={suggestion}
                    isSaving={isSaving}
                    onSave={() => onSave([suggestion])}
                />
            ))}
        </ShortList>
    );
}

interface RowProps {
    suggestion: Suggestion;
    isSaving: boolean;
    onSave: () => void;
}

function SuggestionRow({ suggestion, isSaving, onSave }: RowProps) {
    const { entity, field, is_done } = suggestion;
    const { canEdit } = useRole();

    return (
        <ProposalRow
            actions={
                is_done ? (
                    <Done />
                ) : (
                    canEdit && (
                        <Button variant="outline" size="sm" disabled={isSaving} onClick={onSave}>
                            Terapkan
                        </Button>
                    )
                )
            }
        >
            <EntityChip entity={entity} />
            <span className="text-muted-foreground">{labelOfField(entity.entity_type, field)}:</span>
            <span className="flex min-w-0 flex-wrap items-center gap-1.5">
                <Change suggestion={suggestion} />
            </span>
        </ProposalRow>
    );
}

function Change({ suggestion: { entity, field, action, value, current, is_done } }: { suggestion: Suggestion }) {
    const { entity_type: type } = entity;
    const link = entities[type].links.find(({ rel }) => rel === field);

    if (action === 'not_applicable') {
        return 'tidak berlaku';
    }

    // One link among others has nothing to compare it with...
    if (link && (action === 'remove' || !link.single)) {
        return (
            <>
                {action === 'remove' ? 'lepas' : 'tambah'} <SuggestionValue type={type} field={field} value={value} />
            </>
        );
    }

    return (
        <>
            {!is_done && (
                <>
                    <span className="text-muted-foreground">
                        <SuggestionValue type={type} field={field} value={current} />
                    </span>
                    <IconArrowRight aria-label="menjadi" className="size-3.5 shrink-0" />
                </>
            )}
            <SuggestionValue type={type} field={field} value={value} />
        </>
    );
}

export function ProposalRow({ actions, children }: { actions: ReactNode; children: ReactNode }) {
    return (
        <li className="flex flex-wrap items-center gap-x-3 gap-y-1.5 px-2.5 py-2">
            <div className="flex min-w-0 flex-1 basis-60 flex-wrap items-center gap-1.5">{children}</div>
            {actions}
        </li>
    );
}

export function Done() {
    return (
        <span className="flex items-center gap-1 text-xs text-tag-green-foreground">
            <IconCheck className="size-3.5" /> Sudah
        </span>
    );
}
