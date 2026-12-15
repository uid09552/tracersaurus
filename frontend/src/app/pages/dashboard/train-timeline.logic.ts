export type Preset = '2W' | '4W' | '8W';
export interface DateRange {
  from: string;
  to: string;
}
export interface TrainDates {
  startDate: string;
  endDate: string;
  archived: boolean;
}

const DAY = 86_400_000;
const utc = (iso: string) => Date.parse(`${iso.slice(0, 10)}T00:00:00Z`);
const iso = (ms: number) => new Date(ms).toISOString().slice(0, 10);

/** The preset range: whole weeks from the Monday of the week of today. */
export function rangeOf(preset: Preset, today: Date): DateRange {
  const weeks = Number(preset.slice(0, -1));
  const day = (today.getUTCDay() + 6) % 7; // Monday = 0
  const monday = utc(iso(today.getTime())) - day * DAY;
  return { from: iso(monday), to: iso(monday + (weeks * 7 - 1) * DAY) };
}

/** The days of a range, both ends included. */
export function daysIn(range: DateRange): number {
  return Math.round((utc(range.to) - utc(range.from)) / DAY) + 1;
}

/** A train as a bar in percent of the range, clipped to it; none when it lies outside. */
export function barOf(
  train: Pick<TrainDates, 'startDate' | 'endDate'>,
  range: DateRange,
): { left: number; width: number } | undefined {
  const total = daysIn(range);
  const start = Math.max(utc(train.startDate), utc(range.from));
  const end = Math.min(utc(train.endDate), utc(range.to));
  if (end < start) return undefined;
  const left = Math.round((start - utc(range.from)) / DAY);
  const days = Math.round((end - start) / DAY) + 1;
  return { left: (left / total) * 100, width: (days / total) * 100 };
}

/** Where a day is in the range, percent, or undefined outside it. */
export function dayPosition(date: Date, range: DateRange): number | undefined {
  const offset = Math.round((utc(iso(date.getTime())) - utc(range.from)) / DAY);
  return offset >= 0 && offset < daysIn(range) ? ((offset + 0.5) / daysIn(range)) * 100 : undefined;
}

/** The state shown for a train, derived from its dates and the archive flag. */
export function trainState(
  train: TrainDates,
  today: Date,
): 'Archived' | 'Released' | 'Planned' | 'On Track' {
  if (train.archived) return 'Archived';
  const now = utc(iso(today.getTime()));
  if (utc(train.endDate) < now) return 'Released';
  if (utc(train.startDate) > now) return 'Planned';
  return 'On Track';
}

export interface StageSpan {
  stage: string;
  from: string;
  to: string;
  /** Index of the stage in the train's stage order, for its color. */
  tone: number;
  /** Every member reached the stage (all dates are actual). */
  done: boolean;
}

export interface StageDates {
  stageName: string;
  plannedDate?: string;
  actualAt?: string;
}

/**
 * The stages of a train as consecutive spans: each ends on the last date any
 * member has for the stage (actual, else planned) and starts the day after the
 * previous one; the first starts on the train's start date. Stages without a
 * date have no span.
 */
export function stageSpans(members: StageDates[][], trainStart: string): StageSpan[] {
  const order: string[] = [];
  for (const stages of members) {
    for (const s of stages) if (!order.includes(s.stageName)) order.push(s.stageName);
  }
  const spans: StageSpan[] = [];
  let from = trainStart.slice(0, 10);
  order.forEach((stage, tone) => {
    const entries = members.flatMap((stages) => stages.filter((s) => s.stageName === stage));
    const dates = entries
      .map((s) => (s.actualAt ? s.actualAt.slice(0, 10) : s.plannedDate?.slice(0, 10)))
      .filter((d): d is string => !!d);
    if (dates.length === 0) return;
    const to = dates.reduce((a, b) => (a > b ? a : b));
    if (to < from) return;
    spans.push({
      stage,
      from,
      to,
      tone,
      done: entries.every((s) => !!s.actualAt),
    });
    from = iso(utc(to) + DAY);
  });
  return spans;
}

/** A stage span as a bar in percent of the range, like {@link barOf}. */
export function spanBar(
  span: Pick<StageSpan, 'from' | 'to'>,
  range: DateRange,
): { left: number; width: number } | undefined {
  return barOf({ startDate: span.from, endDate: span.to }, range);
}
