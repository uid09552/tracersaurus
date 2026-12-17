/** Reading a whole list page by page, for pickers and tables that need every row. */

/** The most rows a picker or a drop-down reads (1000 services per project and some headroom). */
export const PICKER_MAX = 2000;

export interface PageOf<T> {
  items: T[];
  nextCursor?: string;
}

export interface All<T> {
  items: T[];
  /** More rows exist than were read. */
  cut: boolean;
}

/**
 * Follows the cursor until the list ends or `max` rows are read, so a list of
 * 1000 entries is not silently cut at the API's page size (200).
 */
export async function readAll<T>(
  fetchPage: (cursor?: string) => Promise<PageOf<T>>,
  max: number,
): Promise<All<T>> {
  const items: T[] = [];
  let cursor: string | undefined;
  do {
    const page = await fetchPage(cursor);
    items.push(...page.items);
    cursor = page.nextCursor;
    if (items.length >= max) {
      return { items: items.slice(0, max), cut: items.length > max || Boolean(cursor) };
    }
  } while (cursor);
  return { items, cut: false };
}
