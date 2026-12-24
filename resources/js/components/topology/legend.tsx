import { IconAlertTriangle, IconInfoCircle } from '@tabler/icons-react';

import { icons, TopologyIcon } from '@/components/topology/icons';
import { Button } from '@/components/ui/button';
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover';

const lines = [
    {
        label: 'Jalur request, atau aplikasi yang memanggil aplikasi lain',
        color: 'var(--muted-foreground)',
        isDashed: false,
    },
    {
        label: 'Memakai data atau layanan, replikasi, atau rute yang belum diketahui',
        color: 'var(--muted-foreground)',
        isDashed: true,
    },
    { label: 'Ada masalah', color: 'var(--destructive)', isDashed: false },
    { label: 'Jalur yang sedang difokuskan', color: 'var(--primary)', isDashed: false },
];

export function TopologyLegend() {
    return (
        <Popover>
            <PopoverTrigger render={<Button variant="outline" size="sm" />}>
                <IconInfoCircle /> Legenda
            </PopoverTrigger>
            <PopoverContent align="end" className="max-h-(--available-height) w-80 max-w-[90vw] overflow-y-auto p-3">
                <ul className="flex flex-col gap-1.5">
                    {lines.map(({ label, color, isDashed }) => (
                        <li key={label} className="flex items-center gap-2">
                            <svg aria-hidden viewBox="0 0 28 8" className="w-7 shrink-0">
                                <path
                                    d={isDashed ? 'M0 4H28' : 'M0 4H22'}
                                    stroke={color}
                                    strokeWidth="1.5"
                                    strokeDasharray={isDashed ? '4 3' : undefined}
                                />
                                {!isDashed && <path d="M21 0.5L28 4L21 7.5Z" fill={color} />}
                            </svg>
                            {label}
                        </li>
                    ))}
                    <li className="flex items-center gap-2">
                        <span className="flex w-7 shrink-0 justify-center">
                            <IconAlertTriangle className="size-3.5 text-tag-red-foreground" />
                        </span>
                        Punya masalah, lihat di menu Masalah
                    </li>
                </ul>
                <ul className="grid grid-cols-2 gap-x-3 gap-y-1.5 border-t pt-2">
                    {Object.entries(icons).map(([name, { label }]) => (
                        <li key={name} className="flex min-w-0 items-center gap-2">
                            <TopologyIcon name={name} className="size-4 shrink-0 text-foreground-secondary" />
                            <span className="truncate" title={label}>
                                {label}
                            </span>
                        </li>
                    ))}
                </ul>
            </PopoverContent>
        </Popover>
    );
}
