import { formatDayMonth } from '../../shared/dates';
import { stageCell } from './dashboard.logic';

const DAY = 86_400_000;
const MAX_WEEKS = 60;

const parse = (date: string) => Date.parse(`${date}T00:00:00Z`);
const format = (ms: number) => new Date(ms).toISOString().slice(0, 10);
/** Days since Monday: 0 for Monday, 6 for Sunday. */
const dayOfWeek = (ms: number) => (new Date(ms).getUTCDay() + 6) % 7;

/** The stage status fields the timeline reads. */
export interface StageLike {
  stageName: string;
  state?: string;
  plannedDate?: string;
  actualAt?: string;
  /** Set while the released version is rolled back from the stage. */
  rolledBackAt?: string;
}

/** One column of the timeline: an ISO week, starting on Monday. */
export interface Week {
  index: number;
  label: string;
  start: string;
}

/** The ISO 8601 week number of a date (`YYYY-MM-DD`). */
export function isoWeek(date: string): number {
  const ms = parse(date);
  const thursday = ms - dayOfWeek(ms) * DAY + 3 * DAY;
  const yearStart = Date.UTC(new Date(thursday).getUTCFullYear(), 0, 1);
  return Math.floor((thursday - yearStart) / DAY / 7) + 1;
}

/** One column per week, from the week of `start` to the week of `end` (REQ-DSH-021). Capped, so a huge window cannot flood the page. */
export function weeksOf(start: string, end: string): Week[] {
  const weeks: Week[] = [];
  const last = parse(end);
  for (
    let m = parse(start) - dayOfWeek(parse(start)) * DAY;
    m <= last && weeks.length < MAX_WEEKS;
    m += 7 * DAY
  ) {
    weeks.push({
      index: weeks.length,
      label: formatDayMonth(format(m)),
      start: format(m),
    });
  }
  return weeks;
}

/** The column of a date, or -1 when it is outside the window. */
export function weekIndexOf(date: string, weeks: Week[]): number {
  if (weeks.length === 0) return -1;
  const index = Math.floor((parse(date) - parse(weeks[0].start)) / (7 * DAY));
  return index >= 0 && index < weeks.length ? index : -1;
}

/** A bar of one stage in one week: actual (solid) or planned (outlined). */
export interface Bar {
  stage: string;
  kind: 'actual' | 'planned';
  week: number;
  /** The date the bar stands for: the actual one, else the planned one. */
  date: string;
  rolledBack: boolean;
  /** The text alternative, with the stage named: `qa: planned 2026-12-20, actual 2026-12-22`. */
  text: string;
}

/** The date a stage shows on the timeline: the actual one, else the planned one. */
function dateOf(status: StageLike): string | undefined {
  return status.actualAt ? format(Date.parse(status.actualAt)) : status.plannedDate;
}

/** The bars of one row, for the selected stages, in that order (REQ-DSH-018, REQ-DSH-021). Stages without a date in the window have no bar; the dates table still shows them. */
export function barsOf(stages: StageLike[], selected: string[], weeks: Week[]): Bar[] {
  const bars: Bar[] = [];
  for (const name of selected) {
    const status = stages.find((s) => s.stageName === name);
    const date = status && dateOf(status);
    if (!status || !date) continue;
    const week = weekIndexOf(date, weeks);
    if (week < 0) continue;
    bars.push({
      stage: name,
      kind: status.actualAt ? 'actual' : 'planned',
      week,
      date,
      rolledBack: !!status.rolledBackAt,
      text: `${name}: ${stageCell(status).lines.join(', ')}`,
    });
  }
  return bars;
}

/** A stage band above the weeks: the first to the last week of a stage over all rows. */
export interface Band {
  stage: string;
  from: number;
  to: number;
}

export function bandsOf(rows: StageLike[][], selected: string[], weeks: Week[]): Band[] {
  const bands: Band[] = [];
  for (const name of selected) {
    const indices = rows.flatMap((stages) => barsOf(stages, [name], weeks)).map((bar) => bar.week);
    if (indices.length > 0) {
      bands.push({ stage: name, from: Math.min(...indices), to: Math.max(...indices) });
    }
  }
  return bands;
}

/** Where today is on the timeline, 0 to 1, or undefined outside the window. */
export function todayPosition(today: Date, weeks: Week[]): number | undefined {
  const ms = Date.UTC(today.getUTCFullYear(), today.getUTCMonth(), today.getUTCDate());
  const week = weekIndexOf(format(ms), weeks);
  if (week < 0) return undefined;
  return (week + dayOfWeek(ms) / 7) / weeks.length;
}

/**
 * The window of a train that is not in the list (its list failed): the first to
 * the last stage date of its members, or today when they have none (REQ-DSH-024).
 */
export function windowOf(rows: StageLike[][], today: Date): { start: string; end: string } {
  const dates = rows
    .flat()
    .flatMap((s) => {
      const date = dateOf(s);
      return date ? [date] : [];
    })
    .sort();
  const now = format(Date.UTC(today.getUTCFullYear(), today.getUTCMonth(), today.getUTCDate()));
  return { start: dates[0] ?? now, end: dates.at(-1) ?? now };
}
