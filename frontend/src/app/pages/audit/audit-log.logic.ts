/** The chosen days (UTC), both included, as the times the API filters by. */
export function dayRange(from: string, to: string): { from?: string; to?: string } {
  const day = /^\d{4}-\d{2}-\d{2}$/;
  const range: { from?: string; to?: string } = {};
  if (day.test(from)) range.from = `${from}T00:00:00Z`;
  if (day.test(to)) {
    const after = new Date(`${to}T00:00:00Z`);
    after.setUTCDate(after.getUTCDate() + 1);
    if (!Number.isNaN(after.getTime())) range.to = after.toISOString();
  }
  return range;
}
