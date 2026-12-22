import { describe, expect, it } from 'vitest';
import { prepareSprintChange } from './sprint-settings.logic';

const empty = { segments: [] };
const schedule = {
  endExclusive: '2027-02-06',
  segments: [{ startDate: '2027-01-06', startNumber: 4, cycleWeeks: 3 }],
};

describe('sprint settings preview (REQ-SPR-001, 002, 003)', () => {
  it('creates a bounded schedule and extends a clipped sprint by calendar months', () => {
    expect(
      prepareSprintChange(
        empty,
        {
          action: 'create',
          startDate: '2027-01-06',
          startNumber: '4',
          cycleWeeks: '3',
          months: '1',
        },
        '2027-01-01',
      ),
    ).toEqual({
      body: { action: 'create', startDate: '2027-01-06', startNumber: 4, cycleWeeks: 3, months: 1 },
      endExclusive: '2027-02-06',
    });
    expect(
      prepareSprintChange(
        schedule,
        {
          action: 'extend',
          startDate: '',
          startNumber: '',
          cycleWeeks: '',
          months: '1',
        },
        '2027-01-01',
      ),
    ).toEqual({
      body: { action: 'extend', endExclusive: '2027-03-06' },
      endExclusive: '2027-03-06',
    });
  });

  it('rejects mid-sprint or non-future adjustments and preserves the boundary number', () => {
    const draft = {
      action: 'adjust' as const,
      startDate: '2027-01-27',
      startNumber: '',
      cycleWeeks: '2',
      months: '1',
    };
    expect(prepareSprintChange(schedule, draft, '2027-01-01')).toMatchObject({
      body: { action: 'adjust', startDate: '2027-01-27', cycleWeeks: 2, months: 1 },
      endExclusive: '2027-02-27',
      boundaryNumber: 5,
    });
    expect(() =>
      prepareSprintChange(schedule, { ...draft, startDate: '2027-01-28' }, '2027-01-01'),
    ).toThrow();
    expect(() => prepareSprintChange(schedule, draft, '2027-01-27')).toThrow();
  });

  it('rejects invalid numbers and impossible dates', () => {
    const draft = {
      action: 'create' as const,
      startDate: '2027-02-30',
      startNumber: '4',
      cycleWeeks: '3',
      months: '1',
    };
    expect(() => prepareSprintChange(empty, draft, '2027-01-01')).toThrow();
    expect(() =>
      prepareSprintChange(
        empty,
        { ...draft, startDate: '2027-01-06', cycleWeeks: '0' },
        '2027-01-01',
      ),
    ).toThrow();
  });
});
