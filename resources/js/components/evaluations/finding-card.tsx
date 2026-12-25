import { router } from '@inertiajs/react';
import { IconArrowBackUp, IconCheck, IconEyeOff } from '@tabler/icons-react';
import { cn } from 'cn';

import { SuggestionList } from '@/components/evaluations/suggestion-list';
import { EntityChips } from '@/components/inventory/entity-chip';
import { SeverityIcon } from '@/components/inventory/problem-list';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardFooter } from '@/components/ui/card';
import { useRole } from '@/hooks/use-role';
import { findingCategories } from '@/lib/evaluations';
import type { Finding, Suggestion } from '@/types/evaluations';

interface Props {
    finding: Finding;
    isSaving: boolean;
    onSave: (suggestions: Suggestion[]) => void;
}

export function FindingCard({ finding, isSaving, onSave }: Props) {
    const { id, category, severity, title, explanation, suggestions, dismissed_at } = finding;
    const open = suggestions.filter(({ is_done }) => !is_done);
    const isSolved = suggestions.length > 0 && open.length === 0;
    const { canEdit } = useRole();

    const toggle = () => {
        const url = `/findings/${id}/dismissal`;
        const options = { preserveScroll: true, only: ['findings', 'items'] };

        if (dismissed_at) {
            router.delete(url, options);
        } else {
            router.post(url, {}, options);
        }
    };

    return (
        <li aria-label={title}>
            <Card>
                <CardContent className="flex flex-col gap-3">
                    <div className="flex gap-2">
                        <span className="pt-0.5">
                            {isSolved ? (
                                <IconCheck aria-label="Beres" className="size-4 shrink-0 text-tag-green-foreground" />
                            ) : (
                                <SeverityIcon severity={severity} />
                            )}
                        </span>
                        <div className="flex min-w-0 flex-1 flex-col gap-1">
                            <h3 className={cn('font-medium wrap-anywhere', isSolved && 'text-muted-foreground')}>
                                {title}
                            </h3>
                            <p className="wrap-anywhere whitespace-pre-line text-muted-foreground">{explanation}</p>
                            {finding.entities.length > 0 && (
                                <div className="pt-1">
                                    <EntityChips entities={finding.entities} limit={12} />
                                </div>
                            )}
                        </div>
                    </div>
                    {suggestions.length > 0 && (
                        <SuggestionList suggestions={suggestions} isSaving={isSaving} onSave={onSave} />
                    )}
                </CardContent>
                <CardFooter className="flex-wrap gap-2 px-3 py-1.5">
                    <span className="text-xs text-foreground-light">{findingCategories[category]}</span>
                    <div className="ml-auto flex items-center gap-1.5">
                        {canEdit && (dismissed_at || !isSolved) && (
                            <Button variant="ghost" size="sm" onClick={toggle}>
                                {dismissed_at ? <IconArrowBackUp /> : <IconEyeOff />}
                                {dismissed_at ? 'Kembalikan' : 'Abaikan'}
                            </Button>
                        )}
                        {canEdit && open.length > 1 && (
                            <Button size="sm" disabled={isSaving} onClick={() => onSave(open)}>
                                {isSaving ? 'Menyimpan...' : 'Terapkan semua'}
                            </Button>
                        )}
                    </div>
                </CardFooter>
            </Card>
        </li>
    );
}
