import type { Rect } from '@xyflow/react';

import { fetchTopology } from '@/lib/topology';

const margin = 32;

const isPartOfPicture = (element: HTMLElement) => element.dataset?.export !== 'skip';

/** Saves everything that is drawn on the map, also what is outside the window. */
export async function downloadPicture(format: 'png' | 'svg', { x, y, width, height }: Rect) {
    const map = document.querySelector<HTMLElement>('.react-flow__viewport');

    if (!map) {
        return;
    }

    const { toPng, toSvg } = await import('html-to-image');
    const size = { width: Math.ceil(width) + margin * 2, height: Math.ceil(height) + margin * 2 };
    const picture = await (format === 'png' ? toPng : toSvg)(map, {
        ...size,
        backgroundColor: getComputedStyle(document.body).backgroundColor,
        filter: isPartOfPicture,
        pixelRatio: 2,
        preferredFontFormat: 'woff2',
        style: {
            width: `${size.width}px`,
            height: `${size.height}px`,
            transform: `translate(${margin - x}px, ${margin - y}px)`,
        },
    });

    save(picture, format);
}

export async function downloadMermaid(query: string) {
    const response = await fetchTopology(`mermaid?${query}`);

    save(`data:text/plain;charset=utf-8,${encodeURIComponent(await response.text())}`, 'mmd');
}

function save(address: string, extension: string) {
    const link = document.createElement('a');
    link.download = `topologi.${extension}`;
    link.href = address;
    link.click();
}
