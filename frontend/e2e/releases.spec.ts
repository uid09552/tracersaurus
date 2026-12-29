import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend } from './mock-backend';
import {
  AUTH,
  CART,
  CHECKOUT,
  EDGES,
  PROJECTS,
  RELEASES,
  WEB,
  idOf,
  mockReleases,
  release,
  stageId,
  type MockRelease,
  type Options,
} from './mock-releases';
import { ENTRIES, mockSchedule } from './mock-schedule';
import { choose } from './select';
import { settled } from './settled';

const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);
const input = (page: Page, id: string) => page.locator(`[data-testid="${id}"] input`);
const tab = (page: Page, name: string) => page.getByRole('tab', { name, exact: true });
const rows = (page: Page) => byId(page, 'releases-table').locator('tbody tr');
const rowOf = (page: Page, service: string) => rows(page).filter({ hasText: service });
const panel = (page: Page) => byId(page, 'dependency-panel');
const center = (page: Page) => byId(page, 'graph-center');
const card = (page: Page, name: string) => byId(page, 'graph-card').filter({ hasText: name });

async function open(
  page: Page,
  path: string,
  options: Options & { roles?: ('user' | 'viewer')[] } = {},
) {
  await page.clock.setFixedTime(new Date('2027-01-04T10:00:00Z'));
  await mockBackend(page, {
    roles: options.roles ?? ['viewer'],
    projects: Object.keys(PROJECTS).map((name) => ({ name, labels: [] })),
  });
  await mockSchedule(page, ENTRIES);
  const releases = await mockReleases(page, options);
  await page.goto(path);
  return releases;
}

async function axe(page: Page) {
  await settled(page);
  const result = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
    .analyze();
  return result.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.html).join(' ')}`);
}

const chosen = async (page: Page, name: string) =>
  expect(tab(page, name)).toHaveAttribute('aria-selected', 'true');

test.describe('tabs (REQ-REL-005)', () => {
  test('REQ-REL-005: the Releases tab is chosen first and the tab survives a reload', async ({
    page,
  }) => {
    await open(page, '/releases');
    await chosen(page, 'Releases');
    await expect(page).toHaveURL(/tab=releases/);
    await tab(page, 'Dependency graph').click();
    await expect(page).toHaveURL(/tab=graph/);
    await page.reload();
    await chosen(page, 'Dependency graph');
  });

  test('REQ-REL-005: an address with late=true shows Stage dates, also once cleared', async ({
    page,
  }) => {
    await open(page, '/releases?late=true');
    await chosen(page, 'Stage dates');
    await expect(byId(page, 'schedule-table').locator('tbody tr')).toHaveCount(1);
    await choose(page, 'filter-late', 'any');
    await expect(page).not.toHaveURL(/late=/);
    await page.reload();
    await chosen(page, 'Stage dates');
  });

  test('REQ-REL-005: an address with a range shows Stage dates, also once cleared', async ({
    page,
  }) => {
    await open(page, '/releases?from=2027-01-01&to=2027-01-31');
    await chosen(page, 'Stage dates');
    await expect(input(page, 'filter-from')).toHaveValue('2027/01/01');
    await input(page, 'filter-from').fill('');
    await input(page, 'filter-to').fill('');
    await page.reload();
    await chosen(page, 'Stage dates');
  });

  test('keyboard: arrows, Home and End move between the tabs', async ({ page }) => {
    await open(page, '/releases');
    await tab(page, 'Releases').focus();
    await page.keyboard.press('ArrowRight');
    await expect(tab(page, 'Dependency graph')).toBeFocused();
    await chosen(page, 'Dependency graph');
    await page.keyboard.press('End');
    await expect(tab(page, 'Stage dates')).toBeFocused();
    await chosen(page, 'Stage dates');
    await page.keyboard.press('ArrowRight');
    await chosen(page, 'Releases');
    await page.keyboard.press('ArrowLeft');
    await chosen(page, 'Stage dates');
    await page.keyboard.press('Home');
    await chosen(page, 'Releases');
  });

  test('Back and forward follow the address; filters come back with their tab', async ({
    page,
  }) => {
    await open(page, '/releases?tab=releases&status=open');
    await tab(page, 'Stage dates').click();
    await chosen(page, 'Stage dates');
    await expect(page).not.toHaveURL(/status=/);
    await page.goBack();
    await chosen(page, 'Releases');
    await expect(page).toHaveURL(/status=open/);
    await page.goForward();
    await chosen(page, 'Stage dates');
    await tab(page, 'Releases').click();
    await expect(page).toHaveURL(/status=open/);
  });

  test('the Stage dates table follows the address while it is open', async ({ page }) => {
    await open(page, '/releases?tab=dates&from=2027-01-01&to=2027-03-31');
    await expect(byId(page, 'schedule-table').locator('tbody tr')).toHaveCount(7);
    await page.getByRole('button', { name: 'Search or run a command' }).click();
    await page.keyboard.type('late releases');
    await page.keyboard.press('Enter');
    await expect(page).toHaveURL(/late=true/);
    await chosen(page, 'Stage dates');
    await expect(byId(page, 'schedule-table').locator('tbody tr')).toHaveCount(1);
  });
});

test.describe('Releases tab (REQ-REL-006)', () => {
  const five: MockRelease[] = [
    release(1, 'shop', 'a', '1', 'dpoo', [, '2027-01-02']),
    release(2, 'shop', 'b', '1', 'dpoo', [, '2027-01-03']),
    release(3, 'shop', 'c', '1', 'dpoo', [, '2027-01-08']),
    release(4, 'shop', 'd', '1', 'dpoo', [, '2027-01-09']),
    release(5, 'shop', 'e', '1', 'dooo', []),
  ];

  test('REQ-REL-006: a count filters the table and the URL', async ({ page }) => {
    await open(page, '/releases', { releases: five, edges: [] });
    await expect(rows(page)).toHaveCount(5);
    await expect(byId(page, 'count-overdue')).toContainText('2');
    await expect(byId(page, 'count-open')).toContainText('3');
    await byId(page, 'count-overdue').click();
    await expect(rows(page)).toHaveCount(2);
    await expect(page).toHaveURL(/status=overdue/);
    await expect(byId(page, 'count-overdue')).toHaveAttribute('aria-pressed', 'true');
    await byId(page, 'count-overdue').click();
    await expect(rows(page)).toHaveCount(5);
    await expect(page).not.toHaveURL(/status=/);
  });

  test('REQ-REL-006: a viewer has neither New release nor Manage dependencies', async ({
    page,
  }) => {
    await open(page, `/releases?release=${CHECKOUT}`);
    await expect(panel(page)).toContainText('auth 2.8.0');
    await expect(byId(page, 'new-release')).toHaveCount(0);
    await expect(byId(page, 'manage-dependencies')).toHaveCount(0);
  });

  test('a user gets New release with the release form, and Manage dependencies', async ({
    page,
  }) => {
    await open(page, `/releases?release=${CHECKOUT}`, { roles: ['user'] });
    await expect(byId(page, 'manage-dependencies')).toHaveAttribute(
      'href',
      `/projects/${PROJECTS['shop']}/versions/${CHECKOUT}`,
    );
    await byId(page, 'new-release').click();
    await expect(byId(page, 'edit-version')).toBeVisible();
    expect(await axe(page)).toEqual([]);
  });

  test('New release creates the version and reads the list again', async ({ page }) => {
    const seen = await open(page, '/releases', { roles: ['user'] });
    const writes: string[] = [];
    await page.route(/\/projects\/[^/]+\/services\?/, (route) =>
      route.fulfill({ json: { items: [{ id: 'svc-1', name: 'checkout' }] } }),
    );
    await page.route(/\/projects\/[^/]+\/trains(\?.*)?$/, (route) =>
      route.fulfill({ json: { items: [] } }),
    );
    await page.route(/\/(services\/[^/]+\/versions\/[^/]+|stage-events)$/, (route) => {
      writes.push(`${route.request().method()} ${new URL(route.request().url()).pathname}`);
      return route.fulfill({ status: 201, json: { id: 'new-version' } });
    });
    await expect(rows(page)).toHaveCount(9);
    const reads = seen.lists.length;
    await byId(page, 'new-release').click();
    await choose(page, 'edit-project', PROJECTS['shop']);
    await choose(page, 'edit-service', 'svc-1');
    await input(page, 'edit-version').fill('3.5.0');
    await choose(page, 'edit-stage', stageId('shop', 'prod'));
    await input(page, 'edit-date').fill('2027/01/20');
    await byId(page, 'edit-save').click();
    await expect(byId(page, 'release-saved')).toHaveText('3.5.0 saved');
    expect(writes).toEqual([
      'PUT /api/v1/services/svc-1/versions/3.5.0',
      'POST /api/v1/service-versions/new-version/stage-events',
    ]);
    await expect.poll(() => seen.lists.length).toBeGreaterThan(reads);
  });

  test('a row shows version, next date, stages, dependencies and status in words', async ({
    page,
  }) => {
    await open(page, '/releases');
    const row = rowOf(page, 'checkout');
    await expect(row.getByRole('link', { name: '3.4.0' })).toHaveAttribute(
      'href',
      `/projects/${PROJECTS['shop']}/versions/${CHECKOUT}`,
    );
    await expect(row).toContainText('shop');
    await expect(row).toContainText('07-01-2027');
    await expect(row).toContainText('staging · in 3 days');
    await expect(row).toContainText('2 of 4 stages');
    await expect(row.getByRole('listitem').filter({ hasText: 'staging' })).toContainText('planned');
    await expect(row).toContainText('3 upstream1 downstream');
    await expect(row).toContainText('auth 2.8.0: prod planned 11-01-2027, too late');
    await expect(row.getByTestId('release-status')).toContainText('At risk');
    await expect(rowOf(page, 'analytics').getByTestId('release-status')).toContainText('Overdue');
    await expect(rowOf(page, 'analytics')).toContainText('qa · 2 days overdue');
    await expect(rowOf(page, 'cart').getByTestId('release-status')).toContainText('Not planned');
    await expect(rowOf(page, 'cart')).toContainText('released on dev');
    await expect(rowOf(page, 'billing').getByTestId('release-status')).toContainText('Released');
  });

  test('the filters go to the API and the URL', async ({ page }) => {
    const seen = await open(page, '/releases');
    await input(page, 'filter-q').fill('check');
    await expect(rows(page)).toHaveCount(1);
    await expect(page).toHaveURL(/q=check/);
    await input(page, 'filter-q').fill('');
    await choose(page, 'filter-project', PROJECTS['platform']);
    await expect(rows(page)).toHaveCount(3);
    await expect(page).toHaveURL(new RegExp(`project=${PROJECTS['platform']}`));
    await choose(page, 'filter-stage', stageId('platform', 'prod'));
    await expect.poll(() => seen.lists.at(-1)?.get('stageId')).toBe(stageId('platform', 'prod'));
    await choose(page, 'filter-status', 'overdue');
    await expect(byId(page, 'empty-state')).toContainText('No releases in this time range');
    await choose(page, 'filter-status', 'any');
    await input(page, 'filter-from').fill('2027/01/01');
    await expect.poll(() => seen.lists.at(-1)?.get('from')).toBe('2027-01-01');
    await expect(page).toHaveURL(/from=2027-01-01/);
    const sent = seen.lists.length;
    await input(page, 'filter-to').fill('2026/12/01');
    await expect(byId(page, 'error-range')).toHaveText('The end date is before the start date.');
    expect(seen.lists.length).toBe(sent);
  });

  test('rows load page by page and the count says so', async ({ page }) => {
    await open(page, '/releases', { pageSize: 4 });
    await expect(rows(page)).toHaveCount(4);
    await expect(byId(page, 'row-count')).toHaveText('4 of 9 releases');
    await byId(page, 'more').click();
    await expect(rows(page)).toHaveCount(8);
    await byId(page, 'more').click();
    await expect(byId(page, 'row-count')).toHaveText('9 releases');
    await expect(byId(page, 'more')).toHaveCount(0);
  });

  test('an expired cursor starts again at the first page', async ({ page }) => {
    const seen = await open(page, '/releases', { pageSize: 4, cursorExpired: true });
    await byId(page, 'more').click();
    await expect.poll(() => seen.lists.length).toBe(3);
    expect(seen.lists[2].get('cursor')).toBeNull();
    await expect(rows(page)).toHaveCount(4);
    await expect(byId(page, 'restarted')).toContainText('first page');
    await expect(byId(page, 'error-state')).toHaveCount(0);
  });

  test('too many releases ask for a shorter range', async ({ page }) => {
    await open(page, '/releases', { listStatus: 422 });
    await expect(byId(page, 'error-range')).toContainText('shorter');
    await expect(byId(page, 'releases-table')).toHaveCount(0);
  });

  test('another failure shows the trace ID', async ({ page }) => {
    await open(page, '/releases', { listStatus: 503 });
    await expect(byId(page, 'error-trace-id')).toContainText('trace-rel');
    await expect(byId(page, 'releases-table')).toHaveCount(0);
  });

  test('a late answer does not overwrite a newer one', async ({ page }) => {
    let free = () => {};
    const held = new Promise<void>((resolve) => (free = resolve));
    await open(page, '/releases', {
      delay: (url) => (url.searchParams.get('status') === 'overdue' ? held : undefined),
    });
    await expect(rows(page)).toHaveCount(9);
    await byId(page, 'count-overdue').click();
    await byId(page, 'count-released').click();
    await expect(rows(page)).toHaveCount(2);
    const answered = page.waitForResponse(/status=overdue/);
    free();
    await answered;
    await expect(rows(page)).toHaveCount(2);
    await expect(rowOf(page, 'analytics')).toHaveCount(0);
  });
});

test.describe('tags (REQ-REL-007)', () => {
  const cases: [string, string | null][] = [
    ['https://wiki.example/r/34', 'docs · wiki.example'],
    ['http://ci.example:8080/42', 'docs · ci.example:8080'],
    ['javascript:alert(1)', null],
    ['//evil.example', null],
    ['https:evil.example', null],
    ['https://user:pw@example.org', null],
    ['https://@evil.example', null],
    ['see https://wiki.example', null],
    ['4f2a9c1', null],
  ];
  for (const [value, link] of cases) {
    test(`REQ-REL-007: ${value} is shown as ${link ? 'a link' : 'text'}`, async ({ page }) => {
      const only = release(1, 'shop', 'checkout', '3.4.0', 'dpoo', [, '2027-01-08'], {
        docs: value,
      });
      await open(page, '/releases', { releases: [only], edges: [] });
      const tags = rowOf(page, 'checkout').getByTestId('release-tags');
      if (link) {
        const a = tags.getByRole('link', { name: link });
        await expect(a).toHaveAttribute('href', new URL(value).href);
        await expect(a).toHaveAttribute('target', '_blank');
        await expect(a).toHaveAttribute('rel', 'noopener noreferrer');
      } else {
        await expect(tags).toContainText(`docs: ${value}`);
        await expect(tags.getByRole('link')).toHaveCount(0);
      }
    });
  }

  test('a row shows four tags, links first, and the rest in the panel', async ({ page }) => {
    await open(page, '/releases');
    const tags = rowOf(page, 'checkout').getByTestId('release-tags');
    await expect(tags.getByRole('link')).toHaveCount(3);
    await expect(tags).toContainText('commit: 4f2a9c1');
    await expect(tags).not.toContainText('owner');
    await tags.getByRole('button', { name: '+2 more' }).click();
    await expect(panel(page)).toContainText('owner: team-checkout');
    await expect(panel(page)).toContainText('window: evening');
  });
});

test.describe('side panel (REQ-REL-008)', () => {
  test('REQ-REL-008: it shows the releases around the open one and leads to the graph', async ({
    page,
  }) => {
    await open(page, '/releases');
    await rowOf(page, 'checkout')
      .getByRole('button', { name: /Show dependencies/ })
      .click();
    await expect(page).toHaveURL(new RegExp(`release=${CHECKOUT}`));
    const auth = panel(page).getByTestId('link-row').filter({ hasText: 'auth 2.8.0' });
    await expect(auth).toContainText('At risk');
    await expect(auth).toContainText('prod planned 11-01-2027, too late');
    await expect(
      panel(page).getByTestId('link-row').filter({ hasText: 'web 4.2.0' }),
    ).toContainText('waits for checkout 3.4.0: prod planned 08-01-2027');
    await expect(panel(page).getByTestId('count-upstream')).toHaveText('3');
    await expect(panel(page).getByTestId('count-downstream')).toHaveText('1');
    await expect(panel(page).getByTestId('count-risk')).toHaveText('1');
    await panel(page).getByRole('link', { name: 'View in dependency graph' }).click();
    await chosen(page, 'Dependency graph');
    await expect(center(page)).toContainText('checkout 3.4.0');
  });

  test('a name filter narrows both lists; closing returns the focus to the row', async ({
    page,
  }) => {
    await open(page, `/releases?release=${CHECKOUT}`);
    await input(page, 'panel-filter').fill('web');
    await expect(panel(page).getByTestId('link-row')).toHaveCount(1);
    await byId(page, 'panel-close').click();
    await expect(panel(page)).toHaveCount(0);
    await expect(page).not.toHaveURL(/release=/);
    await expect(
      rowOf(page, 'checkout').getByRole('button', { name: /Show dependencies/ }),
    ).toBeFocused();
  });

  test('more than 100 on a side is said, with a link to the version page', async ({ page }) => {
    await open(page, `/releases?release=${CHECKOUT}`, { truncated: [CHECKOUT] });
    const note = panel(page).getByTestId('truncated');
    await expect(note).toContainText('More than 100');
    await expect(note.getByRole('link')).toHaveAttribute(
      'href',
      `/projects/${PROJECTS['shop']}/versions/${CHECKOUT}`,
    );
  });

  test('an unknown release says so, without breaking the table', async ({ page }) => {
    await open(page, `/releases?release=${idOf(999)}`);
    await expect(panel(page)).toContainText('Release not found');
    await expect(rows(page)).toHaveCount(9);
  });
});

test.describe('dependency graph (REQ-REL-009)', () => {
  test('REQ-REL-009: choosing a card walks along the graph, Back returns', async ({ page }) => {
    await open(page, `/releases?tab=graph&release=${CHECKOUT}`);
    await expect(center(page)).toContainText('checkout 3.4.0');
    await expect(card(page, 'auth')).toHaveAttribute('data-side', 'upstream');
    await expect(card(page, 'web')).toHaveAttribute('data-side', 'downstream');
    await card(page, 'auth').click();
    await expect(center(page)).toContainText('auth 2.8.0');
    await expect(center(page)).toBeFocused();
    await expect(byId(page, 'graph-announce')).toHaveText('Showing auth 2.8.0');
    await expect(card(page, 'checkout')).toHaveAttribute('data-side', 'downstream');
    await page.goBack();
    await expect(center(page)).toContainText('checkout 3.4.0');
  });

  test('REQ-REL-009: a release without links says so', async ({ page }) => {
    await open(page, `/releases?tab=graph&release=${CART}`);
    await expect(center(page)).toContainText('cart 2.0.0');
    await expect(byId(page, 'no-links')).toHaveText('No linked releases');
  });

  test('the graph is used with the keyboard', async ({ page }) => {
    await open(page, `/releases?tab=graph&release=${CHECKOUT}`);
    await card(page, 'web').focus();
    await page.keyboard.press('Enter');
    await expect(center(page)).toContainText('web 4.2.0');
    await expect(center(page)).toBeFocused();
    const area = page.getByRole('region', { name: 'Dependency graph' });
    await area.focus();
    await expect(area).toBeFocused();
  });

  test('cards, lines, banner and table say state, stage, date and origin', async ({ page }) => {
    await open(page, `/releases?tab=graph&release=${CHECKOUT}`);
    await expect(card(page, 'auth')).toContainText('At risk');
    await expect(card(page, 'auth')).toContainText('prod planned 11-01-2027, too late');
    await expect(card(page, 'web')).toContainText(
      'waits for checkout 3.4.0: prod planned 08-01-2027',
    );
    // A date in a card stays on one line.
    const date = card(page, 'web').getByText('08-01-2027', { exact: true });
    await expect(date).toHaveCSS('white-space', 'nowrap');
    await expect(byId(page, 'edge-label')).toHaveText(['Manual', 'SBOM', 'Manual + SBOM', 'SBOM']);
    await expect(byId(page, 'risk-banner')).toContainText(
      'auth 2.8.0 puts this release at risk: prod planned 11-01-2027, too late.',
    );
    const table = byId(page, 'graph-links-table').locator('tbody tr');
    await expect(table).toHaveCount(4);
    await expect(table.first()).toContainText('Upstream');
    await expect(table.first()).toContainText('platform');
    await expect(table.first()).toContainText('Manual');
    await expect(table.first()).toContainText('prod planned 11-01-2027, too late');
    await expect(table.last()).toContainText('waits for checkout 3.4.0: prod planned 08-01-2027');
  });

  for (const scheme of ['light', 'dark']) {
    test(`long service names are not clipped in the cards, ${scheme}`, async ({ page }) => {
      const long = 'customer-notification-preferences-service';
      const releases = RELEASES.map((r) =>
        r.serviceName === 'checkout' || r.serviceName === 'auth'
          ? { ...r, serviceName: `${long}-${r.serviceName}` }
          : r,
      );
      await open(page, `/releases?tab=graph&release=${CHECKOUT}`, { releases });
      await page.evaluate(
        (value) => document.documentElement.setAttribute('data-ix-color-schema', value),
        scheme,
      );
      await expect(center(page)).toContainText(long);
      const cards = byId(page, 'graph-card');
      await expect(cards).toHaveCount(4);
      const clipped = await cards.evaluateAll((all) =>
        all.flatMap((c) => {
          const box = c.getBoundingClientRect();
          return [...c.children]
            .filter((line) => {
              const r = line.getBoundingClientRect();
              return (
                line.scrollWidth > line.clientWidth + 1 ||
                r.top < box.top ||
                r.bottom > box.bottom + 0.5
              );
            })
            .map((line) => line.textContent);
        }),
      );
      expect(clipped).toEqual([]);
    });
  }

  test('zoom from 50 to 200 %, fit and full screen are buttons', async ({ page }) => {
    await open(page, `/releases?tab=graph&release=${CHECKOUT}`);
    const level = byId(page, 'zoom-level');
    await expect(level).toHaveText('100 %');
    await byId(page, 'zoom-in').click();
    await expect(level).toHaveText('110 %');
    for (let i = 0; i < 6; i++) await byId(page, 'zoom-out').click();
    await expect(level).toHaveText('50 %');
    await expect(byId(page, 'zoom-out')).toBeDisabled();
    await page.setViewportSize({ width: 900, height: 800 });
    await byId(page, 'zoom-fit').click();
    await expect(level).not.toHaveText('100 %');
    await byId(page, 'full-screen').click();
    await expect.poll(() => page.evaluate(() => !!document.fullscreenElement)).toBe(true);
    await byId(page, 'full-screen').click();
    await expect.poll(() => page.evaluate(() => !!document.fullscreenElement)).toBe(false);
  });

  test('without a chosen release the first of the list is shown, and search picks one', async ({
    page,
  }) => {
    const seen = await open(page, '/releases?tab=graph');
    await expect(center(page)).toContainText('checkout 3.4.0');
    await input(page, 'release-search').fill('cart');
    await expect.poll(() => seen.lists.at(-1)?.get('q')).toBe('cart');
    await page.getByRole('button', { name: 'cart 2.0.0 (shop)' }).click();
    await expect(center(page)).toContainText('cart 2.0.0');
    await expect(page).toHaveURL(new RegExp(`release=${CART}`));
  });

  test('an unknown release, an empty range and a withdrawn release', async ({ page }) => {
    await open(page, `/releases?tab=graph&release=${idOf(999)}`);
    await expect(byId(page, 'not-found')).toContainText('Release not found');
    const empty = await page.context().newPage();
    await open(empty, '/releases?tab=graph', { releases: [] });
    await expect(byId(empty, 'empty-state')).toContainText('No releases in this time range');
    const gone = await page.context().newPage();
    const releases = RELEASES.map((r) =>
      r.serviceVersionId === AUTH ? { ...r, archived: true } : r,
    );
    await open(gone, `/releases?tab=graph&release=${AUTH}`, { releases, edges: EDGES });
    await expect(center(gone)).toContainText('Withdrawn');
  });

  test('a late detail answer does not overwrite a newer one', async ({ page }) => {
    let free = () => {};
    const held = new Promise<void>((resolve) => (free = resolve));
    await open(page, `/releases?tab=graph&release=${CHECKOUT}`, {
      delay: (url) => (url.pathname.endsWith(AUTH) ? held : undefined),
    });
    await expect(center(page)).toContainText('checkout 3.4.0');
    await card(page, 'auth').click();
    await page.goBack();
    await expect(center(page)).toContainText('checkout 3.4.0');
    const answered = page.waitForResponse((r) => r.url().endsWith(AUTH));
    free();
    await answered;
    await expect(center(page)).toContainText('checkout 3.4.0');
    expect(WEB).toBeTruthy();
  });
});

test.describe('accessibility and layout', () => {
  for (const scheme of ['light', 'dark']) {
    test(`all tabs and the open panel pass axe (${scheme})`, async ({ page }) => {
      await page.addInitScript((value) => {
        document.addEventListener('DOMContentLoaded', () =>
          document.documentElement.setAttribute('data-ix-color-schema', value),
        );
      }, scheme);
      await open(page, `/releases?release=${CHECKOUT}`, { roles: ['user'] });
      await expect(panel(page).getByTestId('link-row').first()).toBeVisible();
      await expect(rows(page)).toHaveCount(9);
      expect(await axe(page)).toEqual([]);
      await tab(page, 'Dependency graph').click();
      await expect(center(page)).toContainText('checkout 3.4.0');
      expect(await axe(page)).toEqual([]);
      await tab(page, 'Stage dates').click();
      await expect(byId(page, 'schedule-table').locator('tbody tr').first()).toBeVisible();
      expect(await axe(page)).toEqual([]);
    });
  }

  test('at 390 px no tab makes the page scroll sideways', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, `/releases?release=${CHECKOUT}`, { roles: ['user'] });
    const fits = () =>
      expect
        .poll(() => page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth))
        .toBeLessThanOrEqual(0);
    const inside = async (id: string) => {
      const box = (await byId(page, id).boundingBox())!;
      expect(box.x).toBeGreaterThanOrEqual(0);
      expect(box.x + box.width).toBeLessThanOrEqual(390);
    };
    await expect(panel(page).getByTestId('link-row').first()).toBeVisible();
    await fits();
    await inside('dependency-panel');
    // The panel lies below the table.
    const table = (await byId(page, 'releases-table').boundingBox())!;
    expect((await panel(page).boundingBox())!.y).toBeGreaterThan(table.y + table.height - 1);
    await tab(page, 'Dependency graph').click();
    await expect(center(page)).toBeVisible();
    await fits();
    await inside('zoom-in');
    await tab(page, 'Stage dates').click();
    await expect(byId(page, 'schedule-table')).toBeVisible();
    await fits();
  });
});

test.describe('links of a row (REQ-REL-006)', () => {
  test('REQ-REL-006: the service name opens the service, the version its page', async ({
    page,
  }) => {
    await open(page, '/releases');
    const link = rowOf(page, 'checkout').getByRole('link', { name: 'checkout', exact: true });
    await expect(link).toHaveAttribute('href', /\/projects\/[^/]+\/services\/[^/]+$/);
    await link.click();
    await expect(page).toHaveURL(/\/services\/[^/]+$/);
    await page.goBack();
    await rowOf(page, 'checkout').getByRole('link', { name: '3.4.0' }).click();
    await expect(page).toHaveURL(/\/versions\/[^/]+$/);
  });
});

test.describe('the row menu (REQ-REL-011)', () => {
  const menu = (page: Page) => byId(page, 'context-menu');
  const items = (page: Page) => menu(page).getByRole('menuitem');
  const actions = (page: Page, name: string) =>
    page.getByRole('button', { name: `Actions for ${name}` });

  /** Answers the reads and changes of one version, and remembers the changes. */
  async function versionApi(page: Page) {
    const changes: unknown[] = [];
    await page.route(`**/api/v1/service-versions/${CHECKOUT}`, (route) => {
      if (route.request().method() === 'PATCH') changes.push(route.request().postDataJSON());
      return route.fulfill({
        headers: { ETag: '"1"' },
        json: { id: CHECKOUT, version: '3.4.0', tags: {}, stages: [] },
      });
    });
    return changes;
  }

  test('REQ-REL-011: a viewer gets by right click only what opens or copies', async ({ page }) => {
    await open(page, '/releases');
    await rowOf(page, 'checkout').click({ button: 'right', position: { x: 5, y: 5 } });
    await expect(items(page)).toHaveText([
      'Open version',
      'Show dependencies',
      'Copy link to version',
      'Open service',
    ]);
    expect(await axe(page)).toEqual([]);
    await page.keyboard.press('Escape');
    await expect(menu(page)).toHaveCount(0);
  });

  test('REQ-REL-011: a link keeps the menu of the browser', async ({ page }) => {
    await open(page, '/releases');
    await rowOf(page, 'checkout').getByRole('link', { name: '3.4.0' }).click({ button: 'right' });
    await expect(menu(page)).toHaveCount(0);
  });

  test('REQ-REL-011: a user edits the tags of a version from the row', async ({ page }) => {
    await open(page, '/releases', { roles: ['user'] });
    const changes = await versionApi(page);
    await actions(page, 'checkout 3.4.0').click();
    await menu(page).getByRole('menuitem', { name: 'Edit version tags…' }).click();
    const editor = byId(page, 'attribute-editor').filter({ visible: true });
    await editor.getByRole('button', { name: /Add/ }).click();
    await editor.locator('input').nth(0).fill('commit');
    await editor.locator('input').nth(1).fill('abc123');
    await byId(page, 'row-save').click();
    await expect.poll(() => changes).toEqual([{ tags: { commit: 'abc123' } }]);
    await expect(byId(page, 'action-done')).toHaveText('Tags saved');
  });

  test('REQ-REL-011: withdrawing asks first', async ({ page }) => {
    await open(page, '/releases', { roles: ['user'] });
    const changes = await versionApi(page);
    const withdraw = async () => {
      await actions(page, 'checkout 3.4.0').click();
      await menu(page).getByRole('menuitem', { name: 'Withdraw version…' }).click();
    };
    await withdraw();
    await byId(page, 'confirm-cancel').click();
    expect(changes).toEqual([]);
    await withdraw();
    await byId(page, 'confirm-ok').click();
    await expect.poll(() => changes).toEqual([{ archived: true }]);
    await expect(byId(page, 'action-done')).toHaveText('checkout 3.4.0 withdrawn');
  });

  const pickItem = async (page: Page, item: string) => {
    await actions(page, 'checkout 3.4.0').click();
    await menu(page).getByRole('menuitem', { name: item }).click();
  };

  test('REQ-REL-011: a user releases a stage from the row', async ({ page }) => {
    await open(page, '/releases', { roles: ['user'] });
    const events: { kind: string; stageId: string }[] = [];
    await page.route(`**/api/v1/service-versions/${CHECKOUT}/stage-events`, (route) => {
      events.push(route.request().postDataJSON());
      return route.fulfill({ status: 201, json: { id: 'e1' } });
    });
    await pickItem(page, 'Plan or release a stage…');
    await byId(page, 'row-save').click();
    await expect(byId(page, 'action-done')).toHaveText('Release changed');
    expect(events).toEqual([expect.objectContaining({ kind: 'released' })]);
  });

  test('REQ-REL-011: a new release starts with the service of the row', async ({ page }) => {
    await open(page, '/releases', { roles: ['user'] });
    await pickItem(page, 'New release of this service…');
    await expect(byId(page, 'new-release-dialog')).toBeVisible();
  });

  test('REQ-REL-011: a user describes and archives the service', async ({ page }) => {
    await open(page, '/releases', { roles: ['user'] });
    const changes: unknown[] = [];
    await page.route(/\/api\/v1\/services\/[0-9a-f-]+$/, (route) => {
      if (route.request().method() === 'PATCH') changes.push(route.request().postDataJSON());
      return route.fulfill({
        headers: { ETag: '"1"' },
        json: { id: 's', name: 'checkout', tags: {}, description: 'old' },
      });
    });
    await pickItem(page, 'Edit service description…');
    await byId(page, 'row-description').locator('textarea').fill('new');
    await byId(page, 'row-save').click();
    await expect(byId(page, 'action-done')).toHaveText('checkout saved');
    await pickItem(page, 'Archive service…');
    await byId(page, 'confirm-ok').click();
    await expect.poll(() => changes).toEqual([{ description: 'new' }, { archived: true }]);
    await byId(page, 'action-undo').click();
    await expect.poll(() => changes.at(-1)).toEqual({ archived: false });
    await expect(byId(page, 'action-done')).toHaveText('checkout restored');
  });
});
