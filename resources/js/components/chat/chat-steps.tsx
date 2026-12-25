import { IconAlertTriangle, IconBulb, IconPencil, IconSearch, IconWorldSearch } from '@tabler/icons-react';
import { useState } from 'react';

import {
    Trace,
    TraceCollapsible,
    TraceCollapsibleContent,
    TraceCollapsibleTrigger,
    TraceIcon,
    TraceLine,
    TraceTitle,
} from '@/components/ui/trace';
import { useDirectory } from '@/hooks/use-directory';
import { readKey } from '@/lib/chat';
import { entities } from '@/lib/entities';
import type { StepPart, ThoughtPart } from '@/types/chat';
import type { EntityType } from '@/types/inventory';

/** The tools that ask the source itself, instead of what is recorded. */
const liveTools = ['look_up_registrations', 'look_up_dns', 'visit_websites', 'read_accounts_and_servers'];

interface Props {
    parts: (StepPart | ThoughtPart)[];
    isRunning: boolean;
}

/** What the AI thinks and looks up on the way to its answer, open for as long as it's busy with that. */
export function ChatSteps({ parts, isRunning }: Props) {
    const [isOpen, setIsOpen] = useState<boolean | null>(null);
    const labelOf = useStepLabels();
    const steps = parts.filter(({ type }) => type === 'step').length;
    const title = steps > 0 ? `${steps} langkah` : 'Cara berpikirnya';

    return (
        <TraceCollapsible open={isOpen ?? isRunning} onOpenChange={(next) => setIsOpen(next)}>
            <TraceCollapsibleTrigger>
                <TraceLine status={isRunning ? 'running' : undefined}>
                    <TraceTitle>{isRunning ? 'Mencari tahu...' : title}</TraceTitle>
                </TraceLine>
            </TraceCollapsibleTrigger>
            <TraceCollapsibleContent>
                <Trace>
                    {parts.map((part, index) =>
                        part.type === 'thought' ? (
                            <Thought key={index} text={part.text} />
                        ) : (
                            <TraceLine
                                key={index}
                                status={
                                    part.is_failed
                                        ? 'error'
                                        : isRunning && index === parts.length - 1
                                          ? 'running'
                                          : undefined
                                }
                            >
                                <TraceIcon>
                                    {part.is_failed ? (
                                        <IconAlertTriangle />
                                    ) : part.name.startsWith('propose_') ? (
                                        <IconPencil />
                                    ) : liveTools.includes(part.name) ? (
                                        <IconWorldSearch />
                                    ) : (
                                        <IconSearch />
                                    )}
                                </TraceIcon>
                                <TraceTitle title={labelOf(part)}>{labelOf(part)}</TraceTitle>
                            </TraceLine>
                        ),
                    )}
                </Trace>
            </TraceCollapsibleContent>
        </TraceCollapsible>
    );
}

function Thought({ text }: { text: string }) {
    return (
        <div className="flex gap-2 text-muted-foreground">
            <TraceIcon className="mt-0.5">
                <IconBulb />
            </TraceIcon>
            <p className="min-w-0 wrap-anywhere whitespace-pre-line">{text.trim()}</p>
        </div>
    );
}

/** Says what a step looks at, with the names of the items instead of their keys. */
function useStepLabels() {
    const { find } = useDirectory();

    const nameOf = (text: string) => {
        const key = readKey(text);

        return (key && find(key)?.label) ?? text;
    };

    return ({ name, arguments: given }: StepPart) => {
        const type = entities[given.item_type as EntityType]?.label;
        const types = given.item_types?.map((name) => entities[name as EntityType]?.label ?? name).join(', ');
        const text = given.text ? `“${given.text}”` : '';

        switch (name) {
            case 'get_current_page':
                return 'Melihat halaman yang sedang dibuka';
            case 'get_overview':
                return 'Melihat ringkasan inventaris';
            case 'find_items':
                return text
                    ? `Mencari ${text}${type ? ` di ${type}` : ''}`
                    : `Melihat daftar ${type ?? 'seluruh inventaris'}`;
            case 'look_at_items':
                return `Melihat ${given.keys?.map(nameOf).join(', ') ?? 'rinciannya'}`;
            case 'list_hosts':
                return `Menelusuri jalur ${text || 'semua subdomain'}`;
            case 'list_problems':
                return 'Memeriksa daftar masalah';
            case 'review_dns':
                return `Memeriksa isi DNS ${given.domains?.join(', ') ?? ''}`;
            case 'list_costs':
                return 'Melihat biaya dan masa berlaku';
            case 'list_monitors':
                return 'Mengecek yang nyala dan mati';
            case 'list_backups':
                return 'Mengecek backup';
            case 'list_changes':
                return given.item ? `Melihat riwayat ${nameOf(given.item)}` : 'Melihat riwayat perubahan';
            case 'look_up_registrations':
                return `Menanya registry soal ${given.names?.join(', ') || 'semua domain'}`;
            case 'look_up_dns':
                return `Mengecek DNS ${given.names?.join(', ') ?? ''}`;
            case 'visit_websites':
                return `Membuka ${given.hosts?.join(', ') ?? 'situsnya'}`;
            case 'read_accounts_and_servers':
                return 'Membaca ulang akun provider dan server';
            case 'list_fields':
                return `Melihat isian ${types ?? type ?? ''}`;
            case 'propose_changes':
                return 'Menyiapkan usulan perubahan';
            case 'propose_item':
                return `Menyiapkan ${type ?? 'data'} baru`;
            default:
                return name;
        }
    };
}
