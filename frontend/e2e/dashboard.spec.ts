import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend, type Scenario } from './mock-backend';
import {
  PKG_LODASH,
  PROJECT_ID,
  TRAIN,
  TRAIN_EMPTY,
  TRAIN_NOV,
  TRAIN_OTHER_TENANT,
  V_IAM,
  V_ORDERS,
  V_PAYMENTS,
  MEMBERS,
  TRAINS,
  mockDashboard,
  packageDep,
  resolvedPackageDep,
  serviceDep,
  stageOf,
  versionOf,
  type DashboardOptions,
} from './mock-dashboard';

/** The dashboards of docs/requirements/dashboard.md (REQ-DSH-001 to 027). */

const user: Scenario = { roles: ['user'], projects: [{ name: 'shop', labels: [] }] };
const viewer: Scenario = { roles: ['viewer'], projects: [{ name: 'shop', labels: [] }] };

const dashboard = (train: string, extra = '') =>
  `/?project=${PROJECT_ID}&train=${train}${extra ? `&${extra}` : ''}`;
const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);
const row = (page: Page, service: string) =>
  page.locator(`[data-testid="dashboard-row"][data-service="${service}"]`);
const bar = (page: Page, service: string, stage: string) =>
  row(page, service).locator(`[data-testid="stage-bar"][data-stage="${stage}"]`);
const header = (page: Page, el: string) =>
  byId(page, el).evaluate((e) => (e as unknown as { header: string }).header);

async function open(page: Page, scenario: Scenario, path: string, options: DashboardOptions = {}) {
  await mockBackend(page, scenario);
  const mock = await mockDashboard(page, options);
  await page.goto(path);
  return mock;
}

const payments = { id: V_PAYMENTS, name: 'payments', version: '3.8.1' };
const iam = { id: V_IAM, name: 'iam', version: '1.0.0' };
const orders = { id: V_ORDERS, name: 'orders', version: '2.16.0' };
const lodash = { id: PKG_LODASH, name: 'lodash', version: '4.17.21' };

const versions = {
  [V_PAYMENTS]: versionOf(V_PAYMENTS, 'payments', '3.8.1', [
    stageOf('dev', { state: 'released', actualAt: '2026-12-04T09:00:00Z' }),
  ]),
  [V_IAM]: versionOf(V_IAM, 'iam', '1.0.0', []),
};

test.describe('main dashboard', () => {
  test('REQ-DSH-001: each service version is in its stage bars', async ({ page }) => {
    await open(page, user, dashboard(TRAIN));

    await expect(row(page, 'orders').locator('[data-testid="row-version"]')).toHaveText('2.16.0');
    await expect(bar(page, 'orders', 'dev')).toHaveAttribute('data-kind', 'actual');
    await expect(bar(page, 'orders', 'qa')).toHaveAttribute('data-kind', 'actual');
    await expect(bar(page, 'cart', 'prod')).toHaveAttribute('data-kind', 'planned');
    await expect(bar(page, 'cart', 'prod')).toContainText('planned 28-12-2026');
  });

  test('REQ-DSH-002: only the selected stages are in the timeline', async ({ page }) => {
    await open(page, user, dashboard(TRAIN, 'stages=prod'));

    await expect(byId(page, 'stage-band')).toHaveCount(1);
    await expect(byId(page, 'stage-band')).toHaveAttribute('data-stage', 'prod');
    await expect(byId(page, 'stage-bar').first()).toHaveAttribute('data-stage', 'prod');
    await expect(page.locator('[data-testid="stage-bar"][data-stage="dev"]')).toHaveCount(0);
    await expect(page).toHaveURL(/[?&]stages=prod(&|$)/);
  });

  test('REQ-DSH-003: planned and actual dates are shown separately, each with its stage', async ({
    page,
  }) => {
    await open(page, user, dashboard(TRAIN), {
      members: {
        [TRAIN]: [
          versionOf(V_ORDERS, 'orders', '2.16.0', [
            stageOf('qa', {
              state: 'released',
              plannedDate: '2026-12-20',
              actualAt: '2026-12-22T10:00:00Z',
            }),
          ]),
        ],
      },
    });
    await page.getByText('Stage dates as a table').click();

    const qa = page.locator('[data-testid="dates-row"][data-service="orders"] td[data-stage="qa"]');
    await expect(qa).toContainText('planned 20-12-2026');
    await expect(qa).toContainText('actual 22-12-2026');
    // No date outside a stage column: the name and version cells never show a date.
    await expect(
      page
        .locator('[data-testid="dates-row"] td:not([data-stage])')
        .filter({ hasText: /planned|actual/ }),
    ).toHaveCount(0);
    await expect(bar(page, 'orders', 'qa')).toContainText(
      'qa: planned 20-12-2026, actual 22-12-2026',
    );
  });

  test('REQ-DSH-004: selecting a row opens its details and puts the version in the URL', async ({
    page,
  }) => {
    await open(page, user, dashboard(TRAIN));

    await row(page, 'orders').locator('[data-testid="row-select"]').click();

    const details = byId(page, 'details');
    await expect(details).toContainText('orders');
    await expect(details).toContainText('2.16.0');
    await expect(page).toHaveURL(new RegExp(`[?&]version=${V_ORDERS}(&|$)`));
  });

  test('REQ-DSH-005: a viewer sees no create control, a user does', async ({ page }) => {
    await open(page, viewer, dashboard(TRAIN));
    await expect(row(page, 'orders')).toBeVisible();
    await expect(byId(page, 'new-release')).toHaveCount(0);
    await expect(byId(page, 'new-train')).toHaveCount(0);

    await open(page, user, dashboard(TRAIN));
    await expect(byId(page, 'new-release')).toHaveCount(1);
  });

  test('REQ-DSH-006: a train without services shows the empty state', async ({ page }) => {
    await open(page, user, dashboard(TRAIN_EMPTY));

    await expect(byId(page, 'empty-state')).toBeVisible();
    await expect
      .poll(() => header(page, 'empty-state'))
      .toBe('No services in this release train yet');
  });

  test('REQ-DSH-007: a failed load shows the trace ID', async ({ page }) => {
    await open(page, user, dashboard(TRAIN), {
      failing: { trainId: TRAIN, status: 500, traceId: 'abc123' },
    });

    await expect(byId(page, 'error-trace-id')).toContainText('abc123');
    await expect(byId(page, 'release-grid')).toHaveCount(0);
  });

  test("REQ-DSH-008: another tenant's train shows no release data", async ({ page }) => {
    await open(page, user, dashboard(TRAIN_OTHER_TENANT));

    await expect(byId(page, 'error-state')).toBeVisible();
    await expect(byId(page, 'release-grid')).toHaveCount(0);
    await expect(page.getByText('orders')).toHaveCount(0);
  });

  test('the dashboard passes the WCAG 2.2 AA axe check (DESIGN.md)', async ({ page }) => {
    await open(page, user, dashboard(TRAIN, `version=${V_ORDERS}`), {
      dependencies: { [V_ORDERS]: [serviceDep(V_ORDERS, payments, 'manual', false)] },
      versions,
    });
    await expect(byId(page, 'release-grid')).toBeVisible();
    await expect(byId(page, 'graph')).toHaveAttribute('data-nodes', /orders/);

    const result = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
      .analyze();
    expect(result.violations.map((v) => `${v.id}: ${v.help}`)).toEqual([]);
  });
});

test.describe('empty dashboard', () => {
  test('REQ-DSH-013: a user without projects can create one', async ({ page }) => {
    await open(page, { roles: ['user'], projects: [] }, '/');

    await expect.poll(() => header(page, 'empty-state')).toBe('No projects yet');
    await byId(page, 'empty-state').getByRole('button', { name: 'New project' }).click();

    // `?new=1` opens the form and is removed from the address again.
    await expect(page).toHaveURL(/\/projects$/);
    await expect(page.locator('[data-testid="project-name"] input')).toBeVisible();
  });

  test('REQ-DSH-014: a user without trains can create one from the dashboard', async ({ page }) => {
    const mock = await open(page, user, `/?project=${PROJECT_ID}`, { trains: [] });

    await expect.poll(() => header(page, 'empty-state')).toBe('No release trains yet');
    await byId(page, 'empty-state').getByRole('button', { name: 'New release train' }).click();
    await page.locator('[data-testid="train-name"] input').fill('RTrain-2026.12');
    await page.locator('[data-testid="train-start"] input').fill('2026/12/01');
    await page.locator('[data-testid="train-end"] input').fill('2027/01/31');
    await byId(page, 'save-train').click();

    await expect(page).toHaveURL(/[?&]train=00000000-0000-4000-8000-0000000042/);
    await expect(byId(page, 'overview-train')).toHaveText('RTrain-2026.12');
    expect(mock.created).toEqual([
      { name: 'RTrain-2026.12', body: { startDate: '2026-12-01', endDate: '2027-01-31' } },
    ]);
  });

  test('REQ-DSH-015: a train without services offers to add some', async ({ page }) => {
    await open(page, user, dashboard(TRAIN_EMPTY));

    await byId(page, 'empty-state').getByRole('button', { name: 'Add service versions' }).click();

    await expect(page).toHaveURL(new RegExp(`/projects/${PROJECT_ID}/trains/${TRAIN_EMPTY}`));
  });

  test('REQ-DSH-016: a viewer sees the empty states without actions', async ({ page }) => {
    await open(page, viewer, `/?project=${PROJECT_ID}`, { trains: [] });

    await expect.poll(() => header(page, 'empty-state')).toBe('No release trains yet');
    await expect(byId(page, 'empty-state').getByRole('button')).toHaveCount(0);
    await expect
      .poll(() =>
        byId(page, 'empty-state').evaluate(
          (e) => (e as unknown as { description: string }).description,
        ),
      )
      .toBe('Ask a user of your tenant to create one');
  });
});

test.describe('release table tree and timeline', () => {
  const tree: DashboardOptions = {
    dependencies: {
      [V_ORDERS]: [
        serviceDep(V_ORDERS, payments, 'manual', true),
        serviceDep(V_ORDERS, iam, 'manual', false),
        packageDep(V_ORDERS, lodash, 'sbom', false),
      ],
    },
    versions,
  };
  const toggle = (page: Page, service: string, depth = 0) =>
    page
      .locator(`[data-testid="dashboard-row"][data-service="${service}"][data-depth="${depth}"]`)
      .locator('[data-testid="row-toggle"]');

  test('REQ-DSH-017: the table is a tree of service versions and their dependencies', async ({
    page,
  }) => {
    await open(page, user, dashboard(TRAIN), tree);

    await expect(toggle(page, 'orders')).toHaveCount(1);
    await toggle(page, 'orders').click();

    await expect(row(page, 'payments')).toHaveAttribute('data-depth', '1');
    await expect(row(page, 'iam')).toHaveAttribute('data-depth', '1');
    await expect(row(page, 'payments').locator('[data-testid="row-version"]')).toHaveText('3.8.1');
    await expect(row(page, 'lodash')).toHaveCount(0);
  });

  test('REQ-DSH-017: dependencies are read only when a row is expanded', async ({ page }) => {
    const reads: string[] = [];
    page.on('request', (r) => {
      if (/\/service-versions\/[^/]+\/dependencies/.test(r.url())) reads.push(r.url());
    });
    await open(page, user, dashboard(TRAIN), tree);

    await expect(toggle(page, 'orders')).toHaveCount(1);
    await expect(toggle(page, 'cart')).toHaveCount(1);
    await page.waitForLoadState('networkidle');
    expect(reads).toEqual([]);

    await toggle(page, 'cart').click();

    await expect(toggle(page, 'cart')).toHaveCount(0);
    expect(reads).toHaveLength(1);
  });

  for (const size of [10, 100]) {
    test(`REQ-DSH-017: opening a train of ${size} members takes at most 15 requests`, async ({
      page,
    }) => {
      const requests: string[] = [];
      page.on('request', (r) => {
        const url = new URL(r.url());
        if (url.pathname.startsWith('/api/')) requests.push(url.pathname + url.search);
      });
      const members = Array.from({ length: size }, (_, i) =>
        versionOf(
          `00000000-0000-4000-8000-0000000090${String(i).padStart(2, '0')}`,
          `s${i}`,
          '1',
          [],
        ),
      );
      await open(page, user, dashboard(TRAIN), { members: { ...MEMBERS, [TRAIN]: members } });

      await expect(page.locator('[data-testid="dashboard-row"]')).toHaveCount(size);
      await page.waitForLoadState('networkidle');
      expect(requests.length).toBeLessThanOrEqual(15);
      expect(requests.filter((url) => url.includes('/projects?'))).toHaveLength(1);
      expect(requests.filter((url) => url.includes('/timeline?'))).toHaveLength(1);
    });
  }

  test('REQ-DSH-017: a failed read of the dependencies of a row is shown', async ({ page }) => {
    await open(page, user, dashboard(TRAIN), {
      failingDependencies: { versionId: V_ORDERS, status: 503, traceId: 'row-trace' },
    });

    await toggle(page, 'orders').click();

    await expect(page.getByRole('alert').filter({ hasText: 'row-trace' })).toBeVisible();
    await expect(toggle(page, 'orders')).toHaveAttribute('aria-expanded', 'false');
  });

  test('REQ-DSH-018: a dependency row shows its own stage bars', async ({ page }) => {
    await open(page, user, dashboard(TRAIN), tree);
    await toggle(page, 'orders').click();

    await expect(bar(page, 'payments', 'dev')).toHaveAttribute('data-kind', 'actual');
    await expect(bar(page, 'payments', 'dev')).toContainText('actual 04-12-2026');
  });

  test('REQ-DSH-019: selecting a dependency row shows its details', async ({ page }) => {
    await open(page, user, dashboard(TRAIN), tree);
    await toggle(page, 'orders').click();

    await row(page, 'payments').locator('[data-testid="row-select"]').click();

    await expect(byId(page, 'details')).toContainText('payments');
    await expect(byId(page, 'details')).toContainText('3.8.1');
    await expect(page).toHaveURL(new RegExp(`[?&]version=${V_PAYMENTS}(&|$)`));
  });

  test('REQ-DSH-020: a dependency already on the path is not expanded again', async ({ page }) => {
    await open(page, user, dashboard(TRAIN), {
      dependencies: {
        [V_ORDERS]: [serviceDep(V_ORDERS, payments, 'manual', true)],
        [V_PAYMENTS]: [serviceDep(V_PAYMENTS, orders, 'manual', true)],
      },
      versions,
    });
    await toggle(page, 'orders').click();
    await toggle(page, 'payments', 1).click();

    const again = page.locator(
      '[data-testid="dashboard-row"][data-service="orders"][data-depth="2"]',
    );
    await expect(again).toContainText('already shown');
    await expect(again.locator('[data-testid="row-toggle"]')).toHaveCount(0);
  });

  test('REQ-DSH-021: the timeline has a column per week, bands, bars, a today marker', async ({
    page,
  }) => {
    await page.clock.setFixedTime(new Date('2026-12-14T09:00:00Z'));
    await open(page, user, dashboard(TRAIN));

    const weeks = page.locator('th.week');
    await expect(weeks).toHaveCount(9);
    await expect(weeks.first()).toContainText('30-11');
    await expect(weeks.last()).toContainText('25-01');
    await expect(byId(page, 'stage-band').first()).toBeVisible();
    // 2026-12-28 is in the fifth week column (index 4).
    await expect(
      row(page, 'cart').locator('td.week').nth(4).locator('[data-stage="prod"]'),
    ).toHaveCount(1);
    await expect(
      page.locator('th.week[data-week="2"]').locator('[data-testid="today-marker"]'),
    ).toHaveCount(1);
    await expect(byId(page, 'dates-table')).toHaveCount(1);
  });
});

test.describe('overview', () => {
  test('REQ-DSH-022: the overview shows how far the train is, stage by stage', async ({ page }) => {
    await open(page, user, dashboard(TRAIN), {
      members: {
        [TRAIN]: [
          versionOf(V_ORDERS, 'orders', '2.16.0', [
            stageOf('dev', { state: 'released', actualAt: '2026-12-02T09:00:00Z' }),
            stageOf('qa', { state: 'released', actualAt: '2026-12-09T09:00:00Z' }),
            stageOf('prod', { plannedDate: '2026-12-29' }),
          ]),
        ],
      },
    });

    await expect(byId(page, 'overview-train')).toHaveText('RTrain-2026.12');
    const step = (stage: string) =>
      page.locator(`[data-testid="progress-step"][data-stage="${stage}"]`);
    await expect(step('dev')).toHaveAttribute('data-state', 'done');
    await expect(step('qa')).toHaveAttribute('data-state', 'done');
    await expect(step('prod')).toHaveAttribute('data-state', 'expected');
    await expect(step('prod')).toContainText('Expected 29-12-2026');
  });

  const releasedTo = (stage: string) =>
    stageOf(stage, { state: 'released', actualAt: '2026-12-09T09:00:00Z' });
  const skippedQa = stageOf('qa', { state: 'skipped' });
  const progressStep = (page: Page, stage: string) =>
    page.locator(`[data-testid="progress-step"][data-stage="${stage}"]`);

  test('REQ-DSH-022: a member that skipped a stage does not hold the train back', async ({
    page,
  }) => {
    await open(page, user, dashboard(TRAIN), {
      members: {
        [TRAIN]: [
          versionOf(V_ORDERS, 'orders', '2.16.0', [releasedTo('qa'), releasedTo('prod')]),
          versionOf('00000000-0000-4000-8000-000000009999', 'search', '1.3.0', [
            skippedQa,
            releasedTo('prod'),
          ]),
        ],
      },
    });

    await expect(progressStep(page, 'qa')).toHaveAttribute('data-state', 'done');
    await expect(progressStep(page, 'prod')).toHaveAttribute('data-state', 'done');
    await expect(byId(page, 'train-status')).toContainText('Released');
  });

  test('REQ-DSH-022: a stage that every member skipped shows as skipped', async ({ page }) => {
    await open(page, user, dashboard(TRAIN), {
      members: {
        [TRAIN]: [versionOf(V_ORDERS, 'orders', '2.16.0', [skippedQa, releasedTo('prod')])],
      },
    });

    await expect(progressStep(page, 'qa')).toHaveAttribute('data-state', 'skipped');
    await expect(progressStep(page, 'qa')).toContainText('Skipped');
    await expect(byId(page, 'train-status')).toContainText('Released');
  });

  test('REQ-DSH-023: related releases list the other trains and select one', async ({ page }) => {
    await open(page, user, dashboard(TRAIN));

    const related = byId(page, 'related-train');
    await expect(related).toHaveCount(3);
    await expect(related.filter({ hasText: 'RTrain-2026.11' })).toContainText('04-11-2026');
    await expect(related.filter({ hasText: 'RTrain-2026.10' })).toBeVisible();

    await related.filter({ hasText: 'RTrain-2026.11' }).getByRole('button').click();

    await expect(page).toHaveURL(new RegExp(`[?&]train=${TRAIN_NOV}(&|$)`));
    await expect(byId(page, 'overview-train')).toHaveText('RTrain-2026.11');
  });

  test('REQ-DSH-024: a failed train list shows the trace ID and keeps the table', async ({
    page,
  }) => {
    await open(page, user, dashboard(TRAIN), { failingTrains: { status: 500, traceId: 'abc123' } });

    await expect(byId(page, 'overview-error-trace-id')).toContainText('abc123');
    await expect(byId(page, 'release-grid')).toBeVisible();
    await expect(row(page, 'orders')).toBeVisible();
  });
});

test.describe('dependency graph', () => {
  const deps: DashboardOptions = {
    dependencies: {
      [V_ORDERS]: [
        serviceDep(V_ORDERS, payments, 'manual', true),
        serviceDep(V_ORDERS, iam, 'manual', false),
        packageDep(V_ORDERS, lodash, 'sbom', false),
      ],
      [V_PAYMENTS]: [serviceDep(V_PAYMENTS, iam, 'manual', false)],
    },
    versions,
  };

  test('REQ-DSH-025: a failed read below the selected version is shown, not left out', async ({
    page,
  }) => {
    await open(page, user, dashboard(TRAIN), {
      ...deps,
      failingDependencies: { versionId: V_PAYMENTS, status: 503, traceId: 'graph-trace' },
    });
    await row(page, 'orders').locator('[data-testid="row-select"]').click();

    await expect(byId(page, 'graph-error')).toContainText('incomplete');
    await expect(byId(page, 'graph-error-trace-id')).toContainText('graph-trace');
    await expect(byId(page, 'graph')).toHaveAttribute('data-nodes', /payments 3\.8\.1/);

    const retried = page.waitForRequest((r) => r.url().includes(`${V_PAYMENTS}/dependencies`));
    await byId(page, 'graph-retry').click();
    await retried;
  });

  test('REQ-DSH-025: the graph shows the selected version and its service dependencies', async ({
    page,
  }) => {
    await open(page, user, dashboard(TRAIN), deps);
    await row(page, 'orders').locator('[data-testid="row-select"]').click();

    const graph = byId(page, 'graph');
    await expect(graph).toHaveAttribute('data-nodes', 'iam 1.0.0|orders 2.16.0|payments 3.8.1');
    await expect(graph).toHaveAttribute(
      'data-edges',
      'orders 2.16.0>iam 1.0.0|orders 2.16.0>payments 3.8.1|payments 3.8.1>iam 1.0.0',
    );
    await expect(graph).toHaveAttribute('data-selected', 'orders 2.16.0');
    await expect(graph.locator('canvas').first()).toBeAttached();
  });

  test('REQ-DSH-026: the component view adds the packages', async ({ page }) => {
    await open(page, user, dashboard(TRAIN), deps);
    await row(page, 'orders').locator('[data-testid="row-select"]').click();
    await expect(byId(page, 'graph')).toHaveAttribute('data-nodes', /orders/);
    expect(await byId(page, 'graph').getAttribute('data-nodes')).not.toContain('lodash');

    await byId(page, 'view-component').click();

    await expect(byId(page, 'graph')).toHaveAttribute('data-nodes', /lodash 4\.17\.21/);
  });

  test('REQ-DSH-027: the graph code loads on demand, the tree is the text alternative', async ({
    page,
  }) => {
    const withCytoscape: string[] = [];
    page.on('response', (response) => {
      if (response.request().resourceType() !== 'script') return;
      void response
        .text()
        .then((text) => {
          if (text.includes('node_modules/cytoscape/')) withCytoscape.push(response.url());
        })
        .catch(() => undefined);
    });
    await open(page, user, dashboard(TRAIN), deps);
    await expect(row(page, 'orders')).toBeVisible();
    await expect(byId(page, 'graph-hint')).toBeVisible();
    expect(withCytoscape).toEqual([]);

    await row(page, 'orders').locator('[data-testid="row-select"]').click();

    await expect.poll(() => withCytoscape.length).toBeGreaterThan(0);
    await expect(byId(page, 'dependency-tree')).toBeVisible();
    await expect(byId(page, 'graph')).toHaveAttribute('role', 'img');
  });
});

test.describe('dependency tree', () => {
  const node = (page: Page, label: string) =>
    page.locator(`[data-testid="tree-node"][data-label="${label}"]`);

  async function openTree(page: Page, options: DashboardOptions) {
    await open(page, user, dashboard(TRAIN), { versions, ...options });
    await row(page, 'orders').locator('[data-testid="row-select"]').click();
  }

  test('REQ-DSH-009: the selected version is the root, its direct dependencies the children', async ({
    page,
  }) => {
    await openTree(page, {
      dependencies: {
        [V_ORDERS]: [
          serviceDep(V_ORDERS, payments, 'manual', true),
          packageDep(V_ORDERS, lodash, 'sbom', false),
        ],
      },
    });

    await expect(node(page, 'orders 2.16.0')).toHaveAttribute('data-depth', '0');
    await expect(node(page, 'payments 3.8.1')).toHaveAttribute('data-depth', '1');
    await expect(node(page, 'lodash 4.17.21')).toHaveAttribute('data-depth', '1');
    await expect(node(page, 'payments 3.8.1').locator('[data-testid="tree-origin"]')).toHaveText(
      'manual',
    );
    await expect(node(page, 'lodash 4.17.21').locator('[data-testid="tree-origin"]')).toHaveText(
      'sbom',
    );
  });

  test('REQ-DSH-010: a node expands one level at a time', async ({ page }) => {
    await openTree(page, {
      dependencies: {
        [V_ORDERS]: [
          serviceDep(V_ORDERS, payments, 'manual', true),
          packageDep(V_ORDERS, lodash, 'sbom', false),
        ],
        [V_PAYMENTS]: [serviceDep(V_PAYMENTS, iam, 'manual', false)],
      },
    });
    await expect(node(page, 'iam 1.0.0')).toHaveCount(0);
    await expect(node(page, 'lodash 4.17.21').locator('[data-testid="tree-toggle"]')).toHaveCount(
      0,
    );

    await node(page, 'payments 3.8.1').locator('[data-testid="tree-toggle"]').click();

    await expect(node(page, 'iam 1.0.0')).toHaveAttribute('data-depth', '2');
    const labels = await page
      .locator('[data-testid="tree-node"]')
      .evaluateAll((els) => els.map((el) => el.getAttribute('data-label')));
    expect(labels).toEqual(['orders 2.16.0', 'payments 3.8.1', 'iam 1.0.0', 'lodash 4.17.21']);
    await expect(node(page, 'iam 1.0.0').locator('[data-testid="tree-toggle"]')).toHaveCount(0);
  });

  test('REQ-DSH-011: a cycle ends the tree', async ({ page }) => {
    await openTree(page, {
      dependencies: {
        [V_ORDERS]: [serviceDep(V_ORDERS, payments, 'manual', true)],
        [V_PAYMENTS]: [serviceDep(V_PAYMENTS, orders, 'manual', true)],
      },
    });

    await node(page, 'payments 3.8.1').locator('[data-testid="tree-toggle"]').click();

    const again = page.locator('[data-testid="tree-node"][data-depth="2"]');
    await expect(again).toHaveAttribute('data-label', 'orders 2.16.0');
    await expect(again).toHaveAttribute('data-cycle', 'true');
    await expect(again).toContainText('already shown');
    await expect(again.locator('[data-testid="tree-toggle"]')).toHaveCount(0);
  });

  test('REQ-DEP-007: a package resolved to a service version is a service node that expands into it', async ({
    page,
  }) => {
    await openTree(page, {
      dependencies: {
        [V_ORDERS]: [
          resolvedPackageDep(V_ORDERS, { ...payments, id: 'pkg-payments' }, V_PAYMENTS, true),
        ],
        [V_PAYMENTS]: [serviceDep(V_PAYMENTS, iam, 'manual', false)],
      },
    });
    const resolved = node(page, 'payments 3.8.1');
    await expect(resolved).toHaveAttribute('data-kind', 'service');
    await expect(resolved.locator('[data-testid="tree-resolved"]')).toBeVisible();
    await resolved.locator('[data-testid="tree-toggle"]').click();
    await expect(node(page, 'iam 1.0.0')).toHaveAttribute('data-depth', '2');
  });

  test('REQ-DEP-007: an unresolved first-party package is marked and stays a package', async ({
    page,
  }) => {
    await openTree(page, {
      dependencies: {
        [V_ORDERS]: [resolvedPackageDep(V_ORDERS, { ...iam, id: 'pkg-iam' }, undefined, false)],
      },
    });
    const unresolved = node(page, 'iam 1.0.0');
    await expect(unresolved).toHaveAttribute('data-kind', 'package');
    await expect(unresolved.locator('[data-testid="tree-unresolved"]')).toHaveText('unresolved');
  });

  test('REQ-DEP-007: the service graph links to the resolved service version', async ({ page }) => {
    await open(page, user, dashboard(TRAIN), {
      versions,
      dependencies: {
        [V_ORDERS]: [
          resolvedPackageDep(V_ORDERS, { ...payments, id: 'pkg-payments' }, V_PAYMENTS, false),
        ],
      },
    });
    await row(page, 'orders').locator('[data-testid="row-select"]').click();
    await expect(byId(page, 'graph')).toHaveAttribute('data-nodes', /payments 3\.8\.1/);
  });

  test('REQ-DSH-012: no selection, no dependencies and a failure have their own states', async ({
    page,
  }) => {
    await open(page, user, dashboard(TRAIN), {
      failingDependencies: { versionId: V_ORDERS, status: 500, traceId: 'abc123' },
    });
    await expect(byId(page, 'tree-hint')).toHaveText('Select a service to see its dependencies');

    await row(page, 'cart').locator('[data-testid="row-select"]').click();
    await expect(byId(page, 'tree-empty')).toBeVisible();
    await expect.poll(() => header(page, 'tree-empty')).toBe('No dependencies');

    await row(page, 'orders').locator('[data-testid="row-select"]').click();
    await expect(byId(page, 'tree-error-trace-id')).toContainText('abc123');
  });
});

const SBOM_ID = '00000000-0000-4000-8000-000000007001';
const menu = (page: Page) => page.locator('[data-testid="context-menu"]');
const menuItems = (page: Page) => menu(page).getByRole('menuitem');

test.describe('train panel (REQ-DSH-034 to 036)', () => {
  test.beforeEach(async ({ page }) => {
    await page.clock.setFixedTime(new Date('2026-12-14T09:00:00Z'));
  });

  test('REQ-DSH-034: the trains are bars with a status, and can be chosen', async ({ page }) => {
    await open(page, user, dashboard(TRAIN));
    await expect(byId(page, 'train-select')).toHaveCount(0);
    await expect(byId(page, 'train-row')).toHaveCount(4);
    await expect(page.locator(`[data-testid="train-row"][data-train="${TRAIN}"] .pill`)).toHaveText(
      'On Track',
    );
    await page.locator(`[data-testid="train-row"][data-train="${TRAIN_NOV}"] button`).click();
    await expect(page).toHaveURL(new RegExp(`train=${TRAIN_NOV}`));
  });

  test('REQ-DSH-034: a click on the bar of a train chooses it and shows its service versions', async ({
    page,
  }) => {
    await open(page, user, dashboard(TRAIN_NOV));
    await expect(byId(page, 'release-grid')).toHaveCount(0);
    await page
      .locator(`[data-testid="train-row"][data-train="${TRAIN}"] [data-testid="train-stage"]`)
      .first()
      .click();
    await expect(page).toHaveURL(new RegExp(`train=${TRAIN}`));
    await expect(byId(page, 'release-grid')).toBeVisible();
  });

  test('the sprints are colored bands above the weeks of the train and the service versions', async ({
    page,
  }) => {
    await mockBackend(page, user);
    await mockDashboard(page, {});
    await page.route(/\/api\/v1\/projects\/[^/]+\/sprint-schedule$/, (route) =>
      route.fulfill({
        headers: { ETag: '"1"' },
        json: {
          endExclusive: '2027-06-01',
          segments: [{ startDate: '2026-11-02', startNumber: 20, cycleWeeks: 2 }],
        },
      }),
    );
    await page.goto(dashboard(TRAIN));
    const trainBands = byId(page, 'train-sprint-band');
    await expect(trainBands.first()).toBeVisible();
    const gridBands = byId(page, 'stage-sprint-band');
    await expect(gridBands.first()).toBeVisible();
    const colors = async (bands: ReturnType<typeof byId>) => {
      const all = await bands.evaluateAll((els) =>
        els.map((el) => [
          el.getAttribute('data-sprint') ?? '',
          getComputedStyle(el).backgroundColor,
        ]),
      );
      const bySprint = new Map<string, Set<string>>();
      for (const [sprint, color] of all) {
        bySprint.set(sprint, (bySprint.get(sprint) ?? new Set()).add(color));
      }
      return bySprint;
    };
    for (const bands of [trainBands, gridBands]) {
      const bySprint = await colors(bands);
      expect(bySprint.size).toBeGreaterThan(1);
      // One color per sprint, and the next sprint has another color.
      for (const set of bySprint.values()) expect(set.size).toBe(1);
      const all = [...bySprint.values()].map((set) => [...set][0]);
      expect(new Set(all).size).toBe(all.length);
    }
  });

  test('REQ-DSH-035: a preset or a custom date range', async ({ page }) => {
    await open(page, user, dashboard(TRAIN));
    await byId(page, 'range-2W').click();
    await expect(byId(page, 'train-range-text')).toHaveText('14-12-2026 – 27-12-2026');
    await byId(page, 'range-custom').click();
    await byId(page, 'range-from').fill('2026-12-01');
    await byId(page, 'range-to').fill('2026-12-31');
    await expect(byId(page, 'train-range-text')).toHaveText('01-12-2026 – 31-12-2026');
  });

  test('REQ-DSH-037: each train is cut into its stages, in color', async ({ page }) => {
    await open(page, user, dashboard(TRAIN));
    await byId(page, 'range-custom').click();
    await byId(page, 'range-from').fill('2026-11-25');
    await byId(page, 'range-to').fill('2026-12-31');
    const spans = page.locator(
      `[data-testid="train-row"][data-train="${TRAIN}"] [data-testid="train-stage"]`,
    );
    await expect(spans).toHaveCount(3);
    await expect(spans.nth(0)).toHaveAttribute('data-stage', 'dev');
    await expect(spans.nth(0)).toHaveAttribute('data-done', 'true');
    await expect(spans.nth(2)).toHaveAttribute('data-stage', 'prod');
    await expect(spans.nth(2)).toHaveAttribute('data-done', 'false');
    // Too narrow for its dates: the name only, the dates on hover.
    await expect(spans.nth(0)).toHaveText('dev');
    await expect(spans.nth(0)).toHaveAttribute('title', 'dev: 01-12-2026 – 02-12-2026');
    // Wide enough: name and dates.
    await expect(spans.nth(2)).toHaveText(/prod · .*\d\d Dec/);
  });

  test('REQ-DSH-038: the shown train is remembered and preselected', async ({ page }) => {
    await open(page, user, dashboard(TRAIN));
    await page.locator(`[data-testid="train-row"][data-train="${TRAIN_NOV}"] button`).click();
    await expect(page).toHaveURL(new RegExp(`train=${TRAIN_NOV}`));
    await page.goto(`/?project=${PROJECT_ID}`);
    await expect(byId(page, 'dashboard-page')).toBeVisible();
    await expect(page.locator(`[data-testid="train-row"][data-train="${TRAIN_NOV}"]`)).toHaveClass(
      /selected/,
    );
    await page.goto(dashboard(TRAIN));
    await expect(page.locator(`[data-testid="train-row"][data-train="${TRAIN}"]`)).toHaveClass(
      /selected/,
    );
  });

  test('REQ-DSH-039: a hidden panel offers a drop-down for the train', async ({ page }) => {
    await open(page, user, dashboard(TRAIN));
    await expect(byId(page, 'train-select')).toHaveCount(0);
    await byId(page, 'trains-toggle').click();
    const select = byId(page, 'train-select');
    await expect(select).toBeVisible();
    expect(await select.evaluate((e) => (e as unknown as { value: string }).value)).toBe(TRAIN);
    await select.evaluate((e, id) => {
      e.dispatchEvent(new CustomEvent('valueChange', { detail: id }));
    }, TRAIN_NOV);
    await expect(page).toHaveURL(new RegExp(`train=${TRAIN_NOV}`));
  });

  test('REQ-DSH-040: the milestones stay when the project list answers after the timeline', async ({
    page,
  }) => {
    await open(page, user, '/projects', {
      milestones: { [TRAIN]: [{ name: 'code-freeze', plannedDate: '2026-12-20' }] },
    });
    const openDashboard = page.getByRole('button', { name: 'Open shop dashboard' });
    await expect(openDashboard).toBeVisible();
    await page.waitForLoadState('networkidle');
    // The list is known now; the dashboard reads it again, and that answer is slow.
    await page.route(/\/api\/v1\/projects\?/, async (route) => {
      await page.waitForResponse(/\/api\/v1\/timeline\?/);
      await route.fallback();
    });
    const reread = page.waitForResponse(/\/api\/v1\/projects\?/);
    await openDashboard.click();
    await reread;

    await expect(byId(page, 'train-row').first()).toBeVisible();
    await expect(
      page.locator(
        `[data-testid="train-row"][data-train="${TRAIN}"] [data-testid="train-milestone"]`,
      ),
    ).toHaveCount(1);
  });

  test('REQ-DSH-040: a milestone is a marker with its date', async ({ page }) => {
    await open(page, user, dashboard(TRAIN), {
      milestones: {
        [TRAIN]: [{ name: 'code-freeze', plannedDate: '2026-12-20' }],
      },
    });
    const marker = page.locator(
      `[data-testid="train-row"][data-train="${TRAIN}"] [data-testid="train-milestone"]`,
    );
    await expect(marker).toHaveCount(1);
    await expect(marker).toContainText('20 Dec · code-freeze');
    await expect(marker).toHaveAttribute('title', 'code-freeze: 20-12-2026');
  });

  test('REQ-DSH-043 REQ-DSH-044 REQ-DSH-045: milestones define accessible overlapping stage bars', async ({
    page,
  }) => {
    await open(page, user, dashboard(TRAIN), {
      stages: ['ALPHA', 'PROD'],
      milestones: {
        [TRAIN]: [
          { name: 'alpha/PROD start', plannedDate: '2026-12-10' },
          { name: 'PROD end', plannedDate: '2027-01-20' },
          { name: 'PRODUCTION', plannedDate: '2027-02-01' },
        ],
      },
    });
    const row = page.locator(`[data-testid="train-row"][data-train="${TRAIN}"]`);
    const alpha = row.locator('[data-testid="train-stage"][data-stage="ALPHA"]');
    const prod = row.locator('[data-testid="train-stage"][data-stage="PROD"]');
    // The alpha milestone is outside the initial range, so widen the view.
    await byId(page, 'range-custom').click();
    await byId(page, 'range-from').fill('2026-12-01');
    await byId(page, 'range-to').fill('2027-01-31');
    await expect(alpha).toHaveAttribute(
      'aria-label',
      'ALPHA: 10-12-2026 – 10-12-2026 (milestones)',
    );
    await expect(prod).toHaveAttribute('aria-label', 'PROD: 10-12-2026 – 20-01-2027 (milestones)');
    const a = await alpha.boundingBox();
    const p = await prod.boundingBox();
    expect(a!.y + a!.height <= p!.y || p!.y + p!.height <= a!.y).toBe(true);
    await byId(page, 'train-stage-table').locator('summary').click();
    await expect(byId(page, 'train-stage-table')).toContainText('milestones');
  });

  test('REQ-DSH-045: failed milestones and truncated timeline are disclosed', async ({ page }) => {
    await open(page, user, dashboard(TRAIN), {
      failingMilestones: { trainId: TRAIN, status: 503, traceId: 'milestone-trace' },
      timelineTruncated: true,
    });
    await expect(page.getByRole('alert').filter({ hasText: 'milestone-trace' })).toContainText(
      'unavailable',
    );
    await expect(
      page.getByRole('alert').filter({ hasText: 'milestone-trace' }).getByText('Retry'),
    ).toBeVisible();
    await expect(
      page.getByRole('alert').filter({ hasText: 'Some timeline data is omitted' }),
    ).toBeVisible();
  });
  test('REQ-DSH-041: the panel has month and week headers', async ({ page }) => {
    await open(page, user, dashboard(TRAIN));
    await expect(byId(page, 'train-week')).toHaveCount(4);
    await expect(byId(page, 'train-week').first()).toContainText(/Week \d\d/);
    await expect(byId(page, 'train-month').first()).toContainText(/[A-Z][a-z]+ 20\d\d/);
  });

  test('REQ-DSH-042: milestone bubbles do not overlap each other or the bars', async ({ page }) => {
    await open(page, user, dashboard(TRAIN), {
      milestones: {
        [TRAIN]: [
          { name: 'code-freeze', plannedDate: '2026-12-15' },
          { name: 'staging-gate', plannedDate: '2026-12-16' },
          { name: 'go-live', plannedDate: '2026-12-17' },
        ],
      },
    });
    const row = page.locator(`[data-testid="train-row"][data-train="${TRAIN}"]`);
    const bubbles = row.locator('[data-testid="milestone-bubble"]');
    await expect(bubbles).toHaveCount(3);
    // All positions at once: the page may still move while the panel settles.
    const { boxes, barTop } = await row.evaluate((element) => ({
      boxes: [...element.querySelectorAll('[data-testid="milestone-bubble"]')].map((b) => {
        const { x, y, width, height } = b.getBoundingClientRect();
        return { x, y, width, height };
      }),
      barTop: element
        .querySelector('[data-testid="train-bar"], [data-testid="train-stage"]')!
        .getBoundingClientRect().top,
    }));
    for (const [i, a] of boxes.entries()) {
      for (const b of boxes.slice(i + 1)) {
        const apart =
          a.x + a.width <= b.x ||
          b.x + b.width <= a.x ||
          a.y + a.height <= b.y ||
          b.y + b.height <= a.y;
        expect(apart).toBe(true);
      }
    }
    for (const box of boxes) expect(box.y + box.height).toBeLessThan(barTop);
  });

  test('REQ-DSH-036: the panel can be hidden, and the browser remembers it', async ({ page }) => {
    await open(page, user, dashboard(TRAIN));
    await expect(byId(page, 'train-row').first()).toBeVisible();
    await byId(page, 'trains-toggle').click();
    await expect(byId(page, 'train-row')).toHaveCount(0);
    await expect(byId(page, 'train-select')).toBeVisible();
    await page.reload();
    await expect(byId(page, 'train-select')).toBeVisible();
    await expect(byId(page, 'train-row')).toHaveCount(0);
    await byId(page, 'trains-toggle').click();
    await expect(byId(page, 'train-row').first()).toBeVisible();
  });
});

test.describe('overview steps (REQ-DSH-022)', () => {
  test('REQ-DSH-022: in a narrow card the steps are stacked, so dates cannot overlap', async ({
    page,
  }) => {
    await open(page, user, dashboard(TRAIN));
    await expect(byId(page, 'progress-step').first()).toBeVisible();
    await byId(page, 'train-overview').evaluate((e) => (e.style.width = '360px'));
    const boxes = await byId(page, 'progress-step').evaluateAll((steps) =>
      steps.map((step) => {
        const { top, bottom } = step.getBoundingClientRect();
        return { top, bottom };
      }),
    );
    expect(boxes.length).toBeGreaterThan(1);
    for (const [i, box] of boxes.slice(1).entries()) {
      expect(box.top).toBeGreaterThanOrEqual(boxes[i].bottom - 1);
    }
  });
});

test.describe('stage bar dates (REQ-DSH-033)', () => {
  test('REQ-DSH-033: a stage bar shows its date', async ({ page }) => {
    await open(page, user, dashboard(TRAIN));
    await expect(bar(page, 'orders', 'dev').locator('[data-testid="bar-date"]')).toHaveText(
      '02-12',
    );
    await expect(bar(page, 'cart', 'prod').locator('[data-testid="bar-date"]')).toHaveText('28-12');
  });
});

test.describe('details: SBOM summary (REQ-DSH-028)', () => {
  test('REQ-DSH-028: the details panel summarises the current SBOM', async ({ page }) => {
    await open(page, user, dashboard(TRAIN), {
      members: {
        [TRAIN]: (MEMBERS[TRAIN] ?? []).map((m) =>
          (m as { id: string }).id === V_ORDERS ? { ...(m as object), currentSbomId: SBOM_ID } : m,
        ),
      },
      sboms: {
        [SBOM_ID]: {
          id: SBOM_ID,
          serviceVersionId: V_ORDERS,
          format: 'cyclonedx',
          sha256: 'a'.repeat(64),
          sizeBytes: 100,
          status: 'parsed',
          componentCount: 42,
          licenses: ['Apache-2.0', 'MIT'],
          current: true,
          uploadedAt: '2026-12-01T10:00:00Z',
          uploadedBy: { kind: 'user', id: 'u', displayName: 'Release Manager' },
        },
      },
    });
    await row(page, 'orders').locator('[data-testid="row-select"]').click();

    const summary = byId(page, 'sbom-summary');
    await expect(summary).toContainText('42');
    await expect(byId(page, 'sbom-licenses')).toHaveText('Apache-2.0, MIT');
    await expect(summary.getByRole('link')).toHaveAttribute(
      'href',
      `/projects/${PROJECT_ID}/versions/${V_ORDERS}`,
    );

    await row(page, 'cart').locator('[data-testid="row-select"]').click();
    await expect(byId(page, 'details')).toContainText('cart');
    await expect(byId(page, 'sbom-summary')).toHaveCount(0);
  });
});

test.describe('context menus (REQ-DSH-029 to 031)', () => {
  test('REQ-DSH-029: a user opens a menu on a row, by mouse and by key', async ({ page }) => {
    await open(page, user, dashboard(TRAIN));
    await row(page, 'orders').click({ button: 'right' });

    await expect(menuItems(page)).toHaveText([
      'Open version',
      'Edit service',
      'Manage release train members',
    ]);
    await menuItems(page).getByText('Edit service').click();
    await expect(page).toHaveURL(new RegExp(`/projects/${PROJECT_ID}/services/svc-orders$`));

    await page.goBack();
    // The board places the table only after the data is back; focusing before that does nothing.
    await expect(row(page, 'cart')).toBeVisible();
    await row(page, 'cart').locator('[data-testid="row-select"]').focus();
    await page.keyboard.press('ContextMenu');
    await expect(menu(page)).toBeVisible();
    await expect(menuItems(page).first()).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(menuItems(page).nth(1)).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(menu(page)).toHaveCount(0);
    await expect(row(page, 'cart').locator('[data-testid="row-select"]')).toBeFocused();
  });

  test('REQ-DSH-029: a viewer gets read-only actions', async ({ page }) => {
    await open(page, viewer, dashboard(TRAIN));
    await row(page, 'orders').click({ button: 'right' });

    await expect(menuItems(page)).toHaveText(['Open version', 'Open service']);
  });

  test('REQ-DSH-030: the empty area offers to create things', async ({ page }) => {
    await open(page, user, dashboard(TRAIN));
    await byId(page, 'dashboard-page').click({ button: 'right', position: { x: 4, y: 4 } });

    await expect(menuItems(page)).toHaveText(['New release train', 'New release', 'New project']);
    await menuItems(page).getByText('New release train').click();
    await expect(page.locator('[data-testid="train-name"] input')).toBeVisible();
  });

  test('REQ-DSH-030: a viewer gets no custom menu on the empty area', async ({ page }) => {
    await open(page, viewer, dashboard(TRAIN));
    await byId(page, 'dashboard-page').click({ button: 'right', position: { x: 4, y: 4 } });

    await expect(menu(page)).toHaveCount(0);
  });

  test('REQ-DSH-031: a related release has its own menu', async ({ page }) => {
    await open(page, user, dashboard(TRAIN));
    await page
      .locator('[data-testid="related-train"]', { hasText: 'RTrain-2026.11' })
      .click({ button: 'right' });

    await expect(menuItems(page)).toHaveText(['Open release train', 'Edit release train']);
    await menuItems(page).getByText('Edit release train').click();
    await expect(page).toHaveURL(new RegExp(`/projects/${PROJECT_ID}/trains/${TRAIN_NOV}$`));
  });
});

test.describe('REQ-DSH-046: the time views start at today and keep their names', () => {
  test.use({ viewport: { width: 900, height: 900 } });

  for (const view of [
    {
      name: 'release trains',
      scroller: 'app-train-timeline .card',
      today: '.today-pill',
      fixed: '[data-testid="train-row"] .name',
    },
    {
      name: 'services',
      scroller: 'app-release-grid .scroll',
      today: '[data-testid="today-marker"]',
      fixed: '[data-testid="dashboard-row"] td.name',
    },
  ]) {
    test(view.name, async ({ page }) => {
      await page.clock.setFixedTime(new Date('2027-01-20T10:00:00Z'));
      await mockBackend(page, user);
      await mockDashboard(page, {});
      await page.route(/\/api\/v1\/projects\/[^/]+\/sprint-schedule$/, (route) =>
        route.fulfill({
          headers: { ETag: '"1"' },
          json: {
            endExclusive: '2027-06-01',
            segments: [{ startDate: '2026-11-02', startNumber: 20, cycleWeeks: 2 }],
          },
        }),
      );
      await page.goto(dashboard(TRAIN));
      await expect(byId(page, 'train-sprint-band').first()).toBeVisible();
      const scroller = page.locator(view.scroller);
      const fixed = page.locator(view.fixed).first();
      await expect(fixed).toBeVisible();
      // Today is in view without scrolling.
      await expect
        .poll(async () => {
          const box = await scroller.boundingBox();
          const mark = await page.locator(view.today).first().boundingBox();
          const name = await fixed.boundingBox();
          if (!box || !mark || !name) return false;
          return mark.x >= name.x + name.width && mark.x <= box.x + box.width;
        })
        .toBe(true);
      expect(await scroller.evaluate((e) => e.scrollWidth > e.clientWidth)).toBe(true);
      // The names stay where they are while the days move.
      const before = (await fixed.boundingBox())?.x;
      await scroller.evaluate((e) => (e.scrollLeft = 0));
      const start = (await fixed.boundingBox())?.x;
      await scroller.evaluate((e) => (e.scrollLeft = e.scrollWidth));
      expect((await fixed.boundingBox())?.x).toBeCloseTo(start ?? -1, 0);
      expect(before).toBeCloseTo(start ?? -1, 0);
    });
  }
});

test.describe('REQ-DSH-047: the main view uses the width of a wide window', () => {
  test.use({ viewport: { width: 2560, height: 1200 } });

  test('leaves no wide empty margins', async ({ page }) => {
    await open(page, user, dashboard(TRAIN));
    await expect(byId(page, 'release-grid')).toBeVisible();
    const box = await byId(page, 'dashboard-page').boundingBox();
    // The side navigation is about 280 px wide; the rest belongs to the page.
    expect(box?.width).toBeGreaterThan(2100);
  });
});

test.describe('rolled back release train member', () => {
  const train = { ...TRAINS[0], name: '2027.03' };
  const on = (stageName: string, extra: object = {}) =>
    stageOf(stageName, { state: 'released', actualAt: '2026-12-09T09:00:00Z', ...extra });
  const member = versionOf(V_ORDERS, 'orders', '2.5.0', [
    on('dev'),
    on('qa'),
    on('prod', { rolledBackAt: '2026-12-10T11:00:00Z' }),
  ]);

  test('REQ-SCH-015: the timeline keeps its bar, muted and named', async ({ page }) => {
    await page.clock.setFixedTime(new Date('2026-12-17T10:00:00Z'));
    await open(page, user, dashboard(TRAIN), { trains: [train], members: { [TRAIN]: [member] } });

    const back = bar(page, 'orders', 'prod');
    await expect(back).toHaveAttribute('data-kind', 'actual');
    await expect(back).toContainText('09-12');
    await expect(back).toContainText('rolled back');
    await expect(back).toHaveAttribute('title', /rolled back 10-12-2026/);
    await expect(back).toHaveCSS('color', 'rgb(66, 70, 80)');
    await expect(bar(page, 'orders', 'qa')).not.toContainText('rolled back');
    await row(page, 'orders').locator('[data-testid="row-select"]').click();
    const stages = byId(page, 'details-stage');
    await expect(stages.filter({ hasText: 'prod' })).toContainText('rolled back');
    await expect(stages.filter({ hasText: 'prod' })).toHaveAttribute(
      'title',
      'rolled back 10-12-2026',
    );
  });

  test('REQ-TRN-017: a rolled back member does not count as done', async ({ page }) => {
    await page.clock.setFixedTime(new Date('2026-12-17T10:00:00Z'));
    await page.route(/\/stage-events(\?.*)?$/, (route) => route.fulfill({ json: { items: [] } }));
    await open(page, user, dashboard(TRAIN), { trains: [train], members: { [TRAIN]: [member] } });

    await expect(byId(page, 'train-status')).toBeVisible();
    await expect(byId(page, 'train-status')).not.toContainText('Released');
    const progress = (stage: string) =>
      page.locator(`[data-testid="progress-step"][data-stage="${stage}"]`);
    await expect(progress('qa')).toHaveAttribute('data-state', 'done');
    await expect(progress('prod')).not.toHaveAttribute('data-state', 'done');

    await page.goto(`/projects/${PROJECT_ID}/versions/${V_ORDERS}`);
    const step = (stage: string) =>
      page.locator('.head .stage-steps li').filter({ hasText: stage });
    await expect(step('qa')).toHaveClass(/step-published/);
    await expect(step('prod')).not.toHaveClass(/step-published/);
  });
});
