import { createContext, useContext } from 'react';

export const ChatPanelContext = createContext({
    isChatting: false,
    setIsChatting: (_isChatting: boolean) => {},
    /** A question to go on writing, which is a new object each time, so that the same one can be asked again. */
    draft: null as { text: string } | null,
    /** Opens the chat with a question in the message box. Sending it stays up to the person. */
    askAbout: (_text: string) => {},
});

export function useChatPanel() {
    return useContext(ChatPanelContext);
}
