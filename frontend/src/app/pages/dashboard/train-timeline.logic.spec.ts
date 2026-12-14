import { describe, expect, it } from 'vitest';
import { barOf, rangeOf, trainState, daysIn, stageSpans, spanBar } from './train-timeline.logic';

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

  it('cuts a train into stage spans that end on the last date of each stage', () => {
    const members = [
      [
        { stageName: 'dev', actualAt: '2026-12-04T10:00:00Z' },
        { stageName: 'qa', plannedDate: '2026-12-10' },
        { stageName: 'prod', plannedDate: '2026-12-20' },
      ],
      [
        { stageName: 'dev', actualAt: '2026-12-05T10:00:00Z' },
        { stageName: 'qa', plannedDate: '2026-12-12' },
        { stageName: 'prod' },
      ],
    ];
    expect(stageSpans(members, '2026-12-01')).toEqual([
      { stage: 'dev', from: '2026-12-01', to: '2026-12-05', tone: 0, done: true },
      { stage: 'qa', from: '2026-12-06', to: '2026-12-12', tone: 1, done: false },
      { stage: 'prod', from: '2026-12-13', to: '2026-12-20', tone: 2, done: false },
    ]);
  });

  it('gives a train without dated stages no spans, and clips a span to the range', () => {
    expect(stageSpans([[{ stageName: 'dev' }]], '2026-12-01')).toEqual([]);
    const range = { from: '2026-12-07', to: '2026-12-20' };
    expect(spanBar({ from: '2026-12-01', to: '2026-12-09' }, range)?.left).toBe(0);
    expect(spanBar({ from: '2026-11-01', to: '2026-11-09' }, range)).toBeUndefined();
  });
});
