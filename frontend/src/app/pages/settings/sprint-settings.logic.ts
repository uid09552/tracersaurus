import type { SprintSchedule, SprintScheduleChange } from '../../api/generated/types.gen';
import { addSprintMonths, sprintAt } from '../../shared/sprints';

export interface SprintDraft {
  action: 'create' | 'extend' | 'adjust';
  startDate: string;
  startNumber: string;
  cycleWeeks: string;
  months: string;
}

function integer(value: string, label: string, max: number): number {
  const parsed = Number(value);
  if (!/^\d+$/.test(value) || !Number.isSafeInteger(parsed) || parsed < 1 || parsed > max) {
    throw new Error(`${label} must be a whole number from 1 to ${max}.`);
  }
  return parsed;
}

export function prepareSprintChange(
  schedule: SprintSchedule,
  draft: SprintDraft,
  today: string,
): {
  body: SprintScheduleChange;
  endExclusive: string;
  boundaryNumber?: number;
} {
  const months = integer(draft.months, 'Months', 120);
  if (draft.action === 'extend') {
    if (!schedule.endExclusive) throw new Error('There is no sprint schedule to extend.');
    const endExclusive = addSprintMonths(schedule.endExclusive, months);
    return { body: { action: 'extend', endExclusive }, endExclusive };
  }
  const cycleWeeks = integer(draft.cycleWeeks, 'Cycle weeks', 52);
  const endExclusive = addSprintMonths(draft.startDate, months);
  if (draft.action === 'create') {
    if (schedule.segments.length) throw new Error('A sprint schedule already exists.');
    return {
      body: {
        action: 'create',
        startDate: draft.startDate,
        startNumber: integer(draft.startNumber, 'Starting sprint', 1_000_000),
        cycleWeeks,
        months,
      },
      endExclusive,
    };
  }
  const segment = schedule.segments
    .slice()
    .reverse()
    .find((s) => s.startDate <= draft.startDate);
  const number = sprintAt(schedule, draft.startDate);
  const elapsed = segment
    ? Date.parse(`${draft.startDate}T00:00:00Z`) - Date.parse(`${segment.startDate}T00:00:00Z`)
    : -1;
  if (
    !segment ||
    number === undefined ||
    draft.startDate <= today ||
    elapsed % (segment.cycleWeeks * 7 * 86_400_000) !== 0
  ) {
    throw new Error('Choose a future natural sprint boundary within the current schedule.');
  }
  return {
    body: { action: 'adjust', startDate: draft.startDate, cycleWeeks, months },
    endExclusive,
    boundaryNumber: number,
  };
}
