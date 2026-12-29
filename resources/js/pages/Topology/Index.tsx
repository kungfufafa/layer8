import { Link } from '@inertiajs/react';
import { IconDownload, IconRoute, IconSitemap } from '@tabler/icons-react';
import { ReactFlowProvider, useReactFlow } from '@xyflow/react';
import { useState } from 'react';
import { toast } from 'sonner';

import { Empty, Page, Toolbar } from '@/components/page';
import { TopologyCanvas } from '@/components/topology/canvas';
import { downloadMermaid, downloadPicture } from '@/components/topology/export';
import { FocusPicker } from '@/components/topology/focus-picker';
import { LayerPicker } from '@/components/topology/layer-picker';
import { TopologyLegend } from '@/components/topology/legend';
import { Button } from '@/components/ui/button';
import { useRole } from '@/hooks/use-role';
import { useScope } from '@/hooks/use-scope';
import { useTopology } from '@/hooks/use-topology';
import { keyOf } from '@/lib/inventory';
import type { Listing } from '@/types/inventory';
import type { TopologyItem, TopologyLayer } from '@/types/topology';

export default function Index() {
    const { scope } = useScope();
    const [hidden, setHidden] = useState<TopologyLayer[]>([]);

    return (
        <ReactFlowProvider>
            <Topology
                key={scope ? keyOf(scope) : 'everything'}
                scope={scope}
                hidden={hidden}
                onHiddenChange={setHidden}
            />
        </ReactFlowProvider>
    );
}

interface Props {
    scope: Listing | undefined;
    hidden: TopologyLayer[];
    onHiddenChange: (hidden: TopologyLayer[]) => void;
}

function Topology({ scope, hidden, onHiddenChange }: Props) {
    const { canEdit } = useRole();
    const { getNodes, getNodesBounds } = useReactFlow();
    const { drawing, hasFailed, query, focus, retry, toggle, focusOn, clearFocus } = useTopology(
        scope ? keyOf(scope) : null,
        hidden,
    );
    const subdomains = drawing?.view.subdomains ?? [];
    const isEmpty = drawing !== null && subdomains.length === 0;

    const focusOnItem = (item: TopologyItem) => {
        const subdomain = item.layer === 'dns' && subdomains.find(({ host }) => host === item.title);

        focusOn(subdomain ? { subdomain: subdomain.id } : { node: item });
    };

    const download = async (format: 'png' | 'svg' | 'mermaid') => {
        try {
            await (format === 'mermaid' ? downloadMermaid(query) : downloadPicture(format, getNodesBounds(getNodes())));
        } catch {
            toast.error('Peta gagal diunduh. Coba lagi.');
        }
    };

    return (
        <Page
            icon={IconSitemap}
            title="Topologi"
            actions={
                canEdit && (
                    <Button size="sm" nativeButton={false} render={<Link href="/paths/create" />}>
                        <IconRoute /> Tambah jalur
                    </Button>
                )
            }
            onClosePanel={focus ? clearFocus : undefined}
        >
            <Toolbar label={scope ? scope.label : 'Semua'}>
                {drawing && !isEmpty && (
                    <>
                        <div className="flex min-w-0 flex-wrap items-center gap-1 md:ml-2">
                            <FocusPicker
                                subdomains={subdomains}
                                focus={focus}
                                onFocus={(subdomain) => focusOn({ subdomain })}
                                onClear={clearFocus}
                            />
                            <LayerPicker hidden={hidden} onChange={onHiddenChange} />
                        </div>
                        <div className="flex flex-wrap items-center gap-1 md:ml-auto">
                            <TopologyLegend />
                            <Button variant="outline" size="sm" onClick={() => download('png')}>
                                <IconDownload /> PNG
                            </Button>
                            <Button variant="outline" size="sm" onClick={() => download('svg')}>
                                <IconDownload /> SVG
                            </Button>
                            <Button variant="outline" size="sm" onClick={() => download('mermaid')}>
                                <IconDownload /> Mermaid
                            </Button>
                        </div>
                    </>
                )}
            </Toolbar>
            <div className="min-h-0 flex-1 border-t border-border-light">
                {drawing && !isEmpty && (
                    <TopologyCanvas
                        view={drawing.view}
                        layout={drawing.layout}
                        onToggle={toggle}
                        onFocus={focusOnItem}
                        onClear={clearFocus}
                    />
                )}
                {isEmpty && (
                    <Empty>
                        <p>
                            {!scope
                                ? 'Belum ada subdomain.'
                                : scope.entity_type === 'client'
                                  ? 'Tidak ada subdomain untuk klien ini.'
                                  : 'Tidak ada subdomain di project ini.'}
                        </p>
                        <Link href="/subdomains" className="text-primary hover:underline">
                            Buka daftar subdomain
                        </Link>
                    </Empty>
                )}
                {!drawing && (
                    <Empty>
                        {hasFailed ? (
                            <Button variant="outline" onClick={retry}>
                                Muat ulang peta
                            </Button>
                        ) : (
                            <p>Memuat peta...</p>
                        )}
                    </Empty>
                )}
            </div>
        </Page>
    );
}
