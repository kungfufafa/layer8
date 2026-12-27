import { useEffect, useState } from 'react';

/**
 * The current time, which moves on every so often. A page that the server just answered passes the time of that
 * answer, so that what it says right after a click doesn't wait for the next tick.
 */
export function useNow(interval = 15_000, answeredAt?: string) {
    const [now, setNow] = useState(() => Date.now());

    useEffect(() => {
        const timer = setInterval(() => setNow(Date.now()), interval);

        return () => clearInterval(timer);
    }, [interval]);

    return answeredAt ? Math.max(now, Date.parse(answeredAt)) : now;
}
