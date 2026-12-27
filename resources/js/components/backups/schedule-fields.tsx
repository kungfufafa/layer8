import { choiceOf, formatHour, frequencies, storageChoices } from '@/lib/backups';
import { Choice, FormField } from '@/components/form-field';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import type { Destination, Frequency, Schedule, SelfSchedule } from '@/types/backups';

const hours = Object.fromEntries(Array.from({ length: 24 }, (_, hour) => [String(hour), formatHour(hour)]));

export function defaultSchedule(destinations: Destination[]): Schedule {
    return {
        backup_destination_id: destinations.find(({ checked_at }) => checked_at)?.id ?? null,
        copy_destination_id: null,
        frequency: 'daily',
        hour: 2,
        timezone: Intl.DateTimeFormat().resolvedOptions().timeZone,
        keep_days: 30,
        tests_restores: true,
    };
}

interface Props {
    /** Without `tests_restores` for a schedule that can't try its backups out. */
    schedule: SelfSchedule & { tests_restores?: boolean };
    destinations: Destination[];
    /** Messages by field, without the name of whatever the schedule is part of. */
    errors: Partial<Record<string, string>>;
    /** What trying a backup out does, where that isn't restoring a database. */
    tryOut?: string;
    onChange: (changes: Partial<Schedule>) => void;
}

export function ScheduleFields({ schedule, destinations, errors, tryOut, onChange }: Props) {
    const choices = Object.fromEntries(
        destinations.map((destination) => {
            const { id, name } = destination;
            const { icon: Icon } = storageChoices[choiceOf(destination)];

            return [
                String(id),
                <span key={id} className="flex items-center gap-2">
                    <Icon className="size-4" /> {name}
                </span>,
            ];
        }),
    );

    return (
        <>
            <FormField id="backup_destination_id" label="Simpan di" error={errors.backup_destination_id}>
                <Choice
                    id="backup_destination_id"
                    value={String(schedule.backup_destination_id ?? '')}
                    choices={choices}
                    aria-invalid={Boolean(errors.backup_destination_id)}
                    onChange={(id) =>
                        onChange({
                            backup_destination_id: Number(id),
                            ...(String(schedule.copy_destination_id) === id && { copy_destination_id: null }),
                        })
                    }
                />
            </FormField>
            {destinations.length > 1 && (
                <FormField
                    id="copy_destination_id"
                    label="Salinan kedua di"
                    hint="Tiap backup yang berhasil disalin juga ke sini, tanpa backup ulang dari sumbernya."
                    error={errors.copy_destination_id}
                >
                    <Choice
                        id="copy_destination_id"
                        value={String(schedule.copy_destination_id ?? '')}
                        choices={Object.fromEntries(
                            Object.entries(choices).filter(([id]) => id !== String(schedule.backup_destination_id)),
                        )}
                        blank="Tidak ada"
                        aria-invalid={Boolean(errors.copy_destination_id)}
                        onChange={(id) => onChange({ copy_destination_id: id ? Number(id) : null })}
                    />
                </FormField>
            )}
            <div className="grid grid-cols-2 gap-3">
                <FormField id="frequency" label="Jadwal" error={errors.frequency}>
                    <Choice
                        id="frequency"
                        value={schedule.frequency}
                        choices={frequencies}
                        onChange={(frequency) => onChange({ frequency: frequency as Frequency })}
                    />
                </FormField>
                {schedule.frequency !== 'hourly' && (
                    <FormField id="hour" label="Jam" error={errors.hour}>
                        <Choice
                            id="hour"
                            value={String(schedule.hour)}
                            choices={hours}
                            onChange={(hour) => onChange({ hour: Number(hour) })}
                        />
                    </FormField>
                )}
            </div>
            <FormField
                id="keep_days"
                label="Simpan selama (hari)"
                hint="Yang lebih lama dihapus otomatis, tapi yang terbaru selalu disisakan."
                error={errors.keep_days}
            >
                <Input
                    id="keep_days"
                    inputMode="numeric"
                    autoComplete="off"
                    value={schedule.keep_days || ''}
                    aria-invalid={Boolean(errors.keep_days)}
                    onChange={(event) => onChange({ keep_days: Number(event.target.value.replace(/\D/g, '')) })}
                />
            </FormField>
            {schedule.tests_restores !== undefined && (
                <label className="flex items-start gap-2">
                    <Checkbox
                        className="mt-0.5"
                        checked={schedule.tests_restores}
                        onCheckedChange={(tests_restores) => onChange({ tests_restores })}
                    />
                    <span>
                        Coba restore tiap 30 hari
                        <span className="block text-xs text-foreground-light">
                            {tryOut ??
                                'Dipulihkan ke database sementara di server yang sama, lalu dihapus lagi. Database aslinya tidak disentuh.'}
                        </span>
                    </span>
                </label>
            )}
        </>
    );
}
