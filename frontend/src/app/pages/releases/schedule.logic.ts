export type SortKey =
  | 'date'
  | '-date'
  | 'serviceName'
  | '-serviceName'
  | 'projectName'
  | '-projectName'
  | 'stage'
  | '-stage'
  | 'version'
  | '-version';
export type Column = 'date' | 'serviceName' | 'projectName' | 'stage' | 'version';
export type StateFilter = '' | 'notPlanned' | 'planned' | 'released' | 'skipped';
export type LateFilter = '' | 'true' | 'false';

export interface Filters {
  from: string;
  to: string;
  q: string;
  state: StateFilter;
  late: LateFilter;
  includeArchived: boolean;
  sort: SortKey;
}

const DAY = 86_400_000;
const DATE = /^\d{4}-\d{2}-\d{2}$/;
const SORTS: SortKey[] = [
  'date',
  '-date',
  'serviceName',
  '-serviceName',
  'projectName',
  '-projectName',
  'stage',
  '-stage',
  'version',
  '-version',
];
const STATES: StateFilter[] = ['notPlanned', 'planned', 'released', 'skipped'];

const utcDay = (time: number) => new Date(time).toISOString().slice(0, 10);
const isDate = (text: string | null): text is string =>
  text !== null && DATE.test(text) && !Number.isNaN(Date.parse(`${text}T00:00:00Z`));

/** The range shown when nothing is chosen: 30 days back to 60 days ahead (UTC days). */
export function defaultRange(now: Date): { from: string; to: string } {
  const today = Date.parse(`${utcDay(now.getTime())}T00:00:00Z`);
  return { from: utcDay(today - 30 * DAY), to: utcDay(today + 60 * DAY) };
}

type Params = { get(name: string): string | null };

/** Works with `URLSearchParams` and Angular's `ParamMap`. Values the API would refuse fall back to the default. */
export function readQuery(params: Params, now: Date): Filters {
  const range = defaultRange(now);
  const from = params.get('from');
  const to = params.get('to');
  const state = STATES.find((s) => s === params.get('state')) ?? '';
  const late = params.get('late');
  return {
    from: isDate(from) ? from : range.from,
    to: isDate(to) ? to : range.to,
    q: params.get('q') ?? '',
    state,
    late: late === 'true' || late === 'false' ? late : '',
    includeArchived: params.get('includeArchived') === 'true',
    sort: SORTS.find((s) => s === params.get('sort')) ?? 'date',
  };
}

/** Router query params; `null` removes a parameter, so the URL carries only what differs from the default. */
export function queryFor(filters: Filters, now: Date) {
  const range = defaultRange(now);
  return {
    from: filters.from === range.from ? null : filters.from,
    to: filters.to === range.to ? null : filters.to,
    q: filters.q || null,
    state: filters.state || null,
    late: filters.late || null,
    includeArchived: filters.includeArchived ? 'true' : null,
    sort: filters.sort === 'date' ? null : filters.sort,
  };
}

/** The sort after a click on a column: the same column flips direction, a new one starts ascending. */
export function nextSort(current: SortKey, column: Column): SortKey {
  return current === column ? (`-${column}` as SortKey) : column;
}

export function ariaSort(current: SortKey, column: Column): 'ascending' | 'descending' | 'none' {
  if (current === column) return 'ascending';
  return current === `-${column}` ? 'descending' : 'none';
}

/** Why the range cannot be sent, or `null`. The API refuses the same ranges with 422. */
export function checkRange(from: string, to: string): string | null {
  if (!isDate(from) || !isDate(to)) return 'Pick both dates.';
  const days = (Date.parse(`${to}T00:00:00Z`) - Date.parse(`${from}T00:00:00Z`)) / DAY;
  if (days < 0) return 'The end date is before the start date.';
  if (days + 1 > 400) return 'The range is at most 400 days.';
  return null;
}
