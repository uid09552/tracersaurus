import { describe, expect, it } from 'vitest';
import {
  SPRINT_TONES,
  addSprintMonths,
  sprintAt,
  sprintBands,
  sprintTone,
  sprintsBetween,
  sprintWeekText,
} from './sprints';
import type { SprintSchedule } from '../api/generated/types.gen';

const schedule: SprintSchedule = {
  endExclusive: '2027-02-06',
  segments: [{ startDate: '2027-01-06', startNumber: 4, cycleWeeks: 3 }],
};

describe('sprint labels (REQ-SPR-001, 002, 005)', () => {
  it('clips the horizon and identifies both sprints in a week', () => {
    expect(sprintAt(schedule, '2027-01-05')).toBeUndefined();
    expect(sprintAt(schedule, '2027-01-27')).toBe(5);
    expect(sprintAt(schedule, '2027-02-06')).toBeUndefined();
    expect(sprintsBetween(schedule, '2027-01-25', '2027-01-31')).toEqual([
      { number: 4, from: '2027-01-25', to: '2027-01-26' },
      { number: 5, from: '2027-01-27', to: '2027-01-31' },
    ]);
    expect(sprintWeekText(schedule, '2027-01-25', '2027-01-31')).toEqual([
      'Sprint 4 (25-01-2027 – 26-01-2027)',
      'Sprint 5 (27-01-2027 – 31-01-2027)',
    ]);
    expect(sprintsBetween(schedule, '2027-02-01', '2027-02-07')).toEqual([
      { number: 5, from: '2027-02-01', to: '2027-02-05' },
    ]);
  });

  it('uses the adjusted segment without changing earlier labels', () => {
    const adjusted: SprintSchedule = {
      endExclusive: '2027-02-27',
      segments: [
        { startDate: '2027-01-06', startNumber: 4, cycleWeeks: 3 },
        { startDate: '2027-01-27', startNumber: 5, cycleWeeks: 2 },
      ],
    };
    expect(sprintAt(adjusted, '2027-01-26')).toBe(4);
    expect(sprintAt(adjusted, '2027-02-10')).toBe(6);
  });

  it('clamps calendar months including leap years', () => {
    expect(addSprintMonths('2027-01-31', 1)).toBe('2027-02-28');
    expect(addSprintMonths('2028-01-31', 1)).toBe('2028-02-29');
    expect(() => addSprintMonths('9999-12-01', 1)).toThrow();
    expect(() => addSprintMonths('0000-12-01', 1)).toThrow();
  });
});

describe('sprint colors', () => {
  it('iterates through the colors, one color per sprint', () => {
    expect(sprintTone(4)).toBe(4 % SPRINT_TONES);
    expect(sprintTone(5)).toBe(5 % SPRINT_TONES);
    expect(sprintTone(4 + SPRINT_TONES)).toBe(sprintTone(4));
    expect(sprintTone(4)).not.toBe(sprintTone(5));
  });

  it('cuts a week into sprint bands with the days outside a sprint as gaps', () => {
    expect(sprintBands(schedule, '2027-01-25', '2027-01-31')).toEqual([
      { number: 4, tone: sprintTone(4), days: 2 },
      { number: 5, tone: sprintTone(5), days: 5 },
    ]);
    expect(sprintBands(schedule, '2027-01-04', '2027-01-10')).toEqual([
      { days: 2 },
      { number: 4, tone: sprintTone(4), days: 5 },
    ]);
    expect(sprintBands(schedule, '2027-02-04', '2027-02-10')).toEqual([
      { number: 5, tone: sprintTone(5), days: 2 },
      { days: 5 },
    ]);
  });
});
