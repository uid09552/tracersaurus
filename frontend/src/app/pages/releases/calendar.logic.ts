/** Pure rules of the release calendar (T5.2, REQ-SCH-005): ranges, cells and grouping. */

export type View = 'week' | 'month';

export interface CalendarParams {
  view: View;
  /** Any UTC day inside the shown week or month. */
  date: string;
}

export interface Cell {
  iso: string;
  day: number;
  /** In the shown month; always true in the week view. */
  inMonth: boolean;
  today: boolean;
}

const DAY = 86_400_000;
const DATE = /^\d{4}-\d{2}-\d{2}$/;

const parse = (iso: string) => Date.parse(`${iso}T00:00:00Z`);
const format = (time: number) => new Date(time).toISOString().slice(0, 10);
const valid = (text: string | null): text is string =>
  text !== null && DATE.test(text) && !Number.isNaN(parse(text));

export const todayOf = (now: Date): string => format(now.getTime());

/** The Monday of the week that holds `iso` (weeks start on Monday, like ISO 8601). */
export function mondayOf(iso: string): string {
  const day = new Date(parse(iso)).getUTCDay();
  return format(parse(iso) - ((day + 6) % 7) * DAY);
}

type Params = { get(name: string): string | null };

/** Works with `URLSearchParams` and Angular's `ParamMap`. Wrong values fall back to the month of today. */
export function readParams(params: Params, now: Date): CalendarParams {
  const date = params.get('date');
  return {
    view: params.get('view') === 'week' ? 'week' : 'month',
    date: valid(date) ? date : todayOf(now),
  };
}

/** Router query params; `null` drops what is the default, so the URL stays short. */
export function paramsFor(p: CalendarParams, now: Date) {
  return {
    view: p.view === 'month' ? null : p.view,
    date: p.date === todayOf(now) ? null : p.date,
  };
}

/** First and last day (inclusive) of the grid: a week, or the whole weeks that cover the month. */
export function rangeFor(p: CalendarParams): { from: string; to: string } {
  if (p.view === 'week') {
    const from = mondayOf(p.date);
    return { from, to: format(parse(from) + 6 * DAY) };
  }
  const first = `${p.date.slice(0, 7)}-01`;
  const next = new Date(parse(first));
  next.setUTCMonth(next.getUTCMonth() + 1);
  const last = format(next.getTime() - DAY);
  return { from: mondayOf(first), to: format(parse(mondayOf(last)) + 6 * DAY) };
}

/** The days of the grid in order, seven per row. */
export function cellsFor(p: CalendarParams, now: Date): Cell[] {
  const { from, to } = rangeFor(p);
  const today = todayOf(now);
  const cells: Cell[] = [];
  for (let time = parse(from); time <= parse(to); time += DAY) {
    const iso = format(time);
    cells.push({
      iso,
      day: Number(iso.slice(8)),
      inMonth: p.view === 'week' || iso.slice(0, 7) === p.date.slice(0, 7),
      today: iso === today,
    });
  }
  return cells;
}

/** The previous or next week or month: the same day of the month, cut to the month's length. */
export function shift(p: CalendarParams, direction: -1 | 1): CalendarParams {
  if (p.view === 'week') return { ...p, date: format(parse(p.date) + direction * 7 * DAY) };
  const [year, month, day] = p.date.split('-').map(Number);
  const target = new Date(Date.UTC(year, month - 1 + direction, 1));
  const length = new Date(
    Date.UTC(target.getUTCFullYear(), target.getUTCMonth() + 1, 0),
  ).getUTCDate();
  return { ...p, date: format(target.getTime() + (Math.min(day, length) - 1) * DAY) };
}

/** "January 2027" or "11 Jan – 17 Jan 2027". */
export function titleOf(p: CalendarParams): string {
  const at = (iso: string, options: Intl.DateTimeFormatOptions) =>
    new Intl.DateTimeFormat('en', { timeZone: 'UTC', ...options }).format(parse(iso));
  if (p.view === 'month') return at(p.date, { month: 'long', year: 'numeric' });
  const { from, to } = rangeFor(p);
  return `${at(from, { day: 'numeric', month: 'short' })} – ${at(to, { day: 'numeric', month: 'short', year: 'numeric' })}`;
}

export interface Dated {
  state: string;
  plannedDate?: string;
  actualAt?: string;
  rolledBackAt?: string;
  serviceName: string;
  stageName: string;
}

/** The day an entry belongs to: the release day when released, else the planned day. */
export function dayOf(e: Dated): string {
  return (e.state === 'released' ? e.actualAt?.slice(0, 10) : e.plannedDate) ?? '';
}

/** Entries per day, each day's entries ordered by service and stage. */
export function groupByDay<T extends Dated>(entries: T[]): Map<string, T[]> {
  const days = new Map<string, T[]>();
  for (const entry of entries) {
    const day = dayOf(entry);
    if (day) days.set(day, [...(days.get(day) ?? []), entry]);
  }
  for (const list of days.values()) {
    list.sort(
      (a, b) =>
        a.serviceName.localeCompare(b.serviceName) || a.stageName.localeCompare(b.stageName),
    );
  }
  return days;
}

/** The query of the table alternative: the same range and filters, so both views show the same entries. */
export function tableQuery(range: { from: string; to: string }, filters: URLSearchParams): string {
  const query = new URLSearchParams({ from: range.from, to: range.to });
  for (const key of ['q', 'state', 'late', 'includeArchived']) {
    const value = filters.get(key);
    if (value) query.set(key, value);
  }
  return query.toString();
}

export interface MilestoneInfo {
  id: string;
  name: string;
  plannedDate: string;
  state: string;
  late: boolean;
}

export interface TimelineTrainLike {
  train: { id: string; name: string; projectId: string };
  milestones: MilestoneInfo[];
}

export interface DayMilestone extends MilestoneInfo {
  trainId: string;
  trainName: string;
  projectId: string;
}

/**
 * Milestones per planned day, for the days of `range`. The calendar filters
 * apply: `q` matches the milestone or train name, `late` keeps the late or the
 * not late ones, and a stage `state` filter hides milestones (they have no stage).
 */
export function milestonesByDay(
  trains: TimelineTrainLike[],
  range: { from: string; to: string },
  filters: { q: string; late: string; state: string },
): Map<string, DayMilestone[]> {
  const days = new Map<string, DayMilestone[]>();
  if (filters.state) return days;
  const text = filters.q.length >= 2 ? filters.q.toLowerCase() : '';
  for (const { train, milestones } of trains) {
    for (const m of milestones) {
      if (m.plannedDate < range.from || m.plannedDate > range.to) continue;
      if (filters.late && String(m.late) !== filters.late) continue;
      if (text && !`${m.name} ${train.name}`.toLowerCase().includes(text)) continue;
      days.set(m.plannedDate, [
        ...(days.get(m.plannedDate) ?? []),
        { ...m, trainId: train.id, trainName: train.name, projectId: train.projectId },
      ]);
    }
  }
  for (const list of days.values()) {
    list.sort((a, b) => a.trainName.localeCompare(b.trainName) || a.name.localeCompare(b.name));
  }
  return days;
}
