import { describe, expect, it } from 'vitest';
import {
  barsOf,
  bandsOf,
  isoWeek,
  todayPosition,
  weekIndexOf,
  weeksOf,
  windowOf,
} from './timeline.logic';

describe('isoWeek (REQ-DSH-021)', () => {
  it('counts ISO weeks', () => {
    expect(isoWeek('2026-11-30')).toBe(49);
    expect(isoWeek('2026-12-28')).toBe(53);
    expect(isoWeek('2027-01-04')).toBe(1);
  });
});

describe('weeksOf', () => {
  it('has one column per week from the week of the start to the week of the end', () => {
    const weeks = weeksOf('2026-12-01', '2027-01-31');
    expect(weeks[0]).toMatchObject({ index: 0, label: '30-11', start: '2026-11-30' });
    expect(weeks.at(-1)).toMatchObject({ label: '25-01', start: '2027-01-25' });
    expect(weeks).toHaveLength(9);
  });

  it('is one week for a one-day train and empty for a reversed one', () => {
    expect(weeksOf('2026-12-01', '2026-12-01')).toHaveLength(1);
    expect(weeksOf('2026-12-10', '2026-12-01')).toEqual([]);
  });

  it('is capped, so a huge window cannot flood the page', () => {
    expect(weeksOf('2020-01-01', '2030-01-01').length).toBeLessThanOrEqual(60);
  });
});

describe('weekIndexOf', () => {
  const weeks = weeksOf('2026-12-01', '2027-01-31');
  it('finds the week of a date', () => {
    expect(weekIndexOf('2026-12-01', weeks)).toBe(0);
    expect(weekIndexOf('2026-12-28', weeks)).toBe(4);
    expect(weekIndexOf('2027-01-31', weeks)).toBe(8);
  });
  it('is -1 outside the window', () => {
    expect(weekIndexOf('2026-11-29', weeks)).toBe(-1);
    expect(weekIndexOf('2027-02-01', weeks)).toBe(-1);
  });
});

describe('barsOf (REQ-DSH-018, REQ-DSH-021)', () => {
  const weeks = weeksOf('2026-12-01', '2027-01-31');
  it('puts an actual bar in the week of its date, and a planned one in the week of its plan', () => {
    const bars = barsOf(
      [
        { stageName: 'dev', actualAt: '2026-12-02T09:00:00Z' },
        { stageName: 'qa', plannedDate: '2026-12-20' },
        { stageName: 'prod', plannedDate: '2026-12-28' },
      ],
      ['dev', 'qa', 'prod'],
      weeks,
    );
    expect(bars).toEqual([
      expect.objectContaining({ stage: 'dev', kind: 'actual', week: 0 }),
      expect.objectContaining({ stage: 'qa', kind: 'planned', week: 2 }),
      expect.objectContaining({ stage: 'prod', kind: 'planned', week: 4 }),
    ]);
  });

  it('prefers the actual date, names the stage in the text, and skips deselected or out-of-window stages', () => {
    const bars = barsOf(
      [
        { stageName: 'qa', plannedDate: '2026-12-20', actualAt: '2026-12-22T10:00:00Z' },
        { stageName: 'dev', actualAt: '2026-01-02T09:00:00Z' },
        { stageName: 'prod', plannedDate: '2026-12-28' },
      ],
      ['qa', 'dev'],
      weeks,
    );
    expect(bars).toHaveLength(1);
    expect(bars[0]).toMatchObject({ stage: 'qa', kind: 'actual', week: 3 });
    expect(bars[0].text).toBe('qa: planned 20-12-2026, actual 22-12-2026');
  });
});

describe('bandsOf (REQ-DSH-021)', () => {
  const weeks = weeksOf('2026-12-01', '2027-01-31');
  it('spans each selected stage from its first to its last week over all rows', () => {
    const bands = bandsOf(
      [
        [{ stageName: 'dev', actualAt: '2026-12-02T09:00:00Z' }],
        [
          { stageName: 'dev', actualAt: '2026-12-16T09:00:00Z' },
          { stageName: 'prod', plannedDate: '2026-12-28' },
        ],
      ],
      ['dev', 'qa', 'prod'],
      weeks,
    );
    expect(bands).toEqual([
      { stage: 'dev', from: 0, to: 2 },
      { stage: 'prod', from: 4, to: 4 },
    ]);
  });
});

describe('todayPosition', () => {
  const weeks = weeksOf('2026-12-01', '2027-01-31');
  it('is the share of the timeline before today', () => {
    // 2026-12-14 is a Monday: week index 2, day 0.
    expect(todayPosition(new Date('2026-12-14T10:00:00Z'), weeks)).toBeCloseTo(2 / 9, 5);
    expect(todayPosition(new Date('2026-12-17T10:00:00Z'), weeks)).toBeCloseTo((2 + 3 / 7) / 9, 5);
  });
  it('is undefined outside the window', () => {
    expect(todayPosition(new Date('2027-03-01T00:00:00Z'), weeks)).toBeUndefined();
  });
});

describe('windowOf', () => {
  it('spans the first to the last stage date of the rows', () => {
    expect(
      windowOf(
        [
          [{ stageName: 'dev', actualAt: '2026-12-02T09:00:00Z' }],
          [{ stageName: 'prod', plannedDate: '2026-12-28' }],
        ],
        new Date('2026-12-14T00:00:00Z'),
      ),
    ).toEqual({ start: '2026-12-02', end: '2026-12-28' });
  });
  it('is today without dates', () => {
    expect(windowOf([[{ stageName: 'dev' }]], new Date('2026-12-14T10:00:00Z'))).toEqual({
      start: '2026-12-14',
      end: '2026-12-14',
    });
  });
});

describe('a rolled back bar (REQ-SCH-015)', () => {
  it('stays in the week of its release, marked and named', () => {
    const [bar] = barsOf(
      [
        {
          stageName: 'prod',
          actualAt: '2027-01-05T09:30:00Z',
          rolledBackAt: '2027-01-13T11:00:00Z',
        },
      ],
      ['prod'],
      weeksOf('2027-01-04', '2027-01-24'),
    );
    expect(bar).toMatchObject({ week: 0, date: '2027-01-05', rolledBack: true });
    expect(bar.text).toBe('prod: actual 05-01-2027, rolled back 13-01-2027');
  });
});
