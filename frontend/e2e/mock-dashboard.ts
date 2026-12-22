import type { Page } from '@playwright/test';

/** The main dashboard (DSH): trains and their members with stage status, in memory. */

export const TRAIN = '00000000-0000-4000-8000-000000004101';
export const TRAIN_EMPTY = '00000000-0000-4000-8000-000000004102';
export const TRAIN_OTHER_TENANT = '00000000-0000-4000-8000-000000004999';
export const TRAIN_NOV = '00000000-0000-4000-8000-000000004103';
export const TRAIN_OCT = '00000000-0000-4000-8000-000000004104';
export const PROJECT_ID = '00000000-0000-4000-8000-000000000001';
export const V_ORDERS = '00000000-0000-4000-8000-000000005001';
export const V_CART = '00000000-0000-4000-8000-000000005002';
export const V_PAYMENTS = '00000000-0000-4000-8000-000000005003';
export const V_IAM = '00000000-0000-4000-8000-000000005004';
export const PKG_LODASH = '00000000-0000-4000-8000-000000006001';

const audit = {
  createdAt: '2026-01-01T00:00:00Z',
  createdBy: { kind: 'user', id: 'user-1', displayName: 'Release Manager' },
};

export const TRAINS = [
  {
    id: TRAIN,
    projectId: '00000000-0000-4000-8000-000000000001',
    name: 'RTrain-2026.12',
    startDate: '2026-12-01',
    endDate: '2027-01-31',
    archived: false,
    audit,
  },
  {
    id: TRAIN_EMPTY,
    projectId: '00000000-0000-4000-8000-000000000001',
    name: 'RTrain-2027.01',
    startDate: '2027-01-01',
    endDate: '2027-02-28',
    archived: false,
    audit,
  },
  {
    id: TRAIN_NOV,
    projectId: '00000000-0000-4000-8000-000000000001',
    name: 'RTrain-2026.11',
    startDate: '2026-11-04',
    endDate: '2026-12-01',
    archived: false,
    audit,
  },
  {
    id: TRAIN_OCT,
    projectId: '00000000-0000-4000-8000-000000000001',
    name: 'RTrain-2026.10',
    startDate: '2026-10-01',
    endDate: '2026-11-03',
    archived: false,
    audit,
  },
];

/** A service version as `/trains/{id}/members` and `/service-versions/{id}` return it. */
export function versionOf(
  id: string,
  serviceName: string,
  version: string,
  stages: object[] = [],
  extra: object = {},
) {
  return {
    id,
    serviceId: `svc-${serviceName}`,
    serviceName,
    projectId: '00000000-0000-4000-8000-000000000001',
    version,
    tags: {},
    stages,
    archived: false,
    audit,
    ...extra,
  };
}

/** One stage status of a service version. */
export const stageOf = (stageName: string, extra: object = {}) => ({
  stageId: `stage-${stageName}`,
  stageName,
  requirement: 'optional',
  state: 'planned',
  ...extra,
});

const stage = (stageName: string, extra: object) => ({
  stageId: `stage-${stageName}`,
  stageName,
  requirement: 'optional',
  state: 'planned',
  ...extra,
});

/** One row per service version, with the stage status the API derives (REQ-TRN-006). */
export const MEMBERS: Record<string, unknown[]> = {
  [TRAIN]: [
    {
      id: V_ORDERS,
      serviceId: 'svc-orders',
      serviceName: 'orders',
      projectId: '00000000-0000-4000-8000-000000000001',
      version: '2.16.0',
      tags: {},
      stages: [
        stage('dev', { state: 'released', actualAt: '2026-12-02T09:00:00Z' }),
        stage('qa', { state: 'released', actualAt: '2026-12-09T09:00:00Z' }),
        stage('prod', { state: 'planned' }),
      ],
      archived: false,
      audit,
    },
    {
      id: V_CART,
      serviceId: 'svc-cart',
      serviceName: 'cart',
      projectId: '00000000-0000-4000-8000-000000000001',
      version: '1.2.0',
      tags: {},
      stages: [stage('prod', { state: 'planned', plannedDate: '2026-12-28' })],
      archived: false,
      audit,
    },
  ],
  [TRAIN_EMPTY]: [],
  [TRAIN_NOV]: [],
  [TRAIN_OCT]: [],
};

const problem = (status: number, title: string, traceId: string) => ({
  status,
  contentType: 'application/problem+json',
  json: { type: 'about:blank', title, status, traceId },
});

/** A dependency of a service version: a service version or a package, with `listDependencies` fields. */
export function serviceDep(
  owner: string,
  target: { id: string; name: string; version: string },
  source: 'manual' | 'sbom',
  hasChildren: boolean,
) {
  return {
    id: `dep-${owner}-${target.id}`,
    serviceVersionId: owner,
    source,
    hasChildren,
    target: {
      kind: 'serviceVersion',
      serviceVersionId: target.id,
      serviceId: `svc-${target.name}`,
      serviceName: target.name,
      projectId: '00000000-0000-4000-8000-000000000001',
      version: target.version,
    },
    audit,
  };
}

export function packageDep(
  owner: string,
  target: { id: string; name: string; version: string },
  source: 'manual' | 'sbom',
  hasChildren: boolean,
) {
  return {
    id: `dep-${owner}-${target.id}`,
    serviceVersionId: owner,
    source,
    hasChildren,
    target: {
      kind: 'package',
      packageId: target.id,
      key: `pkg:npm/${target.name}@${target.version}`,
      purl: `pkg:npm/${target.name}@${target.version}`,
      purlMissing: false,
      name: target.name,
      version: target.version,
    },
    audit,
  };
}

/**
 * A package that cross-product resolution (REQ-DEP-007) linked to a service
 * version (`resolvedServiceVersionId`), or marked `unresolved`.
 */
export function resolvedPackageDep(
  owner: string,
  target: { id: string; name: string; version: string },
  resolvedTo: string | undefined,
  hasChildren: boolean,
) {
  const dep = packageDep(owner, target, 'sbom', hasChildren);
  return {
    ...dep,
    target: {
      ...dep.target,
      purl: `pkg:generic/acme/${target.name}@${target.version}`,
      ...(resolvedTo ? { resolvedServiceVersionId: resolvedTo } : { unresolved: true }),
    },
  };
}

export interface DashboardOptions {
  /** Direct dependencies per service version ID (`listDependencies`). Default: none. */
  dependencies?: Record<string, unknown[]>;
  /** Answer the dependencies of this service version with a problem response. */
  failingDependencies?: { versionId: string; status: number; traceId: string };
  /** Service versions by ID, for `GET /service-versions/{id}` (dependency rows and details). */
  versions?: Record<string, unknown>;
  /** SBOMs by ID, for `GET /sboms/{id}` (the summary of the details panel). */
  sboms?: Record<string, unknown>;
  /** Members per train ID. Default: `MEMBERS`. */
  members?: Record<string, unknown[]>;
  /** Milestones per train ID, for the timeline. Default: none. */
  milestones?: Record<string, unknown[]>;
  stages?: string[];
  failingMilestones?: { trainId: string; status: number; traceId: string };
  timelineTruncated?: boolean;
  /** The project's trains. Default: `TRAINS`. */
  trains?: typeof TRAINS;
  /** Answer the train list with a problem response. */
  failingTrains?: { status: number; traceId: string };
  /** Answer the members of this train with a problem response. */
  failing?: { trainId: string; status: number; traceId: string };
}

/** What the mock saw: the trains created through the dialog. */
export interface DashboardMock {
  created: { name: string; body: unknown }[];
}

/**
 * Answers the train list (and creating a train), the members of a train, the
 * dependencies of a version and a version. Unknown trains get 404 (another
 * tenant's train is not found).
 */
export async function mockDashboard(
  page: Page,
  options: DashboardOptions = {},
): Promise<DashboardMock> {
  const members = { ...(options.members ?? MEMBERS) };
  const trains = [...(options.trains ?? TRAINS)];
  const mock: DashboardMock = { created: [] };
  const fail = (status: number, traceId: string, route: { fulfill(o: object): Promise<void> }) => {
    const p = problem(status, 'Request failed', traceId);
    return route.fulfill({ status: p.status, contentType: p.contentType, json: p.json });
  };

  await page.route(/\/api\/v1\/projects\/[^/]+\/stages(\?.*)?$/, (route) =>
    route.fulfill({
      json: { items: (options.stages ?? ['dev', 'qa', 'prod']).map((name) => ({ name })) },
    }),
  );
  await page.route(/\/api\/v1\/trains\/([^/]+)\/milestones(\?.*)?$/, (route) => {
    const trainId = /\/trains\/([^/]+)\/milestones/.exec(route.request().url())?.[1] ?? '';
    const failing = options.failingMilestones;
    if (failing?.trainId === trainId) return fail(failing.status, failing.traceId, route);
    return route.fulfill({ json: { items: options.milestones?.[trainId] ?? [] } });
  });
  await page.route(/\/api\/v1\/service-versions\/([^/]+)\/dependencies(\?.*)?$/, (route) => {
    const versionId =
      /\/service-versions\/([^/]+)\/dependencies/.exec(route.request().url())?.[1] ?? '';
    const failing = options.failingDependencies;
    if (failing && failing.versionId === versionId) {
      return fail(failing.status, failing.traceId, route);
    }
    return route.fulfill({ json: { items: options.dependencies?.[versionId] ?? [] } });
  });
  await page.route(/\/api\/v1\/sboms\/([^/?]+)$/, (route) => {
    const id = /\/sboms\/([^/?]+)/.exec(route.request().url())?.[1] ?? '';
    const found = options.sboms?.[id];
    return found ? route.fulfill({ json: found }) : fail(404, 'trace-mock', route);
  });
  await page.route(/\/api\/v1\/service-versions\/([^/]+)(\?.*)?$/, (route) => {
    const versionId = /\/service-versions\/([^/?]+)/.exec(route.request().url())?.[1] ?? '';
    const found =
      options.versions?.[versionId] ??
      Object.values(members)
        .flat()
        .find((m) => (m as { id: string }).id === versionId);
    return found ? route.fulfill({ json: found }) : fail(404, 'trace-mock', route);
  });
  await page.route(/\/api\/v1\/projects\/[^/]+\/trains(\?.*)?$/, (route) => {
    if (options.failingTrains) {
      return fail(options.failingTrains.status, options.failingTrains.traceId, route);
    }
    return route.fulfill({ json: { items: trains } });
  });
  await page.route(/\/api\/v1\/projects\/[^/]+\/trains\/[^/?]+$/, (route) => {
    if (route.request().method() !== 'PUT') return route.fallback();
    const name = decodeURIComponent(/\/trains\/([^/?]+)$/.exec(route.request().url())?.[1] ?? '');
    const body = route.request().postDataJSON() as { startDate: string; endDate: string };
    mock.created.push({ name, body });
    const train = {
      id: `00000000-0000-4000-8000-00000000${String(4200 + mock.created.length)}`,
      projectId: PROJECT_ID,
      name,
      startDate: body.startDate,
      endDate: body.endDate,
      archived: false,
      audit,
    };
    trains.push(train);
    members[train.id] = [];
    return route.fulfill({ status: 201, json: train });
  });
  await page.route(/\/api\/v1\/timeline\?/, (route) => {
    const query = new URL(route.request().url()).searchParams;
    const from = query.get('from') ?? '';
    const to = query.get('to') ?? '';
    const items = trains
      .filter((t) => t.startDate <= to && t.endDate >= from)
      .map((train) => {
        const windows: { stageId: string; stageName: string; from: string; to: string }[] = [];
        for (const member of (members[train.id] ?? []) as {
          stages: { stageName: string; plannedDate?: string; actualAt?: string }[];
        }[]) {
          for (const st of member.stages) {
            const date = st.actualAt ? st.actualAt.slice(0, 10) : st.plannedDate;
            if (!date) continue;
            const w = windows.find((x) => x.stageName === st.stageName);
            if (!w) {
              windows.push({
                stageId: st.stageName,
                stageName: st.stageName,
                from: date,
                to: date,
              });
            } else {
              if (date < w.from) w.from = date;
              if (date > w.to) w.to = date;
            }
          }
        }
        return { train, milestones: options.milestones?.[train.id] ?? [], stageWindows: windows };
      });
    return route.fulfill({ json: { items, truncated: options.timelineTruncated ?? false } });
  });
  await page.route(/\/api\/v1\/trains\/([^/]+)\/members(\?.*)?$/, (route) => {
    const trainId = /\/trains\/([^/]+)\/members/.exec(route.request().url())?.[1] ?? '';
    if (options.failing && options.failing.trainId === trainId) {
      return fail(options.failing.status, options.failing.traceId, route);
    }
    const items = members[trainId];
    return items ? route.fulfill({ json: { items } }) : fail(404, 'trace-mock', route);
  });
  return mock;
}
