/** A copy of `items` with the item at `from` moved to `to`; the same order if either is outside the list. */
export function move<T>(items: readonly T[], from: number, to: number): T[] {
  const copy = [...items];
  if (from === to || from < 0 || to < 0 || from >= copy.length || to >= copy.length) return copy;
  const [item] = copy.splice(from, 1);
  copy.splice(to, 0, item);
  return copy;
}

/** Every tag key in use, once, sorted. */
export function tagKeysOf(services: readonly { tags: Record<string, string> }[]): string[] {
  return [...new Set(services.flatMap((s) => Object.keys(s.tags)))].sort();
}

/** Known keys that start with what was typed (any case), not yet on this service; at most five. */
export function suggestKeys(
  known: readonly string[],
  typed: string,
  used: readonly string[],
): string[] {
  const prefix = typed.trim().toLowerCase();
  if (prefix === '') return [];
  return known.filter((k) => k.startsWith(prefix) && k !== prefix && !used.includes(k)).slice(0, 5);
}

const KEY = /^[a-z0-9][a-z0-9._/-]{0,62}$/;

/** Why a tag cannot be added, or `null`. The server checks the same rules (REQ-SVC-004). */
export function checkTag(
  key: string,
  value: string,
  existing: Record<string, string>,
): string | null {
  if (!KEY.test(key)) {
    return 'The key must be lowercase letters, digits and . _ / -, 1 to 63 characters.';
  }
  if (value.length > 256) return 'The value must be at most 256 characters.';
  if (key in existing) return 'This key is already on the service.';
  if (Object.keys(existing).length >= 50) return 'A service has at most 50 tags.';
  return null;
}
