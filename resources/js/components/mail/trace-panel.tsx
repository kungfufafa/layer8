import { IconRoute } from '@tabler/icons-react';
import { cn } from 'cn';
import { useMemo, useState } from 'react';

import { FormField } from '@/components/form-field';
import { SidePanel } from '@/components/side-panel';
import { Badge } from '@/components/ui/badge';
import { Textarea } from '@/components/ui/textarea';
import { formatDateTime } from '@/lib/inventory';
import { formatDelay, type MailTrace, traceEmail } from '@/lib/mail';
import type { MailService } from '@/types/mail';

function summarize({ stops, slowest, total }: MailTrace) {
    if (slowest === null) {
        return `Email ini tidak tertahan. Sampai dalam ${formatDelay(total)}.`;
    }

    const { place, held } = stops[slowest];
    const next = stops[slowest + 1]?.place;

    return `Paling lama di ${place}, ${formatDelay(held)}${next ? ` sebelum diterima ${next}` : ''}.`;
}

function explain({ stops, slowest }: MailTrace) {
    if (slowest === null) {
        return null;
    }

    if (slowest === 0 && stops[0].hosts.length === 0) {
        return 'Emailnya baru sampai di server pertama selama itu. Biasanya karena dikirim terjadwal, aplikasi email sedang offline, atau jam komputernya salah.';
    }

    return stops[slowest + 1]
        ? 'Bisa karena antreannya panjang, atau karena server berikutnya menunda dan menyuruhnya mencoba lagi nanti.'
        : 'Bisa karena sedang diperiksa dari spam dan virus.';
}

function Result({ trace }: { trace: MailTrace }) {
    const { stops, slowest, checks } = trace;
    const longest = Math.max(1, ...stops.map(({ held }) => held));
    const isDoubted = checks.some(({ result }) => result !== 'pass');

    return (
        <div className="flex flex-col gap-4">
            <div aria-live="polite">
                <p className="font-medium">{summarize(trace)}</p>
                <p className="text-xs text-muted-foreground">{explain(trace)}</p>
            </div>
            <ol className="flex flex-col gap-3">
                {stops.map(({ place, hosts, arrived_at, held }, index) => (
                    <li key={arrived_at + place} className="flex flex-col gap-1">
                        <div className="flex gap-3">
                            <span className="min-w-0 font-medium wrap-anywhere">{place}</span>
                            <span
                                className={cn(
                                    'ml-auto shrink-0 tabular-nums',
                                    index === slowest ? 'text-tag-orange-foreground' : 'text-muted-foreground',
                                )}
                            >
                                {formatDelay(held)}
                            </span>
                        </div>
                        <div className="h-1 overflow-hidden rounded-full bg-background-tertiary">
                            <div
                                className={cn(
                                    'h-full rounded-full',
                                    index === slowest ? 'bg-tag-orange-foreground' : 'bg-foreground-light',
                                )}
                                style={{ width: `${(held / longest) * 100}%` }}
                            />
                        </div>
                        <p className="text-xs text-muted-foreground">
                            {formatDateTime(new Date(arrived_at).toISOString())}
                            {hosts.some((host) => host !== place) && ` · ${hosts.join(', ')}`}
                        </p>
                    </li>
                ))}
            </ol>
            {checks.length > 0 && (
                <div className="flex flex-col gap-1.5">
                    <div className="flex flex-wrap gap-1">
                        {checks.map(({ name, result }) => (
                            <Badge key={name} variant={result === 'pass' ? 'green' : 'orange'}>
                                {name} {result === 'pass' ? 'lolos' : `tidak lolos (${result})`}
                            </Badge>
                        ))}
                    </div>
                    {isDoubted && (
                        <p className="text-xs text-muted-foreground">
                            Penerimanya tidak yakin email ini asli. Email seperti ini sering ditunda atau masuk spam.
                        </p>
                    )}
                </div>
            )}
        </div>
    );
}

/** Finds out where one email was held back. Nothing of it leaves the browser. */
export function TracePanel({ services, onClose }: { services: MailService[]; onClose: () => void }) {
    const [source, setSource] = useState('');
    const trace = useMemo(() => traceEmail(source, services), [source, services]);

    return (
        <SidePanel
            label="Lacak email"
            onClose={onClose}
            header={
                <>
                    <IconRoute className="size-4 shrink-0 text-foreground-secondary" />
                    <h2 className="truncate text-sm font-medium">Lacak email yang lambat</h2>
                </>
            }
        >
            <div className="flex min-h-0 flex-1 flex-col gap-6 overflow-y-auto p-3">
                <FormField
                    id="source"
                    label="Isi asli email"
                    hint="Di Gmail, buka emailnya, klik titik tiga, pilih “Tampilkan yang asli”, lalu salin semuanya ke sini. Isinya hanya dibaca di browser ini, tidak dikirim atau disimpan."
                    error={
                        source.trim() && !trace
                            ? 'Tidak ada catatan perjalanan di sini. Salin isi aslinya, bukan teks emailnya.'
                            : undefined
                    }
                >
                    <Textarea
                        id="source"
                        className="max-h-40 font-mono"
                        placeholder="Received: from ..."
                        spellCheck={false}
                        value={source}
                        aria-invalid={Boolean(source.trim() && !trace)}
                        onChange={(event) => setSource(event.target.value)}
                    />
                </FormField>
                {trace && <Result trace={trace} />}
            </div>
        </SidePanel>
    );
}
