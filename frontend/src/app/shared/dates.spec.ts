import { formatDate, formatDateTime, formatDayMonth } from './dates';

describe('date display', () => {
  it('shows a date as DD-MM-YYYY', () => {
    expect(formatDate('2027-01-28')).toBe('28-01-2027');
  });

  it('shows the UTC day of a timestamp', () => {
    expect(formatDate('2026-12-31T23:30:00Z')).toBe('31-12-2026');
  });

  it('shows a timestamp as DD-MM-YYYY HH:mm', () => {
    expect(formatDateTime('2027-02-03T09:05:59Z')).toBe('03-02-2027 09:05');
  });

  it('shows the short form as DD-MM', () => {
    expect(formatDayMonth('2027-01-28')).toBe('28-01');
  });

  it('shows nothing for a missing value', () => {
    expect(formatDate(undefined)).toBe('');
    expect(formatDateTime(undefined)).toBe('');
    expect(formatDayMonth(undefined)).toBe('');
  });
});
