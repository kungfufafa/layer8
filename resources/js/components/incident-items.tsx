import { Link } from '@inertiajs/react';
import { IconCopy, IconSparkles, IconTool } from '@tabler/icons-react';
import { toast } from 'sonner';

import { copyText } from '@/components/copy-block';
import { DropdownMenuItem } from '@/components/ui/dropdown-menu';
import { useChatPanel } from '@/hooks/use-chat-panel';
import { type Incident, summaryOf } from '@/lib/incidents';

interface Props {
    /** What is wrong, if anything is. */
    incident: Incident | null;
    /** What to ask the AI about it. */
    question: string;
    /** The form for a maintenance window, for who may plan one. */
    windowHref?: string;
}

/** What someone does first about an incident, as the top items of a menu. */
export function IncidentItems({ incident, question, windowHref }: Props) {
    const { askAbout } = useChatPanel();

    const copySummary = async (incident: Incident) => {
        if (await copyText(summaryOf(incident, window.location.origin))) {
            toast.success('Ringkasan tersalin.');
        }
    };

    return (
        <>
            {incident && (
                <DropdownMenuItem onClick={() => void copySummary(incident)}>
                    <IconCopy /> Salin ringkasan
                </DropdownMenuItem>
            )}
            <DropdownMenuItem onClick={() => askAbout(question)}>
                <IconSparkles /> Tanya AI
            </DropdownMenuItem>
            {windowHref && (
                <DropdownMenuItem render={<Link href={windowHref} />}>
                    <IconTool /> Buat pemeliharaan
                </DropdownMenuItem>
            )}
        </>
    );
}
