import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend, type Scenario } from './mock-backend';
import {
  PKG_LODASH,
  V_IAM,
  V_PAYMENTS,
  mockDashboard,
  packageDep,
  serviceDep,
  TRAIN,
  TRAIN_EMPTY,
  TRAIN_OTHER_TENANT,
  V_ORDERS,
} from './mock-dashboard';

/** The dashboards of docs/requirements/dashboard.md (REQ-DSH-001 to 008). */

const PROJECT = '00000000-0000-4000-8000-000000000001';
const user: Scenario = { roles: ['user'], projects: [{ name: 'shop', labels: [] }] };
const viewer: Scenario = { roles: ['viewer'], projects: [{ name: 'shop', labels: [] }] };

const dashboard = (train: string, extra = '') =>
  `/?project=${PROJECT}&train=${train}${extra ? `&${extra}` : ''}`;
const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);
const row = (page: Page, service: string) =>
  page.locator(`[data-testid="dashboard-row"][data-service="${service}"]`);
const cell = (page: Page, service: string, stage: string) =>
  row(page, service).locator(`[data-stage="${stage}"]`);

async function open(page: Page, scenario: Scenario, path: string) {
  await mockBackend(page, scenario);
  await mockDashboard(page);
  await page.goto(path);
}

test.describe('main dashboard', () => {
  test('REQ-DSH-001: each service version is in its stage bars', async ({ page }) => {
    await open(page, user, dashboard(TRAIN));

    await expect(row(page, 'orders').locator('[data-testid="row-version"]')).toHaveText('2.16.0');
    await expect(cell(page, 'orders', 'dev')).toHaveAttribute('data-kind', 'actual');
    await expect(cell(page, 'orders', 'qa')).toHaveAttribute('data-kind', 'actual');
    await expect(cell(page, 'cart', 'prod')).toHaveAttribute('data-kind', 'planned');
    await expect(cell(page, 'cart', 'prod')).toContainText('planned 2026-12-28');
  });

  test('REQ-DSH-002: only the selected stages are in the timeline', async ({ page }) => {
    await open(page, user, dashboard(TRAIN, 'stages=prod'));

    await expect(page.locator('th[data-stage]')).toHaveCount(1);
    await expect(page.locator('th[data-stage="prod"]')).toBeVisible();
    await expect(page.locator('th[data-stage="dev"]')).toHaveCount(0);
    await expect(page).toHaveURL(/[?&]stages=prod(&|$)/);
  });

  test('REQ-DSH-003: planned and actual dates are shown separately, each with its stage', async ({
    page,
  }) => {
    await mockBackend(page, user);
    await mockDashboard(page, {
      members: {
        [TRAIN]: [
          {
            id: V_ORDERS,
            serviceId: 'svc-orders',
            serviceName: 'orders',
            projectId: PROJECT,
            version: '2.16.0',
            tags: {},
            stages: [
              {
                stageId: 'qa',
                stageName: 'qa',
                requirement: 'optional',
                state: 'released',
                plannedDate: '2026-12-20',
                actualAt: '2026-12-22T10:00:00Z',
              },
            ],
            archived: false,
            audit: {},
          },
        ],
      },
    });
    await page.goto(dashboard(TRAIN));

    const qa = cell(page, 'orders', 'qa');
    await expect(qa).toContainText('planned 2026-12-20');
    await expect(qa).toContainText('actual 2026-12-22');
    // No date outside a stage column: the name and version cells never show a date.
    await expect(
      page.locator('[data-testid="dashboard-row"] td:not([data-stage])').filter({
        hasText: /planned|actual/,
      }),
    ).toHaveCount(0);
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

    await open(page, user, dashboard(TRAIN));
    await expect(byId(page, 'new-release')).toHaveCount(1);
  });

  test('REQ-DSH-006: a train without services shows the empty state', async ({ page }) => {
    await open(page, user, dashboard(TRAIN_EMPTY));

    await expect(byId(page, 'empty-state')).toBeVisible();
    // ix-empty-state takes its text as a property, not an attribute.
    await expect
      .poll(() =>
        byId(page, 'empty-state').evaluate((el) => (el as unknown as { header: string }).header),
      )
      .toBe('No services in this release train yet');
  });

  test('REQ-DSH-007: a failed load shows the trace ID', async ({ page }) => {
    await mockBackend(page, user);
    await mockDashboard(page, { failing: { trainId: TRAIN, status: 500, traceId: 'abc123' } });
    await page.goto(dashboard(TRAIN));

    await expect(byId(page, 'error-trace-id')).toContainText('abc123');
    await expect(byId(page, 'dashboard-table')).toHaveCount(0);
  });

  test("REQ-DSH-008: another tenant's train shows no release data", async ({ page }) => {
    await open(page, user, dashboard(TRAIN_OTHER_TENANT));

    await expect(byId(page, 'error-state')).toBeVisible();
    await expect(byId(page, 'dashboard-table')).toHaveCount(0);
    await expect(page.getByText('orders')).toHaveCount(0);
  });

  test('the dashboard passes the WCAG 2.2 AA axe check (DESIGN.md)', async ({ page }) => {
    await open(page, user, dashboard(TRAIN));
    await expect(byId(page, 'dashboard-table')).toBeVisible();

    const result = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
      .analyze();
    expect(result.violations.map((v) => `${v.id}: ${v.help}`)).toEqual([]);
  });

  test.describe('dependency tree', () => {
    const payments = { id: V_PAYMENTS, name: 'payments', version: '3.8.1' };
    const iam = { id: V_IAM, name: 'iam', version: '1.0.0' };
    const orders = { id: V_ORDERS, name: 'orders', version: '2.16.0' };
    const lodash = { id: PKG_LODASH, name: 'lodash', version: '4.17.21' };
    const node = (page: Page, label: string) =>
      page.locator(`[data-testid="tree-node"][data-label="${label}"]`);

    async function openTree(page: Page, options: Parameters<typeof mockDashboard>[1]) {
      await mockBackend(page, user);
      await mockDashboard(page, options);
      await page.goto(dashboard(TRAIN));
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
      // iam is directly below payments, before lodash.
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

    test('REQ-DSH-012: no selection, no dependencies and a failure have their own states', async ({
      page,
    }) => {
      await mockBackend(page, user);
      await mockDashboard(page, {
        failingDependencies: { versionId: V_ORDERS, status: 500, traceId: 'abc123' },
      });
      await page.goto(dashboard(TRAIN));
      await expect(byId(page, 'tree-hint')).toHaveText('Select a service to see its dependencies');

      await row(page, 'cart').locator('[data-testid="row-select"]').click();
      await expect(byId(page, 'tree-empty')).toBeVisible();
      await expect
        .poll(() =>
          byId(page, 'tree-empty').evaluate((el) => (el as unknown as { header: string }).header),
        )
        .toBe('No dependencies');

      await row(page, 'orders').locator('[data-testid="row-select"]').click();
      await expect(byId(page, 'tree-error-trace-id')).toContainText('abc123');
    });
  });
});
