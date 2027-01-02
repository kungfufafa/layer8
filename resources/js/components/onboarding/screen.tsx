import { Head, router } from '@inertiajs/react';
import { IconCheck } from '@tabler/icons-react';
import { cn } from 'cn';
import { type ReactNode, useEffect, useRef, useState } from 'react';

import { LogoMark } from '@/components/logo';
import { Button } from '@/components/ui/button';

interface ScreenProps {
    title: string;
    description: ReactNode;
    /** What the steps are about, with the number of the one that this is. */
    steps: string[];
    current: number;
    /** Left out on the last step, which ends by itself. */
    canSkip?: boolean;
    children: ReactNode;
}

/** One question at a time, without the menu, so that there is only one thing to do next. */
export function Screen({ title, description, steps, current, canSkip = true, children }: ScreenProps) {
    const heading = useRef<HTMLHeadingElement>(null);

    // Otherwise a screen reader says nothing about the step that came in place of the other...
    useEffect(() => heading.current?.focus(), [title]);

    return (
        <main className="flex min-h-svh flex-col bg-sidebar">
            <Head title={`${title} - Layer8`} />
            <header className="flex min-h-12 items-center gap-2 px-4 font-medium">
                <LogoMark className="size-6" /> Layer8
                {canSkip && (
                    <FinishButton variant="ghost" size="sm" className="ml-auto">
                        Lewati panduan
                    </FinishButton>
                )}
            </header>
            <div className="mx-auto flex w-full max-w-160 flex-1 flex-col gap-6 px-4 pt-6 pb-16 md:pt-12">
                <ol aria-label="Langkah" className="grid auto-cols-fr grid-flow-col gap-2">
                    {steps.map((step, index) => (
                        <li
                            key={step}
                            aria-current={index === current ? 'step' : undefined}
                            className={cn(
                                'flex items-center gap-1 border-t-2 pt-2 text-xs',
                                index <= current ? 'border-primary' : 'text-muted-foreground',
                                index === current && 'font-medium',
                            )}
                        >
                            {index < current && (
                                <IconCheck aria-label="Selesai" className="size-3.5 shrink-0 text-primary" />
                            )}
                            {step}
                        </li>
                    ))}
                </ol>
                <div className="flex flex-col gap-1">
                    <h1 ref={heading} tabIndex={-1} className="text-xl font-medium outline-none">
                        {title}
                    </h1>
                    <p className="text-foreground-secondary">{description}</p>
                </div>
                {children}
            </div>
        </main>
    );
}

/** What leads on, with the way back or around it on the left. */
export function ScreenActions({ children }: { children: ReactNode }) {
    return <div className="flex flex-wrap items-center justify-end gap-2">{children}</div>;
}

type FinishProps = Omit<Parameters<typeof Button>[0], 'onClick' | 'disabled'>;

/** Ends the walk for good, and opens the first page. */
export function FinishButton(props: FinishProps) {
    const [isFinishing, setIsFinishing] = useState(false);

    return (
        <Button
            {...props}
            disabled={isFinishing}
            onClick={() =>
                router.post(
                    '/onboarding',
                    {},
                    { onStart: () => setIsFinishing(true), onFinish: () => setIsFinishing(false) },
                )
            }
        />
    );
}
