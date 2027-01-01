import { IconAlertTriangle } from '@tabler/icons-react';

import { Choice } from '@/components/form-field';
import { useKinds } from '@/components/inventory/attributes';
import { Button } from '@/components/ui/button';
import type { StepMode } from '@/lib/path-wizard';

export function KindChoice({
    category,
    ...props
}: { category: string } & Omit<Parameters<typeof Choice>[0], 'choices'>) {
    const kinds = useKinds(category);
    return <Choice choices={Object.fromEntries(kinds.map(({ kind, label }) => [kind, label]))} {...props} />;
}

export function ModeToggle({
    value,
    onChange,
    newLabel = 'Buat baru',
    existingLabel = 'Pakai yang ada',
}: {
    value: StepMode;
    onChange: (mode: StepMode) => void;
    newLabel?: string;
    existingLabel?: string;
}) {
    const modes: { key: StepMode; label: string }[] = [
        { key: 'new', label: newLabel },
        { key: 'existing', label: existingLabel },
        { key: 'skip', label: 'Lewati' },
    ];

    return (
        <div role="radiogroup" className="flex flex-wrap gap-1.5">
            {modes.map((mode) => (
                <Button
                    key={mode.key}
                    type="button"
                    size="sm"
                    variant={value === mode.key ? 'default' : 'outline'}
                    aria-pressed={value === mode.key}
                    onClick={() => onChange(mode.key)}
                >
                    {mode.label}
                </Button>
            ))}
        </div>
    );
}

export function SkipNotice({ message }: { message: string }) {
    return (
        <div className="flex items-start gap-2 rounded-lg border border-border-light bg-background-secondary p-3 text-xs text-muted-foreground">
            <IconAlertTriangle className="mt-0.5 size-4 shrink-0 text-tag-orange-foreground" />
            <p>{message}</p>
        </div>
    );
}
