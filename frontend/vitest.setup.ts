import { vi } from 'vitest';

// Stub localStorage for environments where jsdom does not provide it
// (e.g., without `--localstorage-file`). Mirrors Map semantics so localStorage
// setItem/getItem/removeItem/clear all work for tests that rely on it.
const localStorageMock = (() => {
  const store = new Map<string, string>();
  return {
    getItem: (key: string): string | null => store.get(key) ?? null,
    setItem: (key: string, value: string) => {
      store.set(key, value);
    },
    removeItem: (key: string) => {
      store.delete(key);
    },
    clear: () => {
      store.clear();
    },
    length: store.size,
    key: (index: number): string | null => {
      const keys = Array.from(store.keys());
      return keys[index] ?? null;
    },
  } as Storage;
})();

vi.stubGlobal('localStorage', localStorageMock);
