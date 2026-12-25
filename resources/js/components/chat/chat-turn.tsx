import { IconLoader2, IconRefresh } from '@tabler/icons-react';

import { ChatMarkdown } from '@/components/chat/chat-markdown';
import { ChatSteps } from '@/components/chat/chat-steps';
import { DraftList } from '@/components/chat/draft-list';
import { SuggestionList } from '@/components/evaluations/suggestion-list';
import { Bubble, BubbleContent } from '@/components/ui/bubble';
import { Button } from '@/components/ui/button';
import { Message, MessageContent } from '@/components/ui/message';
import { TraceLine, TraceTitle } from '@/components/ui/trace';
import { groupParts } from '@/lib/chat';
import { isReady } from '@/lib/proposals';
import type { Draft, Turn } from '@/types/chat';
import type { Suggestion } from '@/types/evaluations';

export function ChatQuestion({ text }: { text: string }) {
    return (
        <Message align="end">
            <MessageContent>
                <Bubble variant="secondary" align="end">
                    <BubbleContent className="text-foreground whitespace-pre-line">{text}</BubbleContent>
                </Bubble>
            </MessageContent>
        </Message>
    );
}

interface Props {
    turn: Turn;
    isAnswering: boolean;
    isSaving: boolean;
    onSave: (drafts: Draft[], suggestions: Suggestion[]) => void;
    /** Asks the same again, or `undefined` when something was said since. */
    onRetry?: () => void;
}

export function ChatAnswer({ turn, isAnswering, isSaving, onSave, onRetry }: Props) {
    const groups = groupParts(turn.parts);
    const changes = turn.suggestions.filter(({ is_done }) => !is_done);
    const newItems = turn.drafts.filter((draft) => !draft.saved && isReady(draft));
    const isCutOff = !isAnswering && (turn.failure !== undefined || !turn.is_answered);

    return (
        <Message>
            <MessageContent>
                {groups.map((group, index) =>
                    group.type === 'text' ? (
                        <Bubble key={index} variant="ghost">
                            <BubbleContent>
                                <ChatMarkdown>{group.text}</ChatMarkdown>
                            </BubbleContent>
                        </Bubble>
                    ) : (
                        <ChatSteps
                            key={index}
                            parts={group.parts}
                            isRunning={isAnswering && index === groups.length - 1}
                        />
                    ),
                )}
                {isAnswering && groups.length === 0 && (
                    <TraceLine status="running">
                        <TraceTitle>Berpikir...</TraceTitle>
                    </TraceLine>
                )}
                {turn.drafts.length > 0 && (
                    <DraftList drafts={turn.drafts} isSaving={isSaving} onSave={(drafts) => onSave(drafts, [])} />
                )}
                {turn.suggestions.length > 0 && (
                    <SuggestionList
                        suggestions={turn.suggestions}
                        isSaving={isSaving}
                        onSave={(suggestions) => onSave([], suggestions)}
                    />
                )}
                {newItems.length + changes.length > 1 && (
                    <Button
                        size="sm"
                        className="self-start"
                        disabled={isSaving}
                        onClick={() => onSave(newItems, changes)}
                    >
                        {isSaving && <IconLoader2 className="animate-spin" />}
                        {isSaving ? 'Menyimpan...' : 'Terapkan semua'}
                    </Button>
                )}
                {isCutOff && (
                    <div className="flex flex-wrap items-center gap-2 text-muted-foreground">
                        <p className="min-w-0 flex-1 basis-48 wrap-anywhere">
                            {turn.failure ?? 'Jawabannya terhenti sebelum selesai.'}
                        </p>
                        {onRetry && (
                            <Button variant="outline" size="sm" onClick={onRetry}>
                                <IconRefresh /> Coba lagi
                            </Button>
                        )}
                    </div>
                )}
            </MessageContent>
        </Message>
    );
}
