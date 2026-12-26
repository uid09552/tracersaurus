/** The date of the staging board on a past date (REQ-BOARD-007). Days are UTC days. */

export function utcToday(now: Date): string {
  return now.toISOString().slice(0, 10);
}

/**
 * The past date in the URL or the date field, as YYYY-MM-DD. `null` means the current board:
 * today, a future date, and anything that is not a date.
 */
export function pastDate(value: string | null, now: Date): string | null {
  if (!value || !/^[1-9]\d{3}-\d{2}-\d{2}$/.test(value)) return null;
  const parsed = new Date(`${value}T00:00:00Z`);
  // `2027-02-30` would roll over to March: only a date that stays itself counts.
  if (Number.isNaN(parsed.getTime()) || utcToday(parsed) !== value) return null;
  return value < utcToday(now) ? value : null;
}

/** The last microsecond of the day: a release entered by date is stored at midnight. */
export function asOfTime(date: string): string {
  return `${date}T23:59:59.999999Z`;
}
