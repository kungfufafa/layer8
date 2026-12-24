import { cn } from 'cn';
import { type PointerEvent, useState } from 'react';

import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip';
import { formatUptime, uptimeOf } from '@/lib/monitors';
import type { Period } from '@/types/monitors';

function describe(period: Period | null) {
    if (!period) {
        return 'Tidak dicek';
    }

    return period.failures > 0 ? `Gagal ${period.failures} dari ${period.checks} kali cek` : 'Tidak ada gangguan';
}

function Bar({ period, isActive }: { period: Period | null; isActive: boolean }) {
    const failing = period ? period.failures / period.checks : 0;

    return (
        <span className={cn('flex h-full min-w-0 flex-1 flex-col justify-end gap-px', isActive && 'opacity-60')}>
            {/* Never shorter than this, or a single failure couldn't be seen. */}
            {failing > 0 && (
                <span
                    className="min-h-1/3 shrink-0 rounded-[1.5px] bg-chart-down"
                    style={{ height: `${failing * 100}%` }}
                />
            )}
            {period && failing < 1 && <span className="min-h-0 flex-1 rounded-[1.5px] bg-chart-up" />}
            {!period && <span className="h-1/4 rounded-[1.5px] bg-border-strong" />}
        </span>
    );
}

interface Props {
    /** From the oldest to the latest. */
    periods: (Period | null)[];
    unit: 'jam' | 'hari';
    className?: string;
}

/** How each hour or day went, with what failed in red at the top. */
export function UptimeBars({ periods, unit, className }: Props) {
    const [active, setActive] = useState<number | null>(null);
    const uptime = uptimeOf(periods);
    const ago = active === null ? 0 : periods.length - 1 - active;

    const follow = ({ currentTarget, clientX }: PointerEvent) => {
        const { left, width } = currentTarget.getBoundingClientRect();
        const index = Math.floor(((clientX - left) / width) * periods.length);
        setActive(Math.min(periods.length - 1, Math.max(0, index)));
    };

    return (
        <Tooltip trackCursorAxis="x">
            <TooltipTrigger
                render={
                    <div
                        role="img"
                        aria-label={
                            uptime === null
                                ? `Belum dicek ${periods.length} ${unit} terakhir`
                                : `${formatUptime(uptime)} nyala, ${periods.length} ${unit} terakhir`
                        }
                    />
                }
                className={cn('flex h-5 gap-0.5', className)}
                onPointerMove={follow}
                onPointerLeave={() => setActive(null)}
            >
                {periods.map((period, index) => (
                    <Bar key={index} period={period} isActive={index === active} />
                ))}
            </TooltipTrigger>
            <TooltipContent className="flex-col items-start gap-0">
                <span className="font-medium">{active !== null && describe(periods[active])}</span>
                <span className="opacity-70">{ago === 0 ? `${unit} terakhir` : `${ago} ${unit} lalu`}</span>
            </TooltipContent>
        </Tooltip>
    );
}
