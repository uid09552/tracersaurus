/**
 * Node 25 and later define their own `localStorage`, which is unusable without
 * `--localstorage-file` and hides the one jsdom brings. Tests then crash on
 * `localStorage.clear()`. Put a plain in-memory Storage in its place.
 */
if (typeof (globalThis as { localStorage?: Storage }).localStorage?.clear !== 'function') {
  const data = new Map<string, string>();
  const storage: Storage = {
    get length() {
      return data.size;
    },
    clear: () => data.clear(),
    getItem: (key) => data.get(key) ?? null,
    key: (index) => [...data.keys()][index] ?? null,
    removeItem: (key) => void data.delete(key),
    setItem: (key, value) => void data.set(key, String(value)),
  };
  Object.defineProperty(globalThis, 'localStorage', { value: storage, configurable: true });
}
