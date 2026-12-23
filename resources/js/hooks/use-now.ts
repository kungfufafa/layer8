import { useEffect, useState } from 'react';

/** The current time, which moves on every so often. */
export function useNow(interval = 15_000) {
    const [now, setNow] = useState(() => Date.now());

    useEffect(() => {
        const timer = setInterval(() => setNow(Date.now()), interval);

        return () => clearInterval(timer);
    }, [interval]);

    return now;
}
