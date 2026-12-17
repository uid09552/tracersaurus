/**
 * How the UI shows dates: DD-MM-YYYY. Input is what the API sends, a plain date
 * or an RFC 3339 UTC timestamp; timestamps are shown in UTC. Display only: keep
 * the ISO value for sorting, comparing, URLs and form fields.
 */
export function formatDate(iso: string | null | undefined): string {
  return iso ? `${iso.slice(8, 10)}-${iso.slice(5, 7)}-${iso.slice(0, 4)}` : '';
}

export function formatDateTime(iso: string | null | undefined): string {
  return iso ? `${formatDate(iso)} ${iso.slice(11, 16)}` : '';
}

/** Where there is only room for day and month, such as timeline ticks. */
export function formatDayMonth(iso: string | null | undefined): string {
  return iso ? `${iso.slice(8, 10)}-${iso.slice(5, 7)}` : '';
}
