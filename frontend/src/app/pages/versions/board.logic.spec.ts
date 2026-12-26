import { describe, expect, it } from 'vitest';
import { asOfTime, pastDate, utcToday } from './board.logic';

const NOW = new Date('2027-03-05T23:30:00Z');

describe('the date of the staging board (REQ-BOARD-007)', () => {
  it('is today in UTC', () => {
    expect(utcToday(NOW)).toBe('2027-03-05');
  });

  it('keeps a past date', () => {
    for (const date of ['2027-03-04', '2027-01-16', '2024-02-29', '1999-12-31']) {
      expect(pastDate(date, NOW)).toBe(date);
    }
  });

  it('is the current board for today and the future', () => {
    expect(pastDate('2027-03-05', NOW)).toBeNull();
    expect(pastDate('2027-03-06', NOW)).toBeNull();
  });

  it('is the current board for a value that is not a date', () => {
    for (const value of [
      null,
      '',
      'yesterday',
      '2027-01-1',
      '2027-13-01',
      '2027-02-30',
      '0002-01-01',
      '2027-01-16T00:00:00Z',
      ' 2027-01-16',
    ]) {
      expect(pastDate(value, NOW)).toBeNull();
    }
  });

  it('asks the API for the end of that day in UTC', () => {
    expect(asOfTime('2027-01-16')).toBe('2027-01-16T23:59:59.999999Z');
  });
});
