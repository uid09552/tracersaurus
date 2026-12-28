import { formatDate } from '../../shared/dates';

export type EventKind = 'planned' | 'released' | 'skipped' | 'rolledBack';

export interface EventInfo {
  id: string;
  stageId: string;
  kind: EventKind;
  plannedDate?: string;
  actualAt?: string;
  reason?: string;
  supersedes?: string;
  supersededBy?: string;
  source?: string;
  recordedAt: string;
  recordedBy?: { displayName?: string };
}

export interface StageHistory {
  stageId: string;
  events: (EventInfo & { superseded: boolean })[];
}

/** The API leaves out trailing zeros, so the fraction is padded to compare. */
const sortable = (time: string) =>
  time.replace(/(?:\.(\d+))?Z$/, (_, fraction = '') => `.${fraction.padEnd(6, '0')}Z`);

const newestFirst = (a: EventInfo, b: EventInfo) =>
  sortable(b.recordedAt).localeCompare(sortable(a.recordedAt));

/** Events per stage in stage order, newest first, each marked when a later event replaced it. */
export function historyOf(
  events: readonly EventInfo[],
  stageOrder: readonly string[],
): StageHistory[] {
  return stageOrder.map((stageId) => ({
    stageId,
    events: events
      .filter((e) => e.stageId === stageId)
      .sort(newestFirst)
      .map((e) => ({ ...e, superseded: !!e.supersededBy })),
  }));
}

/** The event that counts for a stage: the newest one that nothing replaced. */
export function liveEvent(events: readonly EventInfo[], stageId: string): EventInfo | undefined {
  return events.filter((e) => e.stageId === stageId && !e.supersededBy).sort(newestFirst)[0];
}

/**
 * The event a correction replaces: a release or a rollback itself, because both
 * stay live; for a plan or a skip the event that counts for the stage.
 */
export function amendTarget(events: readonly EventInfo[], event: EventInfo): EventInfo {
  if (event.kind === 'released' || event.kind === 'rolledBack') return event;
  return liveEvent(events, event.stageId) ?? event;
}

/** The stage status fields that say whether a version counts there. */
export interface ReleaseStatus {
  state: string;
  /** Set while a released version is rolled back; `state` stays `released`. */
  rolledBackAt?: string;
}

/** Published: released to the stage and not rolled back from it. */
export function isPublished(s: ReleaseStatus): boolean {
  return s.state === 'released' && !s.rolledBackAt;
}

/** Whether the stage needs nothing more: published, or skipped. */
export function isDone(s: ReleaseStatus): boolean {
  return isPublished(s) || s.state === 'skipped';
}

export function statusLabel(s: ReleaseStatus): string {
  return s.rolledBackAt ? 'Rolled back' : stateLabel(s.state);
}

/**
 * The `actualAt` of a rollback from a date (`YYYY-MM-DD`) and time (`HH:MM`), both
 * UTC. Both blank, or today without a time, is left to the server, which records now.
 */
export function rollbackTime(
  date: string,
  time: string,
  now: Date,
): { actualAt?: string; error?: string } {
  const today = now.toISOString().slice(0, 10);
  const clock = time.trim();
  if (clock === '') {
    if (date === '' || date === today) return {};
    return { error: date > today ? FUTURE : 'Enter the time.' };
  }
  if (!/^([01]\d|2[0-3]):[0-5]\d$/.test(clock)) return { error: 'Enter the time as HH:MM.' };
  const actualAt = `${date || today}T${clock}:00Z`;
  return Date.parse(actualAt) > now.getTime() ? { error: FUTURE } : { actualAt };
}

const FUTURE = 'The time must not be in the future.';

/**
 * The `actualAt` of a release on the picked date (`YYYY-MM-DD`, UTC). Blank or
 * today is left to the server, which records now; another day is its midnight,
 * as `registerRelease` does.
 */
export function releasedAt(date: string, now: Date): string | undefined {
  return date === '' || date === now.toISOString().slice(0, 10) ? undefined : `${date}T00:00:00Z`;
}

export interface EventDraft {
  kind: EventKind;
  plannedDate?: string;
  reason?: string;
}

/** What is wrong with a stage event form, by field. The server checks the same rules. */
export function checkEvent(draft: EventDraft, amending: boolean): Record<string, string> {
  const problems: Record<string, string> = {};
  const reason = (draft.reason ?? '').trim();
  if (draft.kind === 'planned' && !draft.plannedDate) problems['plannedDate'] = 'Pick a date.';
  if (draft.kind === 'skipped' && reason === '') {
    problems['reason'] = 'Say why the stage is skipped.';
  } else if (draft.kind === 'rolledBack' && reason === '') {
    problems['reason'] = 'Say why the version is rolled back.';
  } else if (amending && reason === '') {
    problems['reason'] = 'Say why the event is corrected.';
  }
  if ((draft.reason ?? '').length > 1000) {
    problems['reason'] = 'The reason must be at most 1000 characters.';
  }
  return problems;
}

export function stateLabel(state: string): string {
  switch (state) {
    case 'released':
      return 'Released';
    case 'planned':
      return 'Planned';
    case 'skipped':
      return 'Skipped';
    default:
      return 'Not planned';
  }
}

/** The note of a rolled back stage, for tooltips; nothing for any other stage. */
export function rolledBackNote(s: { rolledBackAt?: string }): string | undefined {
  return s.rolledBackAt ? `rolled back ${formatDate(s.rolledBackAt)}` : undefined;
}

/** The chip of one stage in a table: muted, with a note, when rolled back. */
export function stageBadge(
  s: ReleaseStatus & { stageName: string },
): string | { text: string; muted: string } {
  const text = `${s.stageName}: ${statusLabel(s)}`;
  const muted = rolledBackNote(s);
  return muted ? { text, muted } : text;
}

const PLACES: [RegExp, string][] = [
  [/^\/$/, 'Dashboard'],
  [/^\/services$/, 'Services'],
  [/^\/search$/, 'Search'],
  [/^\/calendar$/, 'Calendar'],
  [/^\/releases$/, 'Releases'],
  [/^\/settings$/, 'Settings'],
  [/^\/projects$/, 'Projects'],
  [/^\/projects\/[^/]+$/, 'Project'],
  [/^\/projects\/[^/]+\/staging$/, 'Staging board'],
  [/^\/projects\/[^/]+\/trains$/, 'Release trains'],
  [/^\/projects\/[^/]+\/trains\/[^/]+$/, 'Release train'],
  [/^\/projects\/[^/]+\/services\/[^/]+$/, 'Service'],
  [/^\/projects\/[^/]+\/services\/[^/]+\/versions$/, 'Versions'],
  [/^\/projects\/[^/]+\/versions\/[^/]+$/, 'previous version'],
];

/** What the back link calls the page at `url`, or null when it is not a page to go back to. */
export function backLabel(url: string): string | null {
  const [path, query = ''] = url.split('?');
  if (path === '/search' && new URLSearchParams(query).get('tab') === 'explore') return 'Explore';
  return PLACES.find(([pattern]) => pattern.test(path))?.[1] ?? null;
}
