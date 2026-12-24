import { type KeyboardEvent, type PointerEvent, useState } from 'react';

import { formatResponse } from '@/lib/monitors';
import type { Period } from '@/types/monitors';

/** Rounds up to a number that is easy to read off an axis, and to halve. */
function roundUp(value: number) {
    const magnitude = 10 ** Math.floor(Math.log10(value));

    return [1, 2, 4, 6, 8, 10].map((step) => step * magnitude).find((limit) => limit >= value) ?? value;
}

const hoursAgo = (ago: number) => (ago === 0 ? 'Jam terakhir' : `${ago} jam lalu`);

/** The average response time of every hour, with gaps for when it wasn't checked or never answered. */
export function ResponseChart({ periods }: { periods: (Period | null)[] }) {
    const [active, setActive] = useState<number | null>(null);
    const last = periods.length - 1;
    const values = periods.map((period) => period?.response_ms ?? null);
    const known = values.flatMap((value, index) => (value === null ? [] : [{ value, index }]));

    if (known.length < 2) {
        return <p className="text-xs text-muted-foreground">Grafiknya muncul setelah dicek beberapa jam.</p>;
    }

    const max = roundUp(Math.max(10, ...known.map(({ value }) => value)));
    const xOf = (index: number) => (index / last) * 100;
    const yOf = (value: number) => 100 - (value / max) * 100;
    const runs = known.reduce<(typeof known)[]>((runs, point) => {
        const run = runs.at(-1);

        if (run && run.at(-1)?.index === point.index - 1) {
            run.push(point);
        } else {
            runs.push([point]);
        }

        return runs;
    }, []);
    const latest = known[known.length - 1];
    const shown = active === null ? latest : { index: active, value: values[active] };

    const follow = ({ currentTarget, clientX }: PointerEvent) => {
        const { left, width } = currentTarget.getBoundingClientRect();
        const index = Math.round(((clientX - left) / width) * last);
        setActive(Math.min(last, Math.max(0, index)));
    };

    const step = (event: KeyboardEvent) => {
        const move = { ArrowLeft: -1, ArrowRight: 1 }[event.key];

        if (move) {
            event.preventDefault();
            setActive((current) => Math.min(last, Math.max(0, (current ?? last) + move)));
        }
    };

    return (
        <div className="flex flex-col gap-1">
            <div className="flex gap-2">
                <div
                    role="img"
                    aria-label={`Waktu respons ${periods.length} jam terakhir, sekarang ${formatResponse(latest.value)}`}
                    tabIndex={0}
                    className="relative h-28 min-w-0 flex-1 rounded-xs focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
                    onPointerMove={follow}
                    onPointerLeave={() => setActive(null)}
                    onKeyDown={step}
                    onBlur={() => setActive(null)}
                >
                    {[0, 50, 100].map((top) => (
                        <span key={top} className="absolute inset-x-0 h-px bg-border" style={{ top: `${top}%` }} />
                    ))}
                    <svg
                        viewBox="0 0 100 100"
                        preserveAspectRatio="none"
                        className="absolute inset-0 size-full overflow-visible"
                    >
                        {runs.map((run) => {
                            const line = run.map(({ index, value }) => `${xOf(index)} ${yOf(value)}`).join(' L ');
                            const [start, end] = [xOf(run[0].index), xOf(run[run.length - 1].index)];

                            return (
                                <g key={run[0].index}>
                                    <path d={`M ${start} 100 L ${line} L ${end} 100 Z`} className="fill-chart-1/10" />
                                    <path
                                        d={`M ${line} L ${end} ${yOf(run[run.length - 1].value)}`}
                                        className="fill-none stroke-chart-1 stroke-2"
                                        strokeLinecap="round"
                                        strokeLinejoin="round"
                                        vectorEffect="non-scaling-stroke"
                                    />
                                </g>
                            );
                        })}
                    </svg>
                    {active !== null && (
                        <span
                            className="absolute inset-y-0 w-px bg-border-strong"
                            style={{ left: `${xOf(active)}%` }}
                        />
                    )}
                    {shown.value !== null && (
                        <span
                            className="absolute size-2 -translate-1/2 rounded-full bg-chart-1 ring-2 ring-background"
                            style={{ left: `${xOf(shown.index)}%`, top: `${yOf(shown.value)}%` }}
                        />
                    )}
                    {active !== null && (
                        <span
                            className="pointer-events-none absolute bottom-full mb-1 flex flex-col rounded-lg bg-overlay px-1.5 py-1 text-xs whitespace-nowrap text-white backdrop-blur-lg"
                            style={{ left: `${xOf(active)}%`, transform: `translateX(-${xOf(active)}%)` }}
                        >
                            <span className="font-medium">
                                {shown.value === null ? 'Tidak ada jawaban' : formatResponse(shown.value)}
                            </span>
                            <span className="opacity-70">{hoursAgo(last - active)}</span>
                        </span>
                    )}
                </div>
                <div
                    aria-hidden
                    className="flex w-14 shrink-0 flex-col justify-between text-xs text-muted-foreground tabular-nums"
                >
                    {[max, max / 2, 0].map((value) => (
                        <span key={value} className="h-0 leading-0">
                            {formatResponse(value)}
                        </span>
                    ))}
                </div>
            </div>
            <div aria-hidden className="mr-16 flex justify-between text-xs text-muted-foreground">
                <span>{last} jam lalu</span>
                <span>Sekarang</span>
            </div>
            <table className="sr-only">
                <caption>Waktu respons per jam</caption>
                <tbody>
                    {periods.map((period, index) => (
                        <tr key={index}>
                            <th scope="row">{hoursAgo(last - index)}</th>
                            <td>{period?.response_ms == null ? '-' : formatResponse(period.response_ms)}</td>
                        </tr>
                    ))}
                </tbody>
            </table>
        </div>
    );
}
