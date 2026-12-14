import type { Page } from '@playwright/test';

/** Release trains, members and milestones (T4.11), in memory. */

export const PROJECT = '00000000-0000-4000-8000-000000000001';
export const PAYMENTS = '00000000-0000-4000-8000-000000002001';
export const ORDERS = '00000000-0000-4000-8000-000000002002';
export const P240 = '00000000-0000-4000-8000-000000003001';
export const P230 = '00000000-0000-4000-8000-000000003002';
export const O120 = '00000000-0000-4000-8000-000000003011';
export const SPRING = '00000000-0000-4000-8000-000000004001';

interface MockTrain {
  id: string;
  name: string;
  description?: string;
  startDate: string;
  endDate: string;
  archived: boolean;
  etag: number;
  members: string[];
  milestones: MockMilestone[];
}
interface MockMilestone {
  id: string;
  name: string;
  kind?: string;
  plannedDate: string;
  reachedAt?: string;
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

const SERVICES = [
  { id: PAYMENTS, name: 'payments' },
  { id: ORDERS, name: 'orders' },
];
const VERSIONS = [
  { id: P240, serviceId: PAYMENTS, serviceName: 'payments', version: '2.4.0' },
  { id: P230, serviceId: PAYMENTS, serviceName: 'payments', version: '2.3.0' },
  { id: O120, serviceId: ORDERS, serviceName: 'orders', version: '1.2.0' },
];

export interface Trains {
  trains: MockTrain[];
  /** Request bodies of writes, with method and path. */
  writes: { method: string; path: string; body: unknown }[];
  /** Another editor changes the train: the next change with an old ETag gets 412. */
  changeElsewhere(trainId: string): void;
}

export async function mockTrains(page: Page): Promise<Trains> {
  let counter = 0;
  const state: Trains = {
    trains: [
      {
        id: SPRING,
        name: 'Spring',
        description: 'Spring train',
        startDate: '2027-02-01',
        endDate: '2027-03-31',
        archived: false,
        etag: 1,
        members: [P230],
        milestones: [
          { id: 'm1', name: 'Code freeze', kind: 'code-freeze', plannedDate: '2027-03-01' },
        ],
      },
    ],
    writes: [],
    changeElsewhere(trainId) {
      const t = state.trains.find((x) => x.id === trainId);
      if (t) t.etag += 1;
    },
  };
  const trainView = (t: MockTrain) => ({
    id: t.id,
    projectId: PROJECT,
    name: t.name,
    ...(t.description ? { description: t.description } : {}),
    startDate: t.startDate,
    endDate: t.endDate,
    archived: t.archived,
    audit,
  });
  const milestoneView = (t: MockTrain, m: MockMilestone) => ({
    id: m.id,
    trainId: t.id,
    name: m.name,
    ...(m.kind ? { kind: m.kind } : {}),
    plannedDate: m.plannedDate,
    state: m.reachedAt ? 'reached' : 'open',
    ...(m.reachedAt ? { reachedAt: m.reachedAt } : {}),
    late: !m.reachedAt && m.plannedDate < '2027-02-15',
    audit,
  });
  const memberView = (id: string) => {
    const v = VERSIONS.find((x) => x.id === id) ?? VERSIONS[0];
    return {
      id: v.id,
      serviceId: v.serviceId,
      serviceName: v.serviceName,
      projectId: PROJECT,
      version: v.version,
      tags: {},
      stages: [
        {
          stageId: 's1',
          stageName: 'dev',
          requirement: 'optional',
          state: 'released',
          actualAt: '2027-01-04T09:00:00Z',
        },
        {
          stageId: 's2',
          stageName: 'prod',
          requirement: 'mandatory',
          state: 'planned',
          plannedDate: '2027-02-10',
        },
      ],
      archived: false,
      audit,
    };
  };
  const byId = (url: string) => state.trains.find((t) => url.includes(t.id));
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

  await page.route(/\/api\/v1\/projects\/[0-9a-f-]+\/services(\?.*)?$/, (route) =>
    route.fulfill({
      json: {
        items: SERVICES.map((s) => ({
          id: s.id,
          projectId: PROJECT,
          name: s.name,
          tags: {},
          archived: false,
          audit,
        })),
      },
    }),
  );
  await page.route(/\/api\/v1\/services\/[0-9a-f-]+\/versions(\?.*)?$/, (route) => {
    const id = route.request().url().split('/services/')[1].split('/')[0];
    return route.fulfill({
      json: { items: VERSIONS.filter((v) => v.serviceId === id).map((v) => memberView(v.id)) },
    });
  });
  await page.route(/\/api\/v1\/projects\/[0-9a-f-]+\/trains(\?.*)?$/, (route) => {
    const all = new URL(route.request().url()).searchParams.get('includeArchived') === 'true';
    return route.fulfill({
      json: { items: state.trains.filter((t) => all || !t.archived).map(trainView) },
    });
  });
  await page.route(/\/api\/v1\/projects\/[0-9a-f-]+\/trains\/[^/?]+$/, async (route) => {
    record(route);
    const name = decodeURIComponent(route.request().url().split('/trains/')[1]);
    const body = route.request().postDataJSON() as Partial<MockTrain>;
    if (state.trains.some((t) => t.name === name)) return route.fulfill(problem(409, 'Conflict'));
    if ((body.endDate ?? '') < (body.startDate ?? '')) {
      return route.fulfill(
        problem(422, 'Unprocessable', {
          errors: [{ pointer: '/endDate', message: 'not before the start date' }],
        }),
      );
    }
    counter += 1;
    const made: MockTrain = {
      id: `00000000-0000-4000-8000-${String(400100 + counter).padStart(12, '0')}`,
      name,
      ...(body.description ? { description: body.description } : {}),
      startDate: body.startDate ?? '',
      endDate: body.endDate ?? '',
      archived: false,
      etag: 1,
      members: [],
      milestones: [],
    };
    state.trains.push(made);
    return route.fulfill({ status: 201, headers: { ETag: '"1"' }, json: trainView(made) });
  });
  await page.route(/\/api\/v1\/trains\/[0-9a-f-]+$/, async (route) => {
    record(route);
    const request = route.request();
    const t = byId(request.url());
    if (!t) return route.fulfill(problem(404, 'Not found'));
    if (request.method() === 'PATCH') {
      if (request.headers()['if-match'] !== `"${t.etag}"`) {
        return route.fulfill(problem(412, 'Precondition failed'));
      }
      const body = request.postDataJSON() as Partial<MockTrain>;
      if (body.startDate !== undefined) t.startDate = body.startDate;
      if (body.endDate !== undefined) t.endDate = body.endDate;
      if (body.description !== undefined) t.description = body.description;
      if (body.archived !== undefined) t.archived = body.archived;
      t.etag += 1;
    }
    return route.fulfill({ headers: { ETag: `"${t.etag}"` }, json: trainView(t) });
  });
  await page.route(/\/api\/v1\/trains\/[0-9a-f-]+\/members$/, (route) => {
    const t = byId(route.request().url());
    return route.fulfill({ json: { items: (t?.members ?? []).map(memberView) } });
  });
  await page.route(/\/api\/v1\/trains\/[0-9a-f-]+\/members\/[0-9a-f-]+$/, (route) => {
    record(route);
    const request = route.request();
    const t = byId(request.url());
    const versionId = request.url().split('/members/')[1];
    const version = VERSIONS.find((v) => v.id === versionId);
    if (!t || !version) return route.fulfill(problem(404, 'Not found'));
    if (request.method() === 'DELETE') {
      t.members = t.members.filter((m) => m !== versionId);
      return route.fulfill({ status: 204 });
    }
    if (t.archived)
      return route.fulfill(problem(409, 'Conflict', { detail: 'the train is archived' }));
    const same = t.members.find(
      (m) => VERSIONS.find((v) => v.id === m)?.serviceId === version.serviceId,
    );
    if (same && same !== versionId) {
      return route.fulfill(
        problem(409, 'Conflict', { detail: 'the train has another version of this service' }),
      );
    }
    const added = !t.members.includes(versionId);
    if (added) t.members.push(versionId);
    return route.fulfill({ status: added ? 201 : 200, json: memberView(versionId) });
  });
  await page.route(/\/api\/v1\/trains\/[0-9a-f-]+\/milestones$/, (route) => {
    const t = byId(route.request().url());
    return route.fulfill({
      json: { items: (t?.milestones ?? []).map((m) => milestoneView(t as MockTrain, m)) },
    });
  });
  await page.route(/\/api\/v1\/trains\/[0-9a-f-]+\/milestones\/[^/?]+$/, (route) => {
    record(route);
    const request = route.request();
    const t = byId(request.url());
    if (!t) return route.fulfill(problem(404, 'Not found'));
    const name = decodeURIComponent(request.url().split('/milestones/')[1]);
    if (request.method() === 'DELETE') {
      t.milestones = t.milestones.filter((m) => m.name !== name);
      return route.fulfill({ status: 204 });
    }
    const body = request.postDataJSON() as { kind?: string; plannedDate: string };
    const found = t.milestones.find((m) => m.name === name);
    if (found) {
      found.plannedDate = body.plannedDate;
      found.kind = body.kind;
      return route.fulfill({ json: milestoneView(t, found) });
    }
    counter += 1;
    const made = { id: `m${100 + counter}`, name, kind: body.kind, plannedDate: body.plannedDate };
    t.milestones.push(made);
    return route.fulfill({ status: 201, json: milestoneView(t, made) });
  });
  await page.route(/\/api\/v1\/trains\/[0-9a-f-]+\/milestones\/[^/]+\/reached$/, (route) => {
    record(route);
    const request = route.request();
    const t = byId(request.url());
    const name = decodeURIComponent(request.url().split('/milestones/')[1].split('/')[0]);
    const m = t?.milestones.find((x) => x.name === name);
    if (!t || !m) return route.fulfill(problem(404, 'Not found'));
    m.reachedAt = '2027-02-20T10:00:00Z';
    return route.fulfill({ json: milestoneView(t, m) });
  });
  return state;
}
