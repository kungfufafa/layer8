import { Link } from '@inertiajs/react';
import Markdown, { type Components, defaultUrlTransform } from 'react-markdown';
import remarkGfm from 'remark-gfm';

import { EntityChip } from '@/components/inventory/entity-chip';
import { useDirectory } from '@/hooks/use-directory';
import { readKey } from '@/lib/chat';

const plugins = [remarkGfm];
const components: Components = {
    a: ({ href = '', children }) => <ChatLink href={href}>{children}</ChatLink>,
    // An address of a picture could tell someone else what was said...
    img: ({ alt }) => alt,
    table: ({ children }) => (
        <div className="overflow-x-auto rounded-md border">
            <table className="w-full text-left [&_td]:border-t [&_td]:px-2 [&_td]:py-1.5 [&_td]:align-top [&_th]:px-2 [&_th]:py-1.5 [&_th]:font-medium [&_th]:text-muted-foreground">
                {children}
            </table>
        </div>
    ),
};

function ChatLink({ href, children }: { href: string; children?: React.ReactNode }) {
    const { find } = useDirectory();
    const key = readKey(href);

    if (key) {
        return find(key) ? <EntityChip entity={key} className="max-w-full align-middle" /> : children;
    }

    const className = 'text-primary underline-offset-2 hover:underline';

    if (href.startsWith('/')) {
        return (
            <Link href={href} className={className}>
                {children}
            </Link>
        );
    }

    return href ? (
        <a href={href} target="_blank" rel="noreferrer" className={className}>
            {children}
        </a>
    ) : (
        children
    );
}

/** What the AI said, with its lists, tables, and links to items. */
export function ChatMarkdown({ children }: { children: string }) {
    return (
        <div className="flex flex-col gap-2.5 [&_code]:rounded-sm [&_code]:bg-muted [&_code]:px-1 [&_code]:py-0.5 [&_code]:font-mono [&_code]:text-xs [&_h1]:font-semibold [&_h2]:font-semibold [&_h3]:font-medium [&_li]:mt-1 [&_ol]:list-decimal [&_ol]:pl-5 [&_pre]:overflow-x-auto [&_pre]:rounded-md [&_pre]:border [&_pre]:bg-muted [&_pre]:p-2.5 [&_pre_code]:bg-transparent [&_pre_code]:p-0 [&_strong]:font-medium [&_ul]:list-disc [&_ul]:pl-5">
            <Markdown
                remarkPlugins={plugins}
                components={components}
                urlTransform={(url) => (readKey(url) ? url : defaultUrlTransform(url))}
            >
                {children}
            </Markdown>
        </div>
    );
}
