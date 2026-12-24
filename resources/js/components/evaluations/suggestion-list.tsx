import { IconArrowRight, IconCheck } from '@tabler/icons-react';

import { SuggestionValue } from '@/components/evaluations/suggestion-value';
import { EntityChip } from '@/components/inventory/entity-chip';
import { Button } from '@/components/ui/button';
import { labelOfField } from '@/lib/differences';
import { entities } from '@/lib/entities';
import type { Suggestion } from '@/types/evaluations';

interface Props {
    suggestions: Suggestion[];
    isApplying: boolean;
    onApply: (suggestions: Suggestion[]) => void;
}

/** Changes that an AI proposed, next to what is recorded now. */
export function SuggestionList({ suggestions, isApplying, onApply }: Props) {
    return (
        <ul className="divide-y rounded-md border bg-background">
            {suggestions.map((suggestion, index) => (
                <SuggestionRow
                    key={index}
                    suggestion={suggestion}
                    isApplying={isApplying}
                    onApply={() => onApply([suggestion])}
                />
            ))}
        </ul>
    );
}

interface RowProps {
    suggestion: Suggestion;
    isApplying: boolean;
    onApply: () => void;
}

function SuggestionRow({ suggestion, isApplying, onApply }: RowProps) {
    const { entity, field, action, value, current, is_done } = suggestion;
    const link = entities[entity.entity_type].links.find(({ rel }) => rel === field);
    /** What happens to a link among others, which has nothing to compare it with. */
    const linking = link && (action === 'remove' ? 'lepas' : !link.single && 'tambah');

    return (
        <li className="flex flex-wrap items-center gap-x-3 gap-y-1.5 px-2.5 py-2">
            <div className="flex min-w-0 flex-1 basis-60 flex-wrap items-center gap-1.5">
                <EntityChip entity={entity} />
                <span className="text-muted-foreground">{labelOfField(entity.entity_type, field)}:</span>
                {linking ? (
                    <span className="flex min-w-0 items-center gap-1.5">
                        {linking} <SuggestionValue type={entity.entity_type} field={field} value={value} />
                    </span>
                ) : (
                    <span className="flex min-w-0 flex-wrap items-center gap-1.5">
                        {!is_done && (
                            <>
                                <span className="text-muted-foreground">
                                    <SuggestionValue type={entity.entity_type} field={field} value={current} />
                                </span>
                                <IconArrowRight aria-label="menjadi" className="size-3.5 shrink-0" />
                            </>
                        )}
                        <SuggestionValue type={entity.entity_type} field={field} value={value} />
                    </span>
                )}
            </div>
            {is_done ? (
                <span className="flex items-center gap-1 text-xs text-tag-green-foreground">
                    <IconCheck className="size-3.5" /> Sudah
                </span>
            ) : (
                <Button variant="outline" size="sm" disabled={isApplying} onClick={onApply}>
                    Terapkan
                </Button>
            )}
        </li>
    );
}
