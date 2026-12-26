import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend } from './mock-backend';
import { mockPackages } from './mock-packages';

const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);
const nodes = (page: Page, kind: string) =>
  page.locator(`[data-testid="explore-node"][data-kind="${kind}"]`);
const id = (n: number) => `00000000-0000-4000-8000-${String(n).padStart(12, '0')}`;
const PROJECT = id(1);
const TRAIN = id(101);
const PAYMENTS = id(201);
const AUTH = id(202);
const EXPRESS = id(301);
const OTHER_TRAIN = id(102);
const QS = id(302);

const stage = (stageName: string, state: string) => ({
  stageId: `stage-${stageName}`,
  stageName,
  requirement: 'optional',
  state,
});
const dependency = (target: object, n: number) => ({
  id: id(900 + n),
  serviceVersionId: PAYMENTS,
  target,
  source: 'sbom',
  audit: {},
});

async function open(
  page: Page,
  path: string,
  options: { empty?: boolean; fail?: boolean; two?: boolean; rolledBack?: boolean } = {},
): Promise<{ ranges: string[] }> {
  const seen = { ranges: [] as string[] };
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.clock.setFixedTime(new Date('2026-12-17T10:00:00Z'));
  await mockBackend(page, { roles: ['viewer'] });
  await mockPackages(page);
  await page.route(/\/api\/v1\/timeline\?/, (route) => {
    const q = new URL(route.request().url()).searchParams;
    seen.ranges.push(`${q.get('from')}..${q.get('to')}`);
    if (options.fail) {
      return route.fulfill({
        status: 503,
        contentType: 'application/problem+json',
        json: { type: 'about:blank', title: 'Unavailable', status: 503, traceId: 'trace-99' },
      });
    }
    const items = options.empty
      ? []
      : [
          {
            train: {
              id: TRAIN,
              projectId: PROJECT,
              name: 'RT-2026.12',
              startDate: '2026-12-01',
              endDate: '2026-12-19',
              archived: false,
              audit: {},
            },
            milestones: [{ name: 'code freeze', plannedDate: '2026-12-10', state: 'open' }],
            stageWindows: [],
          },
          ...(options.two
            ? [
                {
                  train: {
                    id: OTHER_TRAIN,
                    projectId: PROJECT,
                    name: 'RT-2026.11',
                    startDate: '2026-11-01',
                    endDate: '2026-11-20',
                    archived: false,
                    audit: {},
                  },
                  milestones: [],
                  stageWindows: [],
                },
              ]
            : []),
        ];
    return route.fulfill({ json: { items, truncated: false } });
  });
  await page.route(/\/api\/v1\/trains\/[^/]+\/members$/, (route) =>
    route.fulfill({
      json: {
        items: route.request().url().includes(OTHER_TRAIN)
          ? [
              {
                id: id(203),
                serviceId: id(13),
                serviceName: 'orders',
                projectId: PROJECT,
                version: '9.0.0',
                tags: {},
                archived: false,
                audit: {},
                stages: [stage('dev', 'released')],
              },
            ]
          : [
              {
                id: PAYMENTS,
                serviceId: id(11),
                serviceName: 'payments',
                projectId: PROJECT,
                version: '2.4.0',
                tags: {},
                archived: false,
                audit: {},
                stages: [
                  {
                    ...stage('dev', 'released'),
                    actualAt: '2026-12-05T10:00:00Z',
                    ...(options.rolledBack ? { rolledBackAt: '2026-12-06T10:00:00Z' } : {}),
                  },
                  { ...stage('qa', 'planned'), plannedDate: '2026-12-12' },
                  stage('prod', 'notPlanned'),
                ],
              },
            ],
      },
    }),
  );
  await page.route(/\/api\/v1\/service-versions\/[^/]+\/dependencies(\?.*)?$/, (route) => {
    const url = new URL(route.request().url());
    const version = url.pathname.split('/')[4];
    let items: object[] = [];
    if (url.searchParams.get('parentPackageId') === EXPRESS) {
      items = [
        dependency(
          {
            kind: 'package',
            packageId: QS,
            key: 'qs',
            purlMissing: true,
            name: 'qs',
            version: '6.0.0',
          },
          3,
        ),
      ];
    } else if (version === PAYMENTS && !url.searchParams.get('parentPackageId')) {
      items = [
        dependency(
          {
            kind: 'serviceVersion',
            serviceVersionId: AUTH,
            serviceId: id(12),
            serviceName: 'auth',
            projectId: PROJECT,
            version: '1.3.0',
          },
          1,
        ),
        dependency(
          {
            kind: 'package',
            packageId: EXPRESS,
            key: 'express',
            purlMissing: true,
            name: 'express',
            version: '4.19.0',
          },
          2,
        ),
      ];
    }
    return route.fulfill({ json: { items } });
  });
  await page.goto(path);
  return seen;
}

test.describe('search tabs and explore graph (REQ-PKG-006, REQ-PKG-007)', () => {
  test('search is the first tab and explore loads nothing until it is opened', async ({ page }) => {
    const seen = await open(page, '/search');
    await expect(byId(page, 'search-q')).toBeVisible();
    await expect(byId(page, 'tab-search')).toHaveAttribute('aria-current', 'page');
    expect(seen.ranges).toEqual([]);
    await byId(page, 'tab-explore').click();
    await expect(page).toHaveURL(/tab=explore/);
    await expect(byId(page, 'search-q')).toHaveCount(0);
    await expect(nodes(page, 'release')).toHaveCount(1);
    await byId(page, 'tab-search').click();
    await expect(byId(page, 'search-q')).toBeVisible();
    await expect(page).not.toHaveURL(/tab=/);
  });

  test('the graph shows the release, its service with version, the stages and the sub-service', async ({
    page,
  }) => {
    await open(page, '/search?tab=explore');
    await expect(nodes(page, 'release')).toContainText(['RT-2026.12']);
    await expect(nodes(page, 'service')).toContainText(['payments 2.4.0']);
    await expect(nodes(page, 'sub-service')).toContainText(['auth 1.3.0']);
    await expect(nodes(page, 'stage')).toContainText(['dev', 'qa']);
    await expect(nodes(page, 'component')).toHaveCount(0);
    await expect(byId(page, 'explore-link')).toHaveCount(4);
  });

  test('REQ-SCH-015: the link of a rolled back version to its stage is dashed', async ({
    page,
  }) => {
    await open(page, '/search?tab=explore', { rolledBack: true });
    const link = page.locator('[data-testid="explore-link"].rolled-back');
    await expect(link).toHaveCount(1);
    await expect(link).not.toHaveCSS('stroke-dasharray', 'none');
    await expect(link.locator('title')).toHaveText('rolled back');
    await expect(page.locator('[data-testid="explore-link"]:not(.rolled-back)').first()).toHaveCSS(
      'stroke-dasharray',
      'none',
    );
  });

  test('the time range is 3 months by default and can be 6 or 12, kept in the URL', async ({
    page,
  }) => {
    const seen = await open(page, '/search?tab=explore');
    await expect.poll(() => seen.ranges).toEqual(['2026-09-17..2026-12-17']);
    await byId(page, 'explore-range-6').click();
    await expect(page).toHaveURL(/months=6/);
    await expect.poll(() => seen.ranges.at(-1)).toBe('2026-06-17..2026-12-17');
    await byId(page, 'explore-range-12').click();
    await expect.poll(() => seen.ranges.at(-1)).toBe('2025-12-17..2026-12-17');
    await expect(byId(page, 'explore-range-12')).toHaveAttribute('aria-pressed', 'true');
  });

  test('a service opens its components, a component opens its sub-components', async ({ page }) => {
    await open(page, '/search?tab=explore');
    await nodes(page, 'service').locator('rect').first().click();
    await byId(page, 'explore-expand').click();
    await expect(nodes(page, 'component')).toContainText(['express 4.19.0']);
    await nodes(page, 'component').locator('rect').first().click();
    await byId(page, 'explore-expand').click();
    await expect(nodes(page, 'component')).toHaveCount(2);
    await expect(nodes(page, 'component').nth(1)).toContainText('qs 6.0.0');
  });

  test('the same graph is available as a table, usable from the keyboard', async ({ page }) => {
    await open(page, '/search?tab=explore');
    await expect(nodes(page, 'release')).toHaveCount(1);
    await byId(page, 'explore-as-table').click();
    await expect(byId(page, 'explore-table').locator('tbody tr')).toHaveCount(5);
    const select = byId(page, 'explore-table')
      .locator('tbody tr')
      .getByRole('link', { name: 'payments 2.4.0' });
    await select.focus();
    await page.keyboard.press('Enter');
    await expect(byId(page, 'explore-details')).toContainText('payments 2.4.0');
  });

  test('selecting a release grays out what is not on its path (REQ-PKG-008)', async ({ page }) => {
    await open(page, '/search?tab=explore', { two: true });
    const dimmed = page.locator('[data-testid="explore-node"].dim');
    await expect(nodes(page, 'release')).toHaveCount(2);
    await expect(dimmed).toHaveCount(0);
    await nodes(page, 'release').filter({ hasText: 'RT-2026.12' }).click();
    await expect(dimmed).toHaveText(['RT-2026.11', 'orders 9.0.0']);
    await byId(page, 'explore-close').click();
    await expect(dimmed).toHaveCount(0);
  });

  test('selecting a stage grays out what is not in that stage (REQ-PKG-008)', async ({ page }) => {
    await open(page, '/search?tab=explore', { two: true });
    await expect(nodes(page, 'release')).toHaveCount(2);
    await nodes(page, 'stage').filter({ hasText: 'qa' }).click();
    const dimmed = page.locator('[data-testid="explore-node"].dim');
    await expect(dimmed).toHaveCount(3);
    for (const name of ['RT-2026.11', 'orders 9.0.0', 'dev']) {
      await expect(dimmed.filter({ hasText: name })).toHaveCount(1);
    }
  });

  test('the details are on the left of the graph, with dates (REQ-PKG-009)', async ({ page }) => {
    await open(page, '/search?tab=explore');
    await expect(nodes(page, 'release')).toHaveCount(1);
    await nodes(page, 'release').locator('rect').first().click();
    const details = byId(page, 'explore-details');
    await expect(details).toContainText('01-12-2026');
    await expect(details).toContainText('19-12-2026');
    await expect(details).toContainText('code freeze');
    const left = (await details.boundingBox())!.x;
    expect(left).toBeLessThan((await page.locator('app-flow-graph').boundingBox())!.x);
    await nodes(page, 'service').locator('rect').first().click();
    await expect(details).toContainText('Released 05-12-2026');
    await expect(details).toContainText('Planned 12-12-2026');
  });

  test('a range without releases says so', async ({ page }) => {
    await open(page, '/search?tab=explore', { empty: true });
    await expect(byId(page, 'explore-empty')).toBeVisible();
  });

  test('a failed load shows the trace ID', async ({ page }) => {
    await open(page, '/search?tab=explore', { fail: true });
    await expect(byId(page, 'error-state')).toContainText('trace-99');
  });

  test('has no accessibility violations', async ({ page }) => {
    await open(page, '/search?tab=explore');
    await expect(nodes(page, 'release')).toHaveCount(1);
    await nodes(page, 'service').locator('rect').first().click();
    await expect(byId(page, 'explore-details')).toBeVisible();
    const result = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
      .analyze();
    expect(result.violations.map((v) => `${v.id}: ${v.help}`)).toEqual([]);
  });
});
