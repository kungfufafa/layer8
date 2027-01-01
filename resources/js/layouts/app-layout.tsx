import { lazy, type ReactNode, Suspense, useEffect, useMemo, useState } from 'react';

import { AppSidebar } from '@/components/app-sidebar';
import { SidebarInset, SidebarProvider } from '@/components/ui/sidebar';
import { ChatPanelContext } from '@/hooks/use-chat-panel';
import { SearchContext } from '@/hooks/use-search';
import { isChatShortcut } from '@/lib/shortcuts';

const ChatPanel = lazy(() => import('@/components/chat/chat-panel'));

export function AppLayout({ children }: { children: ReactNode }) {
    const [isSearching, setIsSearching] = useState(false);
    const [isChatting, setIsChatting] = useState(false);
    const [hasChatted, setHasChatted] = useState(false);
    const [draft, setDraft] = useState<{ text: string } | null>(null);
    const search = useMemo(() => ({ isSearching, setIsSearching }), [isSearching]);
    const chat = useMemo(
        () => ({
            isChatting,
            setIsChatting,
            draft,
            askAbout: (text: string) => {
                setDraft({ text });
                setIsChatting(true);
            },
        }),
        [isChatting, draft],
    );

    if (isChatting && !hasChatted) {
        setHasChatted(true);
    }

    useEffect(() => {
        const onKeyDown = (event: KeyboardEvent) => {
            if (event.key.toLowerCase() === 'k' && (event.metaKey || event.ctrlKey)) {
                event.preventDefault();
                setIsSearching((current) => !current);
            } else if (isChatShortcut(event)) {
                event.preventDefault();
                setIsChatting((current) => !current);
            }
        };

        document.addEventListener('keydown', onKeyDown);

        return () => document.removeEventListener('keydown', onKeyDown);
    }, []);

    return (
        <SearchContext value={search}>
            <ChatPanelContext value={chat}>
                <SidebarProvider>
                    <AppSidebar />
                    <SidebarInset className="h-svh min-w-0 bg-sidebar pr-3 pb-3 max-md:pl-3">{children}</SidebarInset>
                    {/* It stays mounted, so that an answer goes on while the chat is closed. */}
                    {hasChatted && (
                        <Suspense>
                            <ChatPanel isOpen={isChatting} onClose={() => setIsChatting(false)} />
                        </Suspense>
                    )}
                </SidebarProvider>
            </ChatPanelContext>
        </SearchContext>
    );
}
