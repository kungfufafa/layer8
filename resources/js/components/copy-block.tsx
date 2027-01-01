import { IconCheck, IconCopy } from '@tabler/icons-react';
import { useState } from 'react';
import { toast } from 'sonner';

import { Button } from '@/components/ui/button';

/** Puts a text on the clipboard, and says so when the browser doesn't allow that. */
export async function copyText(text: string) {
    try {
        await navigator.clipboard.writeText(text);

        return true;
    } catch {
        toast.error('Tidak bisa menyalin otomatis. Buka Layer8 lewat HTTPS, lalu coba lagi.');

        return false;
    }
}

/** Copies a text that someone may not be able to see whole, such as on a phone. */
export function CopyButton({ label = 'Salin', text }: { label?: string; text?: string }) {
    const [isCopied, setIsCopied] = useState(false);

    const copy = async () => {
        if (await copyText(text ?? '')) {
            setIsCopied(true);
            setTimeout(() => setIsCopied(false), 2000);
        }
    };

    return (
        <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            aria-label={isCopied ? 'Tersalin' : label}
            disabled={!text}
            onClick={copy}
        >
            {isCopied ? <IconCheck className="text-tag-green-foreground" /> : <IconCopy />}
        </Button>
    );
}

/** Text to paste somewhere else, such as a command for a terminal. */
export function CopyBlock({ label, text }: { label: string; text?: string }) {
    return (
        <div className="flex items-start gap-1 rounded-md border bg-background-secondary p-1 pl-2.5">
            <code
                aria-label={label}
                className="max-h-40 min-h-6 min-w-0 flex-1 overflow-y-auto py-1 font-mono text-xs wrap-anywhere whitespace-pre-wrap"
            >
                {text ?? 'Menyiapkan...'}
            </code>
            <CopyButton text={text} />
        </div>
    );
}
