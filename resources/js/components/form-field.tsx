import type { ComponentProps, ReactNode } from 'react';

import { Label } from '@/components/ui/label';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';

interface FieldProps {
    id: string;
    label: string;
    hint?: ReactNode;
    error?: string;
    action?: ReactNode;
    children: ReactNode;
}

export function FormField({ id, label, hint, error, action, children }: FieldProps) {
    return (
        <div className="flex min-w-0 flex-col gap-1.5">
            <div className="flex min-h-3 items-center justify-between gap-2">
                <Label htmlFor={id}>{label}</Label>
                {action}
            </div>
            {children}
            {error ? (
                <p id={`${id}-error`} role="alert" className="text-xs text-destructive">
                    {error}
                </p>
            ) : (
                hint && <p className="text-xs text-foreground-secondary">{hint}</p>
            )}
        </div>
    );
}

interface ChoiceProps extends Omit<ComponentProps<typeof SelectTrigger>, 'value' | 'onChange'> {
    value: string;
    choices: Record<string, ReactNode>;
    /** What a blank value is called, if the choice may be left blank. */
    blank?: string;
    onChange: (value: string) => void;
}

export function Choice({ value, choices, blank, onChange, ...props }: ChoiceProps) {
    return (
        <Select value={value || null} onValueChange={(choice) => onChange(choice ?? '')}>
            <SelectTrigger {...props}>
                <SelectValue>
                    {(choice: string | null) =>
                        choice ? (
                            (choices[choice] ?? choice)
                        ) : (
                            <span className="text-foreground-light">{blank ?? 'Pilih'}</span>
                        )
                    }
                </SelectValue>
            </SelectTrigger>
            <SelectContent>
                {blank && <SelectItem value={null}>{blank}</SelectItem>}
                {Object.entries(choices).map(([choice, label]) => (
                    <SelectItem key={choice} value={choice}>
                        {label}
                    </SelectItem>
                ))}
            </SelectContent>
        </Select>
    );
}
