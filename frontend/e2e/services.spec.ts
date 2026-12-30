import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend } from './mock-backend';

const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);
const svcRows = (page: Page) => byId(page, 'services-table').locator('tbody tr');
// The table keeps a second header that sticks to the top: that is the one a reader clicks.
const header = (page: Page, name: string) =>
  byId(page, 'services-table')
    .locator('th')
    .filter({ hasText: new RegExp(`^${name}$`) })
    .first();
const names = (page: Page) => page.locator('[data-testid="service-name"] a').allTextContents();

const SHOP = '00000000-0000-4000-8000-000000000001';
const WEB = '00000000-0000-4000-8000-000000000002';
const audit = {
  createdAt: '2027-01-05T10:00:00Z',
  createdBy: { id: 'u', displayName: 'U' },
  updatedAt: '2027-01-05T10:00:00Z',
  updatedBy: { id: 'u', displayName: 'U' },
};
const service = (
  id: string,
  projectId: string,
  name: string,
  extra: Record<string, unknown> = {},
) => ({
  id: `00000000-0000-4000-8000-00000000${id}`,
  projectId,
  name,
  tags: {},
  archived: false,
  audit,
  ...extra,
});

const PROJECTS = [
  { id: SHOP, name: 'shop', labels: [], archived: false, audit },
  { id: WEB, name: 'web', labels: [], archived: false, audit },
];
const SERVICES: Record<string, unknown[]> = {
  [SHOP]: [
    service('0a01', SHOP, 'payments', {
      latestVersion: '2.10.0',
      purl: 'pkg:generic/acme/payments',
      tags: { team: 'checkout' },
      description: 'Takes the money',
    }),
    service('0a02', SHOP, 'orders', { latestVersion: '2.9.0' }),
    service('0a03', SHOP, 'old-billing', { archived: true }),
  ],
  [WEB]: [service('0b01', WEB, 'cart', { latestVersion: '0.9.0' })],
};

async function open(page: Page, path: string, fail = false) {
  await mockBackend(page, { roles: ['viewer'] });
  await page.route(/\/api\/v1\/projects(\?.*)?$/, (route) =>
    route.fulfill({ json: { items: PROJECTS } }),
  );
  await page.route(/\/api\/v1\/projects\/([0-9a-f-]+)\/services(\?.*)?$/, (route) => {
    if (fail) {
      return route.fulfill({
        status: 503,
        contentType: 'application/problem+json',
        json: {
          type: 'about:blank',
          title: 'Service unavailable',
          status: 503,
          traceId: 'trace-5',
        },
      });
    }
    const id = /projects\/([0-9a-f-]+)\/services/.exec(route.request().url())?.[1] ?? '';
    return route.fulfill({ json: { items: SERVICES[id] ?? [] } });
  });
  // The staging board of the shop: payments has 2.9.0 in prod and 2.10.0 in dev.
  await page.route(/\/api\/v1\/projects\/([0-9a-f-]+)\/staging(\?.*)?$/, (route) => {
    const id = /projects\/([0-9a-f-]+)\/staging/.exec(route.request().url())?.[1] ?? '';
    const released = (version: string) => ({
      latestReleased: { serviceVersionId: version, version, actualAt: '2027-01-05T10:00:00Z' },
    });
    const rows =
      id === SHOP
        ? [
            {
              serviceId: '00000000-0000-4000-8000-000000000a01',
              serviceName: 'payments',
              cells: [
                { stageId: 'd', requirement: 'optional', ...released('2.10.0') },
                { stageId: 'p', requirement: 'mandatory', ...released('2.9.0') },
              ],
            },
          ]
        : [];
    return route.fulfill({
      json: {
        projectId: id,
        stages: [
          { id: 'd', name: 'dev', position: 1 },
          { id: 'p', name: 'prod', position: 2 },
        ],
        rows,
      },
    });
  });
  await page.goto(path);
}

test.describe('services table', () => {
  test('REQ-SVC-009: a line shows the version in each stage', async ({ page }) => {
    await open(page, '/services');
    const payments = svcRows(page).filter({ hasText: 'payments' });
    await expect(payments.getByTestId('service-stages')).toHaveText('dev 2.10.0 · prod 2.9.0');
    await expect(header(page, 'Purl')).toHaveCount(0);
    await expect(header(page, 'Created')).toHaveCount(0);
  });

  test('REQ-SVC-009: choosing a tag narrows the list', async ({ page }) => {
    await open(page, '/services');
    await page.getByRole('button', { name: 'team: checkout' }).click();
    await expect(page.locator('[data-testid="service-name"] a')).toHaveText(['payments']);
    await expect(page).toHaveURL(/q=team%3Dcheckout|q=team=checkout/);
  });

  test('lists the services of every project in one table, archived ones hidden', async ({
    page,
  }) => {
    await open(page, '/services');
    await expect(svcRows(page)).toHaveCount(3);
    expect(await names(page)).toEqual(['cart', 'orders', 'payments']);
    const payments = svcRows(page).filter({ hasText: 'payments' });
    await expect(payments).toContainText('shop');
    await expect(payments).toContainText('2.10.0');
    await expect(payments).toContainText('Takes the money');
    await expect(payments.getByTestId('service-tags')).toContainText('team: checkout');
    await expect(byId(page, 'row-count')).toHaveText('3 of 3 services');
  });

  test('the service name opens the service, the project name the project', async ({ page }) => {
    await open(page, '/services');
    const payments = svcRows(page).filter({ hasText: 'payments' });
    expect(await payments.locator('[data-testid="service-name"] a').getAttribute('href')).toBe(
      `/projects/${SHOP}/services/00000000-0000-4000-8000-00000000` + '0a01',
    );
    expect(await payments.locator('[data-testid="project-link"] a').getAttribute('href')).toBe(
      `/projects/${SHOP}`,
    );
  });

  test('a header click sorts, the second click reverses, the order is in the URL', async ({
    page,
  }) => {
    await open(page, '/services');
    await header(page, 'Service').click();
    await expect.poll(() => names(page)).toEqual(['payments', 'orders', 'cart']);
    await expect(page).toHaveURL(/sort=-name/);
    await header(page, 'Latest version').click();
    await expect(header(page, 'Latest version')).toHaveAttribute('aria-sort', 'ascending');
    await expect.poll(() => names(page)).toEqual(['cart', 'orders', 'payments']);
  });

  test('a text filter, the project filter and the archived switch narrow the rows', async ({
    page,
  }) => {
    await open(page, '/services');
    await byId(page, 'filter-q').locator('input').fill('checkout');
    await expect(svcRows(page)).toHaveCount(1);
    await expect(page).toHaveURL(/q=checkout/);
    await expect(byId(page, 'row-count')).toHaveText('1 of 3 services');
    await byId(page, 'filter-q').locator('input').fill('');
    await byId(page, 'filter-archived').locator('input').click();
    await expect(svcRows(page)).toHaveCount(4);
    await expect(svcRows(page).filter({ hasText: 'old-billing' })).toContainText('archived');
  });

  test('filters from the URL are applied on load', async ({ page }) => {
    await open(page, `/services?project=${WEB}&sort=-name`);
    await expect(svcRows(page)).toHaveCount(1);
    expect(await names(page)).toEqual(['cart']);
  });

  test('no services and a failed load each have a state', async ({ page }) => {
    await open(page, '/services?q=nothing-like-this');
    await expect(byId(page, 'empty-state')).toBeVisible();
    const failing = await page.context().newPage();
    await open(failing, '/services', true);
    await expect(byId(failing, 'error-state')).toContainText('trace-5');
  });

  test('has no accessibility violations', async ({ page }) => {
    await open(page, '/services');
    await expect(svcRows(page)).toHaveCount(3);
    const result = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
      .analyze();
    expect(result.violations.map((v) => `${v.id}: ${v.help}`)).toEqual([]);
  });

  test('1200 services of one project are read in full and rendered lazily', async ({ page }) => {
    await mockBackend(page, { roles: ['viewer'] });
    const many = Array.from({ length: 1200 }, (_, i) =>
      service(
        `${(0x1000 + i).toString(16).padStart(4, '0')}`,
        SHOP,
        `svc-${String(i).padStart(4, '0')}`,
      ),
    );
    const cursors: (string | null)[] = [];
    await page.route(/\/api\/v1\/projects(\?.*)?$/, (route) =>
      route.fulfill({ json: { items: PROJECTS.slice(0, 1) } }),
    );
    await page.route(/\/api\/v1\/projects\/([0-9a-f-]+)\/services(\?.*)?$/, (route) => {
      const url = new URL(route.request().url());
      const cursor = url.searchParams.get('cursor');
      cursors.push(cursor);
      const at = cursor ? Number(cursor) : 0;
      const limit = Number(url.searchParams.get('limit') ?? '50');
      const items = many.slice(at, at + limit);
      return route.fulfill({
        json: { items, ...(at + limit < many.length ? { nextCursor: String(at + limit) } : {}) },
      });
    });
    await page.goto('/services');
    await expect(byId(page, 'row-count')).toContainText('1200 of 1200 services');
    expect(cursors).toEqual([null, '200', '400', '600', '800', '1000']);
    await expect(byId(page, 'cut')).toHaveCount(0);
    // only the first 100 rows are in the DOM, the rest follows on scroll
    await expect(svcRows(page)).toHaveCount(100);
    // scrolling to the end of the table loads the next rows by itself
    await expect(async () => {
      await byId(page, 'more')
        .scrollIntoViewIfNeeded({ timeout: 500 })
        .catch(() => undefined);
      await expect(svcRows(page)).toHaveCount(1200, { timeout: 500 });
    }).toPass({ timeout: 20000 });
    await expect(byId(page, 'more')).toHaveCount(0);
  });
});
