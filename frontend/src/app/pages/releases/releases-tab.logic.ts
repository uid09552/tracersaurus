import type { ReleaseCounts, ReleaseStatus } from '../../api/generated/types.gen';
import type { ReleaseQuery, ReleaseSort } from '../../api/releases-api';
import { isDate } from '../versions/board.logic';

export interface ReleaseFilters {
  from: string;
  to: string;
  project: string;
  stage: string;
  status: ReleaseStatus | '';
  q: string;
  order: ReleaseSort;
}

const DAY = 86_400_000;
const UUID = /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i;
const STATUSES: ReleaseStatus[] = ['open', 'overdue', 'released'];
const ORDERS: ReleaseSort[] = ['date', '-date', 'serviceName', '-serviceName'];

const utcDay = (time: number) => new Date(time).toISOString().slice(0, 10);

/** 30 days back to 30 days ahead (UTC days). */
export function defaultRange(now: Date): { from: string; to: string } {
  const today = Date.parse(`${utcDay(now.getTime())}T00:00:00Z`);
  return { from: utcDay(today - 30 * DAY), to: utcDay(today + 30 * DAY) };
}

/** Values the API would refuse fall back to the default. */
export function readFilters(
  params: { get(name: string): string | null },
  now: Date,
): ReleaseFilters {
  const range = defaultRange(now);
  const from = params.get('from');
  const to = params.get('to');
  const id = (name: string) => {
    const value = params.get(name) ?? '';
    return UUID.test(value) ? value : '';
  };
  return {
    from: isDate(from) ? from : range.from,
    to: isDate(to) ? to : range.to,
    project: id('project'),
    stage: id('stage'),
    status: STATUSES.find((s) => s === params.get('status')) ?? '',
    q: (params.get('q') ?? '').slice(0, 100),
    order: ORDERS.find((o) => o === params.get('order')) ?? 'date',
  };
}

/** Router query params; `null` removes one, so the URL carries only what differs. */
export function filtersQuery(f: ReleaseFilters, now: Date) {
  const range = defaultRange(now);
  return {
    from: f.from === range.from ? null : f.from,
    to: f.to === range.to ? null : f.to,
    project: f.project || null,
    stage: f.stage || null,
    status: f.status || null,
    q: f.q || null,
    order: f.order === 'date' ? null : f.order,
  };
}

export function apiQuery(f: ReleaseFilters, cursor?: string): ReleaseQuery {
  return {
    from: f.from,
    to: f.to,
    projectId: f.project || undefined,
    stageId: f.stage || undefined,
    status: f.status || undefined,
    q: f.q.length >= 2 ? f.q : undefined,
    sort: f.order,
    cursor,
  };
}

/** All matches of the chosen status, so a page is never taken for the whole list. */
export function totalOf(counts: ReleaseCounts, status: ReleaseStatus | ''): number {
  return status ? counts[status] : counts.open + counts.overdue + counts.released;
}
