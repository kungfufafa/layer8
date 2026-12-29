import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vite-plus/test';

import { isHttpUrl, OperationalLinks } from '@/components/inventory/operational-links';

describe('isHttpUrl', () => {
    it('accepts http and https links and rejects unsafe schemes', () => {
        expect(isHttpUrl('https://wiki.example.com/runbook')).toBe(true);
        expect(isHttpUrl('http://wiki.internal/ops')).toBe(true);
        expect(isHttpUrl('javascript:alert(1)')).toBe(false);
        expect(isHttpUrl('ftp://files.example.com')).toBe(false);
        expect(isHttpUrl(null)).toBe(false);
        expect(isHttpUrl('')).toBe(false);
    });
});

describe('OperationalLinks', () => {
    it('renders Runbook and Insiden links for valid http/https URLs', () => {
        render(
            <OperationalLinks
                runbookUrl="https://wiki.example.com/runbook"
                incidentUrl="https://insiden.example.com/42"
                compact
            />,
        );

        const runbook = screen.getByRole('link', { name: /Runbook/i });
        const incident = screen.getByRole('link', { name: /Insiden/i });
        expect(runbook.getAttribute('href')).toBe('https://wiki.example.com/runbook');
        expect(runbook.getAttribute('target')).toBe('_blank');
        expect(incident.getAttribute('href')).toBe('https://insiden.example.com/42');
    });

    it('renders nothing for empty or non-http URLs', () => {
        const { container } = render(<OperationalLinks runbookUrl="javascript:alert(1)" incidentUrl={null} />);
        expect(container.innerHTML).toBe('');
    });
});
