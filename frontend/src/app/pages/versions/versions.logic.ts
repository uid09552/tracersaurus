export type EventKind = 'planned' | 'released' | 'skipped';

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

/** Events per stage in stage order, newest first, each marked when a later event replaced it. */
export function historyOf(
  events: readonly EventInfo[],
  stageOrder: readonly string[],
): StageHistory[] {
  return stageOrder.map((stageId) => ({
    stageId,
    events: events
      .filter((e) => e.stageId === stageId)
      .sort((a, b) => b.recordedAt.localeCompare(a.recordedAt))
      .map((e) => ({ ...e, superseded: !!e.supersededBy })),
  }));
}

/** The event that counts for a stage: the newest one that nothing replaced. */
export function liveEvent(events: readonly EventInfo[], stageId: string): EventInfo | undefined {
  return events
    .filter((e) => e.stageId === stageId && !e.supersededBy)
    .sort((a, b) => b.recordedAt.localeCompare(a.recordedAt))[0];
}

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
