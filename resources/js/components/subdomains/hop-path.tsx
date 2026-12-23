import { IconBox } from '@/components/icon-box';
import { hopKinds } from '@/components/subdomains/meta';
import type { Hop } from '@/types/subdomain';

export function HopPath({ hops }: { hops: Hop[] }) {
    return (
        <ol className="flex flex-col">
            {hops.map((hop, index) => (
                <li key={`${hop.kind}-${hop.name}`} className="group relative flex gap-2 pb-4 last:pb-0">
                    <span className="absolute top-7 bottom-1 left-3 w-px bg-border-strong group-last:hidden" />
                    <IconBox icon={hopKinds[hop.kind].icon} />
                    <div className="min-w-0 flex-1">
                        <div className="flex h-6 items-center gap-2">
                            <span className="truncate font-medium">{hop.name}</span>
                            <span className="ml-auto shrink-0 text-xs text-foreground-light">
                                {index + 1} · {hopKinds[hop.kind].label}
                            </span>
                        </div>
                        <p className="truncate font-mono text-xs text-muted-foreground">{hop.detail}</p>
                    </div>
                </li>
            ))}
        </ol>
    );
}
