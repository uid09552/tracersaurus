import type { SprintSchedule } from '../api/generated/types.gen';
import { formatDate } from './dates';

const DAY = 86_400_000;

function parse(date: string): number {
  const value = Date.parse(`${date}T00:00:00Z`);
  if (
    date < '0001-01-01' ||
    date > '9999-12-31' ||
    !Number.isFinite(value) ||
    new Date(value).toISOString().slice(0, 10) !== date
  ) {
    throw new Error('Invalid calendar date');
  }
  return value;
}

function iso(value: number): string {
  const result = new Date(value).toISOString().slice(0, 10);
  if (result.length !== 10 || result < '0001-01-01' || result > '9999-12-31') {
    throw new Error('Calendar date is out of range');
  }
  return result;
}

export function addSprintMonths(date: string, months: number): string {
  parse(date);
  if (!Number.isInteger(months) || months < 1 || months > 120) {
    throw new Error('Months must be between 1 and 120');
  }
  const year = Number(date.slice(0, 4));
  const month = Number(date.slice(5, 7));
  const day = Number(date.slice(8, 10));
  const target = year * 12 + month - 1 + months;
  const targetYear = Math.floor(target / 12);
  const targetMonth = (target % 12) + 1;
  if (targetYear > 9999) throw new Error('Calendar date is out of range');
  const last = new Date(0);
  last.setUTCFullYear(targetYear, targetMonth, 0);
  const value = new Date(0);
  value.setUTCFullYear(targetYear, targetMonth - 1, Math.min(day, last.getUTCDate()));
  return iso(value.getTime());
}

export function sprintAt(schedule: SprintSchedule, date: string): number | undefined {
  const at = parse(date);
  if (!schedule.endExclusive || date >= schedule.endExclusive) return undefined;
  const segment = schedule.segments
    .slice()
    .reverse()
    .find((s) => s.startDate <= date);
  if (!segment) return undefined;
  return (
    segment.startNumber +
    Math.floor((at - parse(segment.startDate)) / (segment.cycleWeeks * 7 * DAY))
  );
}

export interface SprintInterval {
  number: number;
  from: string;
  to: string;
}

export function sprintsBetween(
  schedule: SprintSchedule,
  from: string,
  to: string,
): SprintInterval[] {
  const first = parse(from);
  const last = parse(to);
  if (last < first || last - first > 6 * DAY) throw new Error('Expected at most one week');
  const intervals: SprintInterval[] = [];
  for (let day = first; day <= last; day += DAY) {
    const date = iso(day);
    const number = sprintAt(schedule, date);
    if (number === undefined) continue;
    const previous = intervals.at(-1);
    if (previous?.number === number && parse(previous.to) === day - DAY) {
      previous.to = date;
    } else {
      intervals.push({ number, from: date, to: date });
    }
  }
  return intervals;
}

export function sprintWeekText(schedule: SprintSchedule, from: string, to: string): string[] {
  return sprintsBetween(schedule, from, to).map(
    (s) => `Sprint ${s.number} (${formatDate(s.from)} – ${formatDate(s.to)})`,
  );
}

/** How many colors the sprints go through before the first one comes back. */
export const SPRINT_TONES = 6;

/** The color of a sprint: the same for every view, the next sprint gets the next color. */
export function sprintTone(number: number): number {
  return ((number % SPRINT_TONES) + SPRINT_TONES) % SPRINT_TONES;
}

export interface SprintBand {
  number?: number;
  tone?: number;
  days: number;
}

/** The days from `from` to `to` (at most a week) as bands: a sprint, or a gap outside the schedule. */
export function sprintBands(schedule: SprintSchedule, from: string, to: string): SprintBand[] {
  const first = parse(from);
  const last = parse(to);
  if (last < first || last - first > 6 * DAY) throw new Error('Expected at most one week');
  const bands: SprintBand[] = [];
  for (let day = first; day <= last; day += DAY) {
    const number = sprintAt(schedule, iso(day));
    const previous = bands.at(-1);
    if (previous && previous.number === number) {
      previous.days += 1;
    } else {
      bands.push(
        number === undefined ? { days: 1 } : { number, tone: sprintTone(number), days: 1 },
      );
    }
  }
  return bands;
}
