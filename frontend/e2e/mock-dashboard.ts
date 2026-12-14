import type { Page } from '@playwright/test';

/** The main dashboard (DSH): trains and their members with stage status, in memory. */

export const TRAIN = '00000000-0000-4000-8000-000000004101';
export const TRAIN_EMPTY = '00000000-0000-4000-8000-000000004102';
export const TRAIN_OTHER_TENANT = '00000000-0000-4000-8000-000000004999';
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
];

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

export interface DashboardOptions {
  /** Direct dependencies per service version ID (`listDependencies`). Default: none. */
  dependencies?: Record<string, unknown[]>;
  /** Answer the dependencies of this service version with a problem response. */
  failingDependencies?: { versionId: string; status: number; traceId: string };
  /** Members per train ID. Default: `MEMBERS`. */
  members?: Record<string, unknown[]>;
  /** Answer the members of this train with a problem response. */
  failing?: { trainId: string; status: number; traceId: string };
}

/** Answers the train list and the members of a train. Unknown trains get 404 (another tenant's train is not found). */
export async function mockDashboard(page: Page, options: DashboardOptions = {}): Promise<void> {
  const members = options.members ?? MEMBERS;
  await page.route(/\/api\/v1\/service-versions\/([^/]+)\/dependencies(\?.*)?$/, (route) => {
    const versionId =
      /\/service-versions\/([^/]+)\/dependencies/.exec(route.request().url())?.[1] ?? '';
    const failing = options.failingDependencies;
    if (failing && failing.versionId === versionId) {
      const p = problem(failing.status, 'Request failed', failing.traceId);
      return route.fulfill({ status: p.status, contentType: p.contentType, json: p.json });
    }
    return route.fulfill({ json: { items: options.dependencies?.[versionId] ?? [] } });
  });
  await page.route(/\/api\/v1\/projects\/[^/]+\/trains(\?.*)?$/, (route) =>
    route.fulfill({ json: { items: TRAINS } }),
  );
  await page.route(/\/api\/v1\/trains\/([^/]+)\/members(\?.*)?$/, (route) => {
    const trainId = /\/trains\/([^/]+)\/members/.exec(route.request().url())?.[1] ?? '';
    if (options.failing && options.failing.trainId === trainId) {
      const p = problem(options.failing.status, 'Request failed', options.failing.traceId);
      return route.fulfill({ status: p.status, contentType: p.contentType, json: p.json });
    }
    const items = members[trainId];
    if (!items) {
      const p = problem(404, 'Not found', 'trace-mock');
      return route.fulfill({ status: p.status, contentType: p.contentType, json: p.json });
    }
    return route.fulfill({ json: { items } });
  });
}
