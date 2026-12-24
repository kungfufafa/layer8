import { createContext, useContext } from 'react';

export const SearchContext = createContext({
    isSearching: false,
    setIsSearching: (_isSearching: boolean) => {},
});

export function useSearch() {
    return useContext(SearchContext);
}
