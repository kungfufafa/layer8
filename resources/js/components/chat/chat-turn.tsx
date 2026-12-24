import { Link } from '@inertiajs/react';
import { IconArrowRight, IconRefresh } from '@tabler/icons-react';

import { ChatMarkdown } from '@/components/chat/chat-markdown';
import { ChatSteps } from '@/components/chat/chat-steps';
import { SuggestionList } from '@/components/evaluations/suggestion-list';
import { SuggestionValue } from '@/components/evaluations/suggestion-value';
import { Bubble, BubbleContent } from '@/components/ui/bubble';
import { Button } from '@/components/ui/button';
import { Message, MessageContent } from '@/components/ui/message';
import { TraceLine, TraceTitle } from '@/components/ui/trace';
import { groupParts, hrefOfDraft } from '@/lib/chat';
import { labelOfField } from '@/lib/differences';
import { entities } from '@/lib/entities';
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
    isApplying: boolean;
    onApply: (suggestions: Suggestion[]) => void;
    /** Asks the same again, or `undefined` when something was said since. */
    onRetry?: () => void;
}

export function ChatAnswer({ turn, isAnswering, isApplying, onApply, onRetry }: Props) {
    const groups = groupParts(turn.parts);
    const open = turn.suggestions.filter(({ is_done }) => !is_done);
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
                {turn.suggestions.length > 0 && (
                    <div className="flex flex-col gap-2">
                        <SuggestionList suggestions={turn.suggestions} isApplying={isApplying} onApply={onApply} />
                        {open.length > 1 && (
                            <Button
                                size="sm"
                                className="self-start"
                                disabled={isApplying}
                                onClick={() => onApply(open)}
                            >
                                Terapkan semua
                            </Button>
                        )}
                    </div>
                )}
                {turn.drafts.map((draft, index) => (
                    <DraftCard key={index} draft={draft} />
                ))}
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

/** A new item, which is only added once someone has checked the form and saved it. */
function DraftCard({ draft }: { draft: Draft }) {
    const { entity_type, values } = draft;
    const { label, icon: Icon } = entities[entity_type];

    return (
        <section aria-label={`${label} baru`} className="rounded-md border bg-background">
            <h3 className="flex items-center gap-1.5 border-b px-2.5 py-2 font-medium">
                <Icon className="size-4 text-foreground-secondary" /> {label} baru
            </h3>
            <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1.5 px-2.5 py-2">
                {values.map(({ field, value }, index) => (
                    <div key={index} className="contents">
                        <dt className="text-muted-foreground">{labelOfField(entity_type, field)}</dt>
                        <dd className="min-w-0">
                            <SuggestionValue field={field} type={entity_type} value={value} />
                        </dd>
                    </div>
                ))}
            </dl>
            <div className="border-t px-2.5 py-2">
                <Button size="sm" variant="outline" render={<Link href={hrefOfDraft(draft)} />} nativeButton={false}>
                    Buka formulirnya <IconArrowRight />
                </Button>
            </div>
        </section>
    );
}
