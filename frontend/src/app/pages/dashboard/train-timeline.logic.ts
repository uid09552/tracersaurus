import { isoWeek } from './timeline.logic';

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

/** Where a date is in the range, percent, or undefined outside it. */
export function datePosition(date: string, range: DateRange): number | undefined {
  return dayPosition(new Date(`${date.slice(0, 10)}T00:00:00Z`), range);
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

export interface StageWindowLike {
  stageName: string;
  from: string;
  to: string;
}

/**
 * The stages of a train as consecutive spans: each ends on the last date of
 * its stage window and starts the day after the previous one; the first starts
 * on the train's start date. `tone` is the index of the stage in `order` (all
 * stage names of the project in stage order), so a stage keeps its color when
 * an earlier one has no date. A span is done once its end lies before today.
 */
export function stageSpans(
  windows: StageWindowLike[],
  trainStart: string,
  today: string,
  order: string[] = windows.map((w) => w.stageName),
): StageSpan[] {
  const spans: StageSpan[] = [];
  let from = trainStart.slice(0, 10);
  for (const w of windows) {
    const to = w.to.slice(0, 10);
    if (to < from) continue;
    spans.push({
      stage: w.stageName,
      from,
      to,
      tone: Math.max(0, order.indexOf(w.stageName)),
      done: to < today,
    });
    from = iso(utc(to) + DAY);
  }
  return spans;
}

export type ResolvedStageSpan = StageSpan & { source: 'milestones' | 'member stage dates' };

export function matchesStageName(name: string, stage: string): boolean {
  const text = Array.from(name.toLowerCase());
  const term = Array.from(stage.toLowerCase());
  if (!term.length) return false;
  const word = (char: string | undefined) =>
    char !== undefined && /^[\p{L}\p{M}\p{N}_]$/u.test(char);
  for (let i = 0; i + term.length <= text.length; i++) {
    if (
      !word(text[i - 1]) &&
      !word(text[i + term.length]) &&
      term.every((char, offset) => text[i + offset] === char)
    ) {
      return true;
    }
  }
  return false;
}

export function resolveStageSpans(
  stages: string[],
  members: StageSpan[],
  milestones: { name: string; plannedDate: string }[],
  today: string,
): ResolvedStageSpan[] {
  const ranges = new Map<string, { from: string; to: string }>();
  for (const milestone of milestones) {
    for (const stage of stages) {
      if (!matchesStageName(milestone.name, stage)) continue;
      const date = milestone.plannedDate.slice(0, 10);
      const range = ranges.get(stage);
      ranges.set(stage, {
        from: range && range.from < date ? range.from : date,
        to: range && range.to > date ? range.to : date,
      });
    }
  }
  const names = [
    ...stages,
    ...members.map((span) => span.stage).filter((name) => !stages.includes(name)),
  ];
  return names.flatMap<ResolvedStageSpan>((stage, tone) => {
    const range = ranges.get(stage);
    if (range) {
      return [{ stage, ...range, tone, done: range.to < today, source: 'milestones' as const }];
    }
    const member = members.find((span) => span.stage === stage);
    return member ? [{ ...member, source: 'member stage dates' as const }] : [];
  });
}

export function stackStageSpans(spans: { from: string; to: string }[]): number[] {
  const lanes: { from: string; to: string }[][] = [];
  return spans.map((span) => {
    let lane = lanes.findIndex((items) =>
      items.every((other) => span.to < other.from || other.to < span.from),
    );
    if (lane < 0) {
      lane = lanes.length;
      lanes.push([]);
    }
    lanes[lane].push(span);
    return lane;
  });
}

/** A stage span as a bar in percent of the range, like {@link barOf}. */
export function spanBar(
  span: Pick<StageSpan, 'from' | 'to'>,
  range: DateRange,
): { left: number; width: number } | undefined {
  return barOf({ startDate: span.from, endDate: span.to }, range);
}

const MONTH_NAMES = [
  'January',
  'February',
  'March',
  'April',
  'May',
  'June',
  'July',
  'August',
  'September',
  'October',
  'November',
  'December',
];

/** A day as the train panel writes it: `05 Dec`. */
export function dayMonth(date: string): string {
  return `${date.slice(8, 10)} ${MONTH_NAMES[Number(date.slice(5, 7)) - 1].slice(0, 3)}`;
}

/** A date range as the train panel writes it: `15–23 Dec`, or `24 Dec – 02 Jan` across months. */
export function rangeText(from: string, to: string): string {
  if (from.slice(0, 10) === to.slice(0, 10)) return dayMonth(from);
  if (from.slice(0, 7) === to.slice(0, 7)) return `${from.slice(8, 10)}–${dayMonth(to)}`;
  return `${dayMonth(from)} – ${dayMonth(to)}`;
}

export interface HeaderCell {
  from: string;
  label: string;
  /** Percent of the range. */
  left: number;
  width: number;
}

/** The month bands and ISO week columns above the train bars, clipped to the range. */
export function headerOf(range: DateRange): {
  months: HeaderCell[];
  weeks: (HeaderCell & { to: string; dates: string })[];
} {
  const total = daysIn(range);
  const start = utc(range.from);
  const cut = (startsAt: (date: Date) => boolean) => {
    const cells: { from: string; to: string; left: number; width: number }[] = [];
    for (let i = 0; i < total; i++) {
      const day = iso(start + i * DAY);
      if (i === 0 || startsAt(new Date(start + i * DAY))) {
        cells.push({ from: day, to: day, left: (i / total) * 100, width: 0 });
      }
      const cell = cells[cells.length - 1];
      cell.to = day;
      cell.width += 100 / total;
    }
    return cells;
  };
  return {
    months: cut((d) => d.getUTCDate() === 1).map(({ from, left, width }) => ({
      from,
      left,
      width,
      label: `${MONTH_NAMES[Number(from.slice(5, 7)) - 1]} ${from.slice(0, 4)}`,
    })),
    weeks: cut((d) => d.getUTCDay() === 1).map(({ from, to, left, width }) => ({
      from,
      to,
      label: `Week ${String(isoWeek(from)).padStart(2, '0')}`,
      dates: rangeText(from, to),
      left: Math.round(left * 1e6) / 1e6,
      width: Math.round(width * 1e6) / 1e6,
    })),
  };
}

/**
 * Where the milestone speech bubbles of one train go: each is centered over its
 * date, kept inside the lane, and moved to the next level when it would overlap
 * a bubble before it. `left` is percent of the lane, everything else pixels.
 */
export function stackBubbles(
  items: { left: number; width: number }[],
  lane: number,
  gap = 6,
): { x: number; level: number }[] {
  const placed: { x: number; level: number }[] = [];
  const ends: number[] = [];
  const order = items.map((_, i) => i).sort((a, b) => items[a].left - items[b].left);
  for (const i of order) {
    const { left, width } = items[i];
    const x = Math.round(Math.min(Math.max((left / 100) * lane - width / 2, 0), lane - width));
    let level = ends.findIndex((end) => end + gap <= x);
    if (level < 0) level = ends.length;
    ends[level] = x + width;
    placed[i] = { x, level };
  }
  return placed;
}
