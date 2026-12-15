import type { Page } from '@playwright/test';

/** `GET /service-versions/{id}/dependents` (T8.2), in memory. */

const PROJECT = '00000000-0000-4000-8000-000000000001';
const stages = [
  { stageId: 's1', stageName: 'dev', requirement: 'mandatory', state: 'released' },
  { stageId: 's2', stageName: 'qa', requirement: 'mandatory', state: 'planned' },
];
const ref = (id: string, serviceName: string, version: string) => ({
  kind: 'serviceVersion',
  serviceVersionId: id,
  serviceId: `svc-${serviceName}`,
  serviceName,
  projectId: PROJECT,
  version,
});

const DIRECT = [
  {
    serviceVersion: ref('00000000-0000-4000-8000-0000000000d1', 'orders', '3.4.0'),
    projectName: 'shop',
    direct: true,
    stages,
  },
];
const INDIRECT = {
  serviceVersion: ref('00000000-0000-4000-8000-0000000000d2', 'web', '9.0.0'),
  projectName: 'shop',
  direct: false,
  path: ['web 9.0.0', 'orders 3.4.0', 'payments 2.4.0'],
  stages,
};

export interface Dependents {
  transitive: (string | null)[];
}

export async function mockDependents(
  page: Page,
  options: { none?: boolean; archivedHidden?: number; fail?: boolean } = {},
): Promise<Dependents> {
  const state: Dependents = { transitive: [] };
  await page.route(/\/api\/v1\/service-versions\/[^/]+\/dependents(\?.*)?$/, async (route) => {
    const transitive = new URL(route.request().url()).searchParams.get('transitive');
    state.transitive.push(transitive);
    if (options.fail) {
      return route.fulfill({
        status: 503,
        contentType: 'application/problem+json',
        json: { title: 'Service unavailable', status: 503, traceId: 'trace-88' },
      });
    }
    const items = options.none ? [] : transitive === 'true' ? [...DIRECT, INDIRECT] : DIRECT;
    return route.fulfill({
      json: {
        items,
        truncated: false,
        ...(options.archivedHidden ? { archivedHidden: options.archivedHidden } : {}),
      },
    });
  });
  return state;
}
