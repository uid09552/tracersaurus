import type { Page } from '@playwright/test';

/** Versions, stage events and the staging board (T4.6), in memory. */

export const PROJECT = '00000000-0000-4000-8000-000000000001';
export const SERVICE = '00000000-0000-4000-8000-000000002001';
export const STAGES = [
  { id: '00000000-0000-4000-8000-000000001001', name: 'dev' },
  { id: '00000000-0000-4000-8000-000000001002', name: 'qa' },
  { id: '00000000-0000-4000-8000-000000001003', name: 'prod' },
];
export const V240 = '00000000-0000-4000-8000-000000003001';
export const V230 = '00000000-0000-4000-8000-000000003002';
export const V220 = '00000000-0000-4000-8000-000000003003';

interface MockEvent {
  id: string;
  serviceVersionId: string;
  stageId: string;
  kind: 'planned' | 'released' | 'skipped' | 'rolledBack';
  plannedDate?: string;
  actualAt?: string;
  reason?: string;
  supersedes?: string;
  supersededBy?: string;
  source: 'ci' | 'manual';
  recordedAt: string;
  recordedBy: { kind: 'user'; id: string; displayName: string };
}

interface MockVersion {
  id: string;
  version: string;
  releaseNotes?: string;
  tags: Record<string, string>;
  archived: boolean;
  etag: number;
}

const problem = (status: number, title: string, extra: object = {}) => ({
  status,
  contentType: 'application/problem+json',
  json: { type: 'about:blank', title, status, traceId: 'trace-mock', ...extra },
});
const audit = {
  createdAt: '2026-01-01T00:00:00Z',
  createdBy: { kind: 'user', id: 'user-1', displayName: 'Release Manager' },
};

export interface Versions {
  versions: MockVersion[];
  events: MockEvent[];
  /** Request bodies of writes, with method and path. */
  writes: { method: string; path: string; body: unknown }[];
  /** `Idempotency-Key` headers of the event posts. */
  keys: string[];
  /** The queries of the staging board reads. */
  boards: URLSearchParams[];
  /** Another editor changes the version: the next change with an old ETag gets 412. */
  changeElsewhere(versionId: string): void;
}

export const XSS_NOTES =
  '## 2.4.0\n\n<script>window.__xss = 1</script>\n\n<img src=x onerror="window.__xss = 2">\n\n[bad](javascript:window.__xss=3)\n\n* Adds **payouts**';

export async function mockVersions(page: Page): Promise<Versions> {
  let counter = 0;
  const at = (day: number) => `2027-01-${String(day).padStart(2, '0')}T10:00:00Z`;
  const person = { kind: 'user' as const, id: 'user-1', displayName: 'Release Manager' };
  const event = (
    partial: Partial<MockEvent> & Pick<MockEvent, 'serviceVersionId' | 'stageId' | 'kind'>,
  ) => {
    counter += 1;
    return {
      id: `00000000-0000-4000-8000-${String(900000 + counter).padStart(12, '0')}`,
      source: 'ci' as const,
      recordedAt: at(counter),
      recordedBy: person,
      ...partial,
    } satisfies MockEvent;
  };
  const state: Versions = {
    versions: [
      {
        id: V240,
        version: '2.4.0',
        releaseNotes: XSS_NOTES,
        tags: { commit: '4f2a9c1' },
        archived: false,
        etag: 1,
      },
      {
        id: V230,
        version: '2.3.0',
        releaseNotes: '## 2.3.0\n\nFixes.',
        tags: {},
        archived: false,
        etag: 1,
      },
      { id: V220, version: '2.2.0', tags: {}, archived: true, etag: 1 },
    ],
    events: [],
    writes: [],
    keys: [],
    boards: [],
    changeElsewhere(versionId) {
      const v = state.versions.find((x) => x.id === versionId);
      if (v) v.etag += 1;
    },
  };
  state.events.push(
    event({
      serviceVersionId: V240,
      stageId: STAGES[0].id,
      kind: 'released',
      actualAt: '2027-01-10T09:00:00Z',
    }),
    event({
      serviceVersionId: V240,
      stageId: STAGES[1].id,
      kind: 'planned',
      plannedDate: '2027-01-15',
    }),
    event({
      serviceVersionId: V230,
      stageId: STAGES[0].id,
      kind: 'released',
      actualAt: '2027-01-02T09:00:00Z',
    }),
    event({
      serviceVersionId: V230,
      stageId: STAGES[1].id,
      kind: 'released',
      actualAt: '2027-01-04T09:00:00Z',
    }),
  );

  const live = (versionId: string, stageId: string, keep: (e: MockEvent) => boolean = () => true) =>
    state.events
      .filter((e) => e.serviceVersionId === versionId && e.stageId === stageId && !e.supersededBy)
      .filter(keep)
      .sort((a, b) => b.recordedAt.localeCompare(a.recordedAt))[0];
  const stageStatus = (versionId: string) =>
    STAGES.map((s) => {
      const newest = live(versionId, s.id);
      // A rollback ends the release before it: the state stays `released`.
      const rolledBack = newest?.kind === 'rolledBack' ? newest : undefined;
      const e = rolledBack ? live(versionId, s.id, (x) => x.kind === 'released') : newest;
      return {
        stageId: s.id,
        stageName: s.name,
        requirement: s.name === 'prod' ? 'mandatory' : 'optional',
        state: e ? e.kind : 'notPlanned',
        ...(e?.plannedDate ? { plannedDate: e.plannedDate } : {}),
        ...(e?.actualAt ? { actualAt: e.actualAt } : {}),
        ...(rolledBack ? { rolledBackAt: rolledBack.actualAt } : {}),
      };
    });
  const view = (v: MockVersion) => {
    const prod = live(v.id, STAGES[2].id, (e) => e.kind !== 'rolledBack');
    return {
      id: v.id,
      serviceId: SERVICE,
      serviceName: 'payments',
      projectId: PROJECT,
      version: v.version,
      ...(v.releaseNotes ? { releaseNotes: v.releaseNotes } : {}),
      tags: v.tags,
      stages: stageStatus(v.id),
      ...(prod?.kind === 'released' && prod.actualAt ? { releasedAt: prod.actualAt } : {}),
      archived: v.archived,
      audit,
    };
  };
  const find = (url: string) => state.versions.find((v) => url.includes(v.id));
  const record = (route: {
    request(): { method(): string; url(): string; postDataJSON(): unknown };
  }) => {
    const r = route.request();
    if (r.method() !== 'GET') {
      let body: unknown = null;
      try {
        body = r.postDataJSON();
      } catch {
        body = null;
      }
      state.writes.push({ method: r.method(), path: new URL(r.url()).pathname, body });
    }
  };

  await page.route(/\/api\/v1\/services\/[0-9a-f-]+$/, (route) =>
    route.fulfill({
      headers: { ETag: '"1"' },
      json: { id: SERVICE, projectId: PROJECT, name: 'payments', tags: {}, archived: false, audit },
    }),
  );
  await page.route(/\/api\/v1\/projects\/[0-9a-f-]+\/stages(\?.*)?$/, (route) =>
    route.fulfill({
      json: {
        items: STAGES.map((s, i) => ({
          id: s.id,
          projectId: PROJECT,
          name: s.name,
          position: i,
          releaseOfRecord: s.name === 'prod',
          archived: false,
          audit,
        })),
      },
    }),
  );
  await page.route(/\/api\/v1\/services\/[0-9a-f-]+\/versions(\?.*)?$/, (route) => {
    const query = new URL(route.request().url()).searchParams;
    const all = query.get('includeArchived') === 'true';
    const eligible = state.versions.filter((v) => all || !v.archived);
    const from = Number(query.get('cursor') ?? '0');
    const limit = Number(query.get('limit') ?? '50');
    const more = from + limit < eligible.length;
    return route.fulfill({
      json: {
        items: eligible.slice(from, from + limit).map(view),
        ...(more ? { nextCursor: String(from + limit) } : {}),
      },
    });
  });
  await page.route(/\/api\/v1\/service-versions\/[0-9a-f-]+$/, async (route) => {
    record(route);
    const request = route.request();
    const v = find(request.url());
    if (!v) return route.fulfill(problem(404, 'Not found'));
    if (request.method() === 'PATCH') {
      if (request.headers()['if-match'] !== `"${v.etag}"`) {
        return route.fulfill(problem(412, 'Precondition failed'));
      }
      const body = request.postDataJSON() as Partial<MockVersion> & { archived?: boolean };
      if (body.releaseNotes !== undefined) v.releaseNotes = body.releaseNotes;
      if (body.tags !== undefined) v.tags = body.tags;
      if (body.archived !== undefined) v.archived = body.archived;
      v.etag += 1;
    }
    return route.fulfill({ headers: { ETag: `"${v.etag}"` }, json: view(v) });
  });
  await page.route(
    /\/api\/v1\/service-versions\/[0-9a-f-]+\/stage-events(\?.*)?$/,
    async (route) => {
      record(route);
      const request = route.request();
      const v = find(request.url());
      if (!v) return route.fulfill(problem(404, 'Not found'));
      if (request.method() === 'POST') {
        state.keys.push(request.headers()['idempotency-key'] ?? '');
        const body = request.postDataJSON() as Partial<MockEvent>;
        if (v.archived) return route.fulfill(problem(409, 'Conflict'));
        if (body.kind === 'skipped' && !body.reason) {
          return route.fulfill(
            problem(422, 'Unprocessable', {
              errors: [{ pointer: '/reason', message: 'a reason is required' }],
            }),
          );
        }
        const liveReleased = live(v.id, body.stageId ?? '');
        if (body.kind === 'rolledBack') {
          if (!body.reason) {
            return route.fulfill(
              problem(422, 'Unprocessable', {
                errors: [{ pointer: '/reason', message: 'a reason is required' }],
              }),
            );
          }
          if (liveReleased?.kind !== 'released' && !body.supersedes) {
            return route.fulfill(
              problem(409, 'Conflict', { detail: 'the version is not published to the stage' }),
            );
          }
        }
        if (body.kind === 'released' && liveReleased?.kind === 'released' && !body.supersedes) {
          return route.fulfill(
            problem(409, 'Conflict', { detail: 'the stage already has a release' }),
          );
        }
        const made = event({
          serviceVersionId: v.id,
          stageId: body.stageId ?? '',
          kind: body.kind ?? 'planned',
          ...(body.plannedDate ? { plannedDate: body.plannedDate } : {}),
          ...(body.kind === 'released' || body.kind === 'rolledBack'
            ? { actualAt: body.actualAt ?? '2027-02-01T08:00:00Z' }
            : {}),
          ...(body.reason ? { reason: body.reason } : {}),
          ...(body.supersedes ? { supersedes: body.supersedes } : {}),
          source: 'manual',
          recordedAt: `2027-02-01T08:00:00.${String(counter).padStart(3, '0')}Z`,
        });
        const old = state.events.find((e) => e.id === body.supersedes);
        if (old) old.supersededBy = made.id;
        state.events.push(made);
        return route.fulfill({ status: 201, json: made });
      }
      return route.fulfill({
        json: { items: state.events.filter((e) => e.serviceVersionId === v.id) },
      });
    },
  );
  await page.route(/\/api\/v1\/projects\/[0-9a-f-]+\/staging(\?.*)?$/, (route) => {
    const query = new URL(route.request().url()).searchParams;
    state.boards.push(query);
    const asOf = query.get('asOf');
    // On a past date archived versions always count, and there are no plans.
    const all = asOf !== null || query.get('includeArchived') === 'true';
    const eligible = state.versions.filter((v) => all || !v.archived);
    // Times compare to the second here: `10:00:00Z` sorts after `10:00:00.000001Z`.
    const by = (e: MockEvent) => !asOf || (e.actualAt ?? '') <= asOf;
    const cells = STAGES.map((s) => {
      const released = eligible
        .map((v) => ({ v, e: live(v.id, s.id, by) }))
        .filter((x) => x.e?.kind === 'released')
        .sort((a, b) => (b.e?.actualAt ?? '').localeCompare(a.e?.actualAt ?? ''))[0];
      const planned = eligible
        .map((v) => ({ v, e: live(v.id, s.id) }))
        .filter((x) => !asOf && x.e?.kind === 'planned')
        .sort((a, b) => (a.e?.plannedDate ?? '').localeCompare(b.e?.plannedDate ?? ''))[0];
      return {
        stageId: s.id,
        requirement: s.name === 'prod' ? 'mandatory' : 'optional',
        ...(released?.e
          ? {
              latestReleased: {
                serviceVersionId: released.v.id,
                version: released.v.version,
                actualAt: released.e.actualAt,
              },
            }
          : {}),
        ...(planned?.e
          ? {
              nextPlanned: {
                serviceVersionId: planned.v.id,
                version: planned.v.version,
                plannedDate: planned.e.plannedDate,
              },
            }
          : {}),
      };
    });
    return route.fulfill({
      json: {
        projectId: PROJECT,
        ...(asOf ? { asOf } : {}),
        stages: STAGES.map((s, i) => ({
          id: s.id,
          projectId: PROJECT,
          name: s.name,
          position: i,
          releaseOfRecord: s.name === 'prod',
          archived: false,
          audit,
        })),
        rows: [{ serviceId: SERVICE, serviceName: 'payments', cells }],
      },
    });
  });
  return state;
}
