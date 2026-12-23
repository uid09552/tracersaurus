import type { FieldProblem } from '../../api/api';

/** Labels typed as text: separated by commas or spaces. Case is kept; the server checks the rule. */
export function parseLabels(text: string): string[] {
  return text.split(/[,\s]+/).filter((label) => label.length > 0);
}

/** First message per form field. `/labels/2` belongs to `labels`; a problem without a field is for the form. */
export function fieldErrors(problems: FieldProblem[]): Record<string, string> {
  const out: Record<string, string> = {};
  for (const { pointer, message } of problems) {
    const field = pointer.split('/')[1] || 'form';
    out[field] ??= message;
  }
  return out;
}

export type SortKey = 'name' | '-name' | 'createdAt' | '-createdAt';

export interface Filters {
  q: string;
  labels: string[];
  sort: SortKey;
  /** Show the archived projects instead of the active ones. */
  archived: boolean;
}

/** Router query params for the filters; `null` removes a parameter. */
export function queryFor(filters: Filters): {
  q: string | null;
  label: string[] | null;
  sort: string | null;
  archived: string | null;
} {
  return {
    q: filters.q || null,
    label: filters.labels.length > 0 ? filters.labels : null,
    sort: filters.sort === 'name' ? null : filters.sort,
    archived: filters.archived ? 'true' : null,
  };
}

const SORTS: SortKey[] = ['name', '-name', 'createdAt', '-createdAt'];

/** Works with `URLSearchParams` and Angular's `ParamMap`. An unknown sort falls back to `name`. */
export function readQuery(params: {
  get(name: string): string | null;
  getAll(name: string): string[];
}): Filters {
  const sort = SORTS.find((s) => s === params.get('sort')) ?? 'name';
  return {
    q: params.get('q') ?? '',
    labels: params.getAll('label'),
    sort,
    archived: params.get('archived') === 'true',
  };
}

/** The sort after a click on a column: the same column flips direction, a new one starts ascending. */
export function nextSort(current: SortKey, column: 'name' | 'createdAt'): SortKey {
  return current === column ? (`-${column}` as SortKey) : column;
}

/** `aria-sort` of a column header. */
export function ariaSort(
  current: SortKey,
  column: 'name' | 'createdAt',
): 'ascending' | 'descending' | 'none' {
  if (current === column) return 'ascending';
  return current === `-${column}` ? 'descending' : 'none';
}
