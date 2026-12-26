import { formatDate } from '../../shared/dates';
/** What one stage of one service version shows: `actual` when there is an actual date (a solid bar), `planned` with only a planned date (an outlined bar), `none` without dates. */
export interface StageCell {
  kind: 'actual' | 'planned' | 'none';
  /** The dates, each with its stage's name in front (REQ-DSH-003). */
  lines: string[];
}

/** The text and bar kind of one stage of one service version (REQ-DSH-001, REQ-DSH-003). */
export function stageCell(status: {
  stageName: string;
  plannedDate?: string;
  actualAt?: string;
  rolledBackAt?: string;
}): StageCell {
  const lines: string[] = [];
  if (status.plannedDate) lines.push(`planned ${formatDate(status.plannedDate)}`);
  if (status.actualAt) lines.push(`actual ${formatDate(utcDate(status.actualAt))}`);
  if (status.rolledBackAt) lines.push(`rolled back ${formatDate(utcDate(status.rolledBackAt))}`);
  const kind = status.actualAt ? 'actual' : status.plannedDate ? 'planned' : 'none';
  return { kind, lines };
}

/** The UTC calendar date of a timestamp, as the API stores it. */
function utcDate(timestamp: string): string {
  return new Date(timestamp).toISOString().slice(0, 10);
}

/**
 * The stages on screen, in the project's stage order (REQ-DSH-002). The URL
 * lists the names; with no known name in it, every stage is shown.
 */
export function selectedStages(param: string | null, available: string[]): string[] {
  const wanted = new Set((param ?? '').split(',').filter((name) => name !== ''));
  const chosen = available.filter((name) => wanted.has(name));
  return chosen.length > 0 ? chosen : available;
}

/** The URL value for the stage selection. Every stage selected means no parameter. */
export function stagesParam(selected: string[], available: string[]): string | undefined {
  const chosen = available.filter((name) => selected.includes(name));
  return chosen.length === available.length ? undefined : chosen.join(',');
}

/**
 * The id to show: the one in the URL, even when the list does not show it
 * (another tenant's train is answered by the API with 404, REQ-DSH-008), else
 * the first item of the list.
 */
export function pickId(items: { id: string }[], requested: string | undefined): string | undefined {
  return requested ?? items[0]?.id;
}
