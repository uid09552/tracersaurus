import type { Page } from '@playwright/test';

/** `GET /packages`, `/packages/{id}` and `/packages/{id}/dependents` (T8.1, T8.2), in memory. */

const ORDERS = '00000000-0000-4000-8000-0000000000a1';
const CART = '00000000-0000-4000-8000-0000000000a2';
const PROJECT = '00000000-0000-4000-8000-000000000001';
export const PROD_STAGE = '00000000-0000-4000-8000-0000000000c1';

export const LODASH = {
  id: '00000000-0000-4000-8000-0000000000b1',
  key: 'pkg:npm/lodash@4.17.21',
  purl: 'pkg:npm/lodash@4.17.21',
  purlMissing: false,
  type: 'npm',
  name: 'lodash',
  version: '4.17.21',
  licenses: ['MIT'],
  tags: { source: 'github' },
  dependentCount: 2,
};

export const LODASH_OLD = {
  ...LODASH,
  id: '00000000-0000-4000-8000-0000000000b2',
  key: 'pkg:npm/lodash@4.17.15',
  purl: 'pkg:npm/lodash@4.17.15',
  version: '4.17.15',
  licenses: [],
  tags: {},
  dependentCount: 0,
};

const ref = (id: string, serviceName: string, version: string) => ({
  kind: 'serviceVersion',
  serviceVersionId: id,
  serviceId: `svc-${serviceName}`,
  serviceName,
  projectId: PROJECT,
  version,
});

const stages = [
  { stageId: 's1', stageName: 'dev', requirement: 'mandatory', state: 'released' },
  { stageId: 's2', stageName: 'qa', requirement: 'mandatory', state: 'planned' },
];

const DIRECT = [
  {
    serviceVersion: ref(ORDERS, 'orders', '3.4.0'),
    projectName: 'shop',
    direct: true,
    stages,
  },
  {
    serviceVersion: ref(CART, 'cart', '2.0.0'),
    projectName: 'shop',
    direct: true,
    stages,
  },
];

const INDIRECT = {
  serviceVersion: ref('00000000-0000-4000-8000-0000000000a3', 'checkout', '1.0.0'),
  projectName: 'shop',
  direct: false,
  path: ['checkout 1.0.0', 'cart 2.0.0', 'lodash 4.17.21'],
  stages,
};

export interface Packages {
  /** The `transitive` flag of every dependents request. */
  transitive: (string | null)[];
  /** `stageId` and `asOf` of every dependents request. */
  filters: { stageId: string | null; asOf: string | null }[];
  /** Every tag update: the `If-Match` header and the body. */
  updates: { ifMatch: string | null; body: unknown }[];
}

export async function mockPackages(
  page: Page,
  options: { archivedHidden?: number; conflict?: boolean } = {},
): Promise<Packages> {
  const state: Packages = { transitive: [], filters: [], updates: [] };
  let tags: Record<string, string> = { ...LODASH.tags };
  let revision = 1;
  await page.route(/\/api\/v1\/packages(\/.*)?(\?.*)?$/, async (route) => {
    const url = new URL(route.request().url());
    const path = url.pathname.replace('/api/v1/packages', '');
    if (path === '') {
      const q = (url.searchParams.get('q') ?? '').toLowerCase();
      const items = [LODASH, LODASH_OLD].filter((p) => p.key.includes(q));
      return route.fulfill({ json: { items } });
    }
    const [, id, tail] = path.split('/');
    const found = [LODASH, LODASH_OLD].find((p) => p.id === id);
    if (!found) return route.fulfill({ status: 404, json: { title: 'Not found', status: 404 } });
    if (tail === 'dependents') {
      const transitive = url.searchParams.get('transitive');
      state.transitive.push(transitive);
      state.filters.push({
        stageId: url.searchParams.get('stageId'),
        asOf: url.searchParams.get('asOf'),
      });
      const items =
        found.id === LODASH.id ? (transitive === 'true' ? [...DIRECT, INDIRECT] : DIRECT) : [];
      return route.fulfill({
        json: {
          items,
          truncated: false,
          ...(options.archivedHidden ? { archivedHidden: options.archivedHidden } : {}),
        },
      });
    }
    if (route.request().method() === 'PATCH') {
      const body = route.request().postDataJSON() as { tags: Record<string, string> };
      const ifMatch = route.request().headers()['if-match'] ?? null;
      state.updates.push({ ifMatch, body });
      if (options.conflict) {
        return route.fulfill({ status: 412, json: { title: 'Precondition failed', status: 412 } });
      }
      tags = body.tags;
      revision += 1;
      return route.fulfill({
        headers: { ETag: `"${revision}"` },
        json: { ...found, tags },
      });
    }
    return route.fulfill({
      headers: { ETag: `"${revision}"` },
      json: found.id === LODASH.id ? { ...found, tags } : found,
    });
  });
  await page.route(/\/api\/v1\/projects\/[0-9a-f-]+\/stages(\?.*)?$/, (route) =>
    route.fulfill({ json: { items: [{ id: PROD_STAGE, name: 'prod' }] } }),
  );
  return state;
}
