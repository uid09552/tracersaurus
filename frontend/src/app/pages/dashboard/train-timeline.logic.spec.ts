import { describe, expect, it } from 'vitest';
import {
  barOf,
  dayMonth,
  headerOf,
  rangeOf,
  rangeText,
  stackBubbles,
  trainState,
  daysIn,
  stageSpans,
  spanBar,
  matchesStageName,
  resolveStageSpans,
  stackStageSpans,
} from './train-timeline.logic';

const train = (startDate: string, endDate: string, archived = false) => ({
  startDate,
  endDate,
  archived,
});

describe('train timeline logic', () => {
  it('a preset range starts on the Monday of the week of today', () => {
    // 2026-12-10 is a Thursday
    expect(rangeOf('2W', new Date('2026-12-10T12:00:00Z'))).toEqual({
      from: '2026-12-07',
      to: '2026-12-20',
    });
    expect(rangeOf('4W', new Date('2026-12-10T12:00:00Z')).to).toBe('2027-01-03');
    expect(rangeOf('8W', new Date('2026-12-10T12:00:00Z')).to).toBe('2027-01-31');
  });

  it('counts the days of a range, both ends included', () => {
    expect(daysIn({ from: '2026-12-07', to: '2026-12-20' })).toBe(14);
  });

  it('places a bar by percent and clips it to the range', () => {
    const range = { from: '2026-12-07', to: '2026-12-20' };
    expect(barOf(train('2026-12-07', '2026-12-13'), range)).toEqual({ left: 0, width: 50 });
    expect(barOf(train('2026-12-01', '2026-12-09'), range)?.left).toBe(0);
    expect(barOf(train('2026-12-01', '2026-12-09'), range)?.width).toBeCloseTo((3 / 14) * 100);
    expect(barOf(train('2026-11-01', '2026-11-30'), range)).toBeUndefined();
  });

  it('derives the state from the dates', () => {
    const today = new Date('2026-12-10T12:00:00Z');
    expect(trainState(train('2026-12-01', '2026-12-20'), today)).toBe('On Track');
    expect(trainState(train('2026-11-01', '2026-11-30'), today)).toBe('Released');
    expect(trainState(train('2027-01-01', '2027-01-31'), today)).toBe('Planned');
    expect(trainState(train('2026-12-01', '2026-12-20', true), today)).toBe('Archived');
  });

  it('cuts a train into stage spans that end on the last date of each stage window', () => {
    const windows = [
      { stageName: 'dev', from: '2026-12-02', to: '2026-12-05' },
      { stageName: 'qa', from: '2026-12-09', to: '2026-12-12' },
      { stageName: 'prod', from: '2026-12-20', to: '2026-12-28' },
    ];
    expect(stageSpans(windows, '2026-12-01', '2026-12-14')).toEqual([
      { stage: 'dev', from: '2026-12-01', to: '2026-12-05', tone: 0, done: true },
      { stage: 'qa', from: '2026-12-06', to: '2026-12-12', tone: 1, done: true },
      { stage: 'prod', from: '2026-12-13', to: '2026-12-28', tone: 2, done: false },
    ]);
  });

  it('gives a train without dated stages no spans, and clips a span to the range', () => {
    expect(stageSpans([], '2026-12-01', '2026-12-14')).toEqual([]);
    const range = { from: '2026-12-07', to: '2026-12-20' };
    expect(spanBar({ from: '2026-12-01', to: '2026-12-09' }, range)?.left).toBe(0);
    expect(spanBar({ from: '2026-11-01', to: '2026-11-09' }, range)).toBeUndefined();
  });
});

describe('train timeline header and labels (REQ-DSH-041)', () => {
  it('writes a day and a range with month names', () => {
    expect(dayMonth('2026-12-05')).toBe('05 Dec');
    expect(rangeText('2026-12-15', '2026-12-23')).toBe('15–23 Dec');
    expect(rangeText('2026-12-24', '2027-01-02')).toBe('24 Dec – 02 Jan');
    expect(rangeText('2026-12-24', '2026-12-24')).toBe('24 Dec');
  });

  it('has a column per ISO week, across the year end', () => {
    const { weeks } = headerOf({ from: '2026-12-14', to: '2027-01-10' });
    expect(weeks).toEqual([
      {
        from: '2026-12-14',
        to: '2026-12-20',
        label: 'Week 51',
        dates: '14–20 Dec',
        left: 0,
        width: 25,
      },
      {
        from: '2026-12-21',
        to: '2026-12-27',
        label: 'Week 52',
        dates: '21–27 Dec',
        left: 25,
        width: 25,
      },
      {
        from: '2026-12-28',
        to: '2027-01-03',
        label: 'Week 53',
        dates: '28 Dec – 03 Jan',
        left: 50,
        width: 25,
      },
      {
        from: '2027-01-04',
        to: '2027-01-10',
        label: 'Week 01',
        dates: '04–10 Jan',
        left: 75,
        width: 25,
      },
    ]);
  });

  it('clips the first and last week to a range that does not start on a Monday', () => {
    const { weeks } = headerOf({ from: '2026-12-17', to: '2026-12-22' });
    expect(weeks.map((w) => [w.label, w.dates])).toEqual([
      ['Week 51', '17–20 Dec'],
      ['Week 52', '21–22 Dec'],
    ]);
  });

  it('has a band per month', () => {
    const { months } = headerOf({ from: '2026-12-14', to: '2027-01-10' });
    expect(months.map((m) => m.label)).toEqual(['December 2026', 'January 2027']);
    expect(months[0].width).toBeCloseTo((18 / 28) * 100);
    expect(months[1].left).toBeCloseTo((18 / 28) * 100);
  });
});

describe('milestone speech bubbles (REQ-DSH-042)', () => {
  it('centers a bubble over its date', () => {
    expect(stackBubbles([{ left: 50, width: 100 }], 1000)).toEqual([{ x: 450, level: 0 }]);
  });

  describe('milestone stage spans (REQ-DSH-043 to 045)', () => {
    it('matches literal whole names case-insensitively, including Unicode boundaries', () => {
      expect(matchesStageName('alpha/PROD checkpoint', 'ALPHA')).toBe(true);
      expect(matchesStageName('alpha/PROD checkpoint', 'prod')).toBe(true);
      expect(matchesStageName('PRODUCTION PROD_2 xPROD PROD\u0301', 'PROD')).toBe(false);
      expect(matchesStageName('🚀PROD!', 'PROD')).toBe(true);
      expect(matchesStageName('cafe\u0301', 'café')).toBe(false);
      expect(matchesStageName('a.b done', 'a.b')).toBe(true);
    });

    it('uses the complete milestone range per stage and preserves unmatched member spans', () => {
      const members = stageSpans(
        [
          { stageName: 'ALPHA', from: '2027-01-03', to: '2027-01-05' },
          { stageName: 'PROD', from: '2027-01-06', to: '2027-01-20' },
          { stageName: 'DONE', from: '2027-01-21', to: '2027-01-25' },
        ],
        '2027-01-01',
        '2027-01-15',
      );
      const spans = resolveStageSpans(
        ['ALPHA', 'PROD', 'DONE'],
        members,
        [
          { name: 'PROD end', plannedDate: '2027-02-01' },
          { name: 'alpha/PROD checkpoint', plannedDate: '2026-12-30' },
        ],
        '2027-01-15',
      );
      expect(spans.map(({ stage, from, to, source }) => ({ stage, from, to, source }))).toEqual([
        { stage: 'ALPHA', from: '2026-12-30', to: '2026-12-30', source: 'milestones' },
        { stage: 'PROD', from: '2026-12-30', to: '2027-02-01', source: 'milestones' },
        { stage: 'DONE', from: '2027-01-21', to: '2027-01-25', source: 'member stage dates' },
      ]);
    });

    it('assigns overlapping inclusive spans to separate lanes', () => {
      expect(
        stackStageSpans([
          { from: '2027-01-01', to: '2027-01-03' },
          { from: '2027-01-03', to: '2027-01-04' },
          { from: '2027-01-05', to: '2027-01-06' },
        ]),
      ).toEqual([0, 1, 0]);
    });
  });

  it('keeps a bubble inside the lane', () => {
    expect(stackBubbles([{ left: 1, width: 100 }], 1000)[0].x).toBe(0);
    expect(stackBubbles([{ left: 99, width: 100 }], 1000)[0].x).toBe(900);
  });

  it('puts a bubble that would overlap on the next level, and reuses a free one', () => {
    const placed = stackBubbles(
      [
        { left: 30, width: 100 },
        { left: 34, width: 100 },
        { left: 80, width: 100 },
      ],
      1000,
    );
    expect(placed.map((b) => b.level)).toEqual([0, 1, 0]);
  });

  it('answers in the order given, whatever the order of the dates', () => {
    const placed = stackBubbles(
      [
        { left: 34, width: 100 },
        { left: 30, width: 100 },
      ],
      1000,
    );
    expect(placed.map((b) => b.level)).toEqual([1, 0]);
  });
});
