import { describe, expect, it } from 'vitest';
import {
  cellsFor,
  groupByDay,
  mondayOf,
  paramsFor,
  rangeFor,
  readParams,
  shift,
  tableQuery,
  titleOf,
} from './calendar.logic';

const NOW = new Date('2027-01-20T10:00:00Z');

describe('calendar ranges', () => {
  it('weeks start on Monday', () => {
    expect(mondayOf('2027-01-17')).toBe('2027-01-11'); // a Sunday
    expect(mondayOf('2027-01-11')).toBe('2027-01-11');
    expect(rangeFor({ view: 'week', date: '2027-01-16' })).toEqual({
      from: '2027-01-11',
      to: '2027-01-17',
    });
  });

  it('a month covers whole weeks from the Monday before the 1st to the Sunday after the last day', () => {
    expect(rangeFor({ view: 'month', date: '2027-01-16' })).toEqual({
      from: '2026-12-28',
      to: '2027-01-31',
    });
    // February 2027 starts on a Monday and ends on a Sunday: exactly four rows.
    expect(rangeFor({ view: 'month', date: '2027-02-10' })).toEqual({
      from: '2027-02-01',
      to: '2027-02-28',
    });
  });

  it('cells mark the month and today', () => {
    const cells = cellsFor({ view: 'month', date: '2027-01-16' }, NOW);
    expect(cells).toHaveLength(35);
    expect(cells[0]).toMatchObject({ iso: '2026-12-28', inMonth: false });
    expect(cells.find((c) => c.today)?.iso).toBe('2027-01-20');
    expect(cells.filter((c) => c.inMonth)).toHaveLength(31);
    expect(cellsFor({ view: 'week', date: '2027-01-16' }, NOW).every((c) => c.inMonth)).toBe(true);
  });
});

describe('calendar navigation', () => {
  it('moves by a week or a month and cuts the day to the shorter month', () => {
    expect(shift({ view: 'week', date: '2027-01-16' }, 1).date).toBe('2027-01-23');
    expect(shift({ view: 'week', date: '2027-01-02' }, -1).date).toBe('2026-12-26');
    expect(shift({ view: 'month', date: '2027-01-31' }, 1).date).toBe('2027-02-28');
    expect(shift({ view: 'month', date: '2027-03-15' }, -1).date).toBe('2027-02-15');
    expect(shift({ view: 'month', date: '2027-01-15' }, -1).date).toBe('2026-12-15');
  });

  it('titles the month and the week', () => {
    expect(titleOf({ view: 'month', date: '2027-01-16' })).toBe('January 2027');
    expect(titleOf({ view: 'week', date: '2027-01-16' })).toBe('Jan 11 – Jan 17, 2027');
  });
});

describe('calendar URL', () => {
  it('reads the view and the day and falls back for wrong values', () => {
    expect(readParams(new URLSearchParams('view=week&date=2027-01-16'), NOW)).toEqual({
      view: 'week',
      date: '2027-01-16',
    });
    expect(readParams(new URLSearchParams('view=year&date=2027-13-45'), NOW)).toEqual({
      view: 'month',
      date: '2027-01-20',
    });
  });

  it('keeps only what differs from the default', () => {
    expect(paramsFor({ view: 'month', date: '2027-01-20' }, NOW)).toEqual({
      view: null,
      date: null,
    });
    expect(paramsFor({ view: 'week', date: '2027-01-16' }, NOW)).toEqual({
      view: 'week',
      date: '2027-01-16',
    });
  });

  it('hands the range and the filters to the table view', () => {
    const filters = new URLSearchParams('view=week&date=2027-01-16&late=true&q=pay');
    expect(tableQuery({ from: '2027-01-11', to: '2027-01-17' }, filters)).toBe(
      'from=2027-01-11&to=2027-01-17&q=pay&late=true',
    );
  });
});

describe('calendar entries', () => {
  const entry = (serviceName: string, stageName: string, state: string, date: string) => ({
    serviceName,
    stageName,
    state,
    ...(state === 'released' ? { actualAt: `${date}T09:30:00Z` } : { plannedDate: date }),
  });

  it('puts a released entry on its release day and a planned one on its planned day, in order', () => {
    const days = groupByDay([
      entry('orders', 'qa', 'planned', '2027-01-12'),
      entry('cart', 'prod', 'planned', '2027-01-12'),
      entry('orders', 'prod', 'released', '2027-01-16'),
      entry('cart', 'dev', 'planned', ''),
    ]);
    expect([...days.keys()]).toEqual(['2027-01-12', '2027-01-16']);
    expect(days.get('2027-01-12')?.map((e) => e.serviceName)).toEqual(['cart', 'orders']);
  });
});
