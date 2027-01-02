import { router } from '@inertiajs/react';
import { IconSend } from '@tabler/icons-react';
import { useState } from 'react';

import { Button } from '@/components/ui/button';

interface Props {
    /** What the form holds, which is tried before it's saved. */
    input: Record<string, string | number | boolean | null | string[]>;
    disabled?: boolean;
    onSent: () => void;
    /** Why it didn't arrive is under `test`, and what is wrong with a field under its name. */
    onRefuse: (errors: Record<string, string>) => void;
}

/** Sends an example problem to what a form holds, so that a wrong address shows before it's saved. */
export function ChannelTest({ input, disabled, onSent, onRefuse }: Props) {
    const [isSending, setIsSending] = useState(false);

    return (
        <Button
            type="button"
            variant="outline"
            disabled={disabled || isSending}
            onClick={() =>
                router.post('/channel-tests', input, {
                    preserveScroll: true,
                    preserveState: true,
                    only: ['channels'],
                    onStart: () => setIsSending(true),
                    onFinish: () => setIsSending(false),
                    onSuccess: onSent,
                    onError: onRefuse,
                })
            }
        >
            <IconSend /> {isSending ? 'Mengirim...' : 'Kirim tes'}
        </Button>
    );
}

/** Tries a saved channel as it is, and says why it didn't arrive. */
export function testChannel(id: number, onRefuse: (errors: Record<string, string>) => void, onSent?: () => void) {
    router.post(
        '/channel-tests',
        { notification_channel_id: id },
        { preserveScroll: true, only: ['channels'], onError: onRefuse, onSuccess: onSent },
    );
}
