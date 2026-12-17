/** Pure rules of the release calendar's trains, filters and export (REQ-SCH-007 to 011). */

export interface TrainLike {
  id: string;
  name: string;
  startDate: string;
  endDate: string;
}

const DAY = 86_400_000;
const parse = (iso: string) => Date.parse(`${iso}T00:00:00Z`);
const format = (time: number) => new Date(time).toISOString().slice(0, 10);

/** service version ID -> the trains it is a member of, ordered by train name. */
export function trainsByVersion<T extends TrainLike>(
  trains: { train: T; memberIds: string[] }[],
): Map<string, T[]> {
  const map = new Map<string, T[]>();
  for (const { train, memberIds } of trains) {
    for (const id of memberIds) map.set(id, [...(map.get(id) ?? []), train]);
  }
  for (const list of map.values()) list.sort((a, b) => a.name.localeCompare(b.name));
  return map;
}

/** The trains of the strip are read from 30 days before the shown month to 120 days after its start. */
export function stripRange(date: string): { from: string; to: string } {
  const first = parse(`${date.slice(0, 7)}-01`);
  return { from: format(first - 30 * DAY), to: format(first + 120 * DAY) };
}

export function stripTrains<T extends TrainLike>(trains: T[], today: string, past: boolean): T[] {
  return trains
    .filter((t) => past || t.endDate >= today)
    .sort((a, b) => a.startDate.localeCompare(b.startDate) || a.name.localeCompare(b.name));
}

export type TrainPhase = 'Planned' | 'In progress' | 'Ended';

export function trainPhase(train: TrainLike, today: string): TrainPhase {
  if (train.startDate > today) return 'Planned';
  return train.endDate < today ? 'Ended' : 'In progress';
}

/** `members` is null when no train is chosen. No stage chosen means all stages. */
export function filterEntries<T extends { serviceVersionId: string; stageName: string }>(
  entries: T[],
  filter: { stages: string[]; members: Set<string> | null },
): T[] {
  return entries.filter(
    (e) =>
      (filter.stages.length === 0 || filter.stages.includes(e.stageName)) &&
      (filter.members === null || filter.members.has(e.serviceVersionId)),
  );
}

/** Stage names in the order of the trains' stage windows, then the rest by name. */
export function stageOrder(windows: { stageName: string }[][], names: string[]): string[] {
  const known = [...new Set(windows.flat().map((w) => w.stageName))];
  const rest = [...new Set(names)].filter((n) => !known.includes(n)).sort();
  return [...known, ...rest];
}

export function monthOptions(date: string): { value: string; label: string }[] {
  const [year, month] = date.split('-').map(Number);
  const label = new Intl.DateTimeFormat('en', { timeZone: 'UTC', month: 'short', year: 'numeric' });
  return Array.from({ length: 19 }, (_, i) => {
    const time = Date.UTC(year, month - 7 + i, 1);
    return { value: format(time).slice(0, 7), label: label.format(time) };
  });
}

export interface CsvEntry {
  serviceVersionId: string;
  projectName: string;
  serviceName: string;
  version: string;
  stageName: string;
  state: string;
  plannedDate?: string;
  actualAt?: string;
  late: boolean;
}

function csvCell(value: string): string {
  // A spreadsheet runs a cell that starts like a formula; the quote makes it text.
  const safe = /^[=+\-@\t\r]/.test(value) ? `'${value}` : value;
  return /[",\r\n]/.test(safe) ? `"${safe.replaceAll('"', '""')}"` : safe;
}

export function csvOf(entries: CsvEntry[], trains: Map<string, { name: string }[]>): string {
  const rows = entries.map((e) => [
    e.projectName,
    e.serviceName,
    e.version,
    e.stageName,
    e.state,
    e.plannedDate ?? '',
    e.actualAt ?? '',
    e.late ? 'yes' : 'no',
    (trains.get(e.serviceVersionId) ?? []).map((t) => t.name).join('; '),
  ]);
  const head = 'Project,Service,Version,Stage,State,Planned,Actual,Late,Release trains';
  return [head, ...rows.map((r) => r.map(csvCell).join(','))].join('\r\n');
}
