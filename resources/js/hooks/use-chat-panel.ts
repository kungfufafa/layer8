import { createContext, useContext } from 'react';

export const ChatPanelContext = createContext({
    isChatting: false,
    setIsChatting: (_isChatting: boolean) => {},
});

export function useChatPanel() {
    return useContext(ChatPanelContext);
}
