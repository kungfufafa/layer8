import { IconEye, IconEyeOff } from '@tabler/icons-react';
import { type ComponentProps, useState } from 'react';

import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';

/** An input for a secret, which can be shown to check what was typed or pasted. */
export function PasswordInput(props: Omit<ComponentProps<typeof Input>, 'type'>) {
    const [isShown, setIsShown] = useState(false);

    return (
        <div className="relative">
            <Input {...props} type={isShown ? 'text' : 'password'} className="pr-8" />
            <Button
                variant="ghost"
                size="icon-sm"
                className="absolute top-1 right-1 text-muted-foreground"
                aria-label={isShown ? 'Sembunyikan' : 'Tampilkan'}
                aria-controls={props.id}
                onClick={() => setIsShown(!isShown)}
            >
                {isShown ? <IconEyeOff /> : <IconEye />}
            </Button>
        </div>
    );
}
