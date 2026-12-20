import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend, type Scenario } from './mock-backend';
import { ENTRIES, RANGE, mockSchedule, type Schedule } from './mock-schedule';

const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);
const input = (page: Page, id: string) => page.locator(`[data-testid="${id}"] input`);
const rows = (page: Page) => byId(page, 'schedule-table').locator('tbody tr');
// The table keeps a second header that sticks to the top: that is the one a reader clicks.
const header = (page: Page, name: string) =>
  byId(page, 'schedule-table')
    .locator('th')
    .filter({ hasText: new RegExp(`^${name}$`) })
    .first();
const services = (page: Page) => byId(page, 'row-service');

async function open(page: Page, path: string, entries = ENTRIES, fail = false): Promise<Schedule> {
  const scenario: Scenario = { roles: ['viewer'] };
  // These tests page by hand with the "Show more" button; scrolling would load the pages by itself.
  await page.addInitScript(() => {
    Object.defineProperty(window, 'IntersectionObserver', { value: undefined });
  });
  await mockBackend(page, scenario);
  const schedule = await mockSchedule(page, entries, { fail });
  await page.goto(path);
  return schedule;
}

async function axe(page: Page) {
  const result = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
    .analyze();
  return result.violations.map((v) => `${v.id}: ${v.help} (${v.nodes.length})`);
}

test.describe('schedule table', () => {
  test('asks for 30 days back and 60 days ahead when no range is chosen', async ({ page }) => {
    const s = await open(page, '/releases', []);
    await expect(byId(page, 'empty-state')).toBeVisible();
    const q = s.requests[0];
    const days = (Date.parse(q.get('to') ?? '') - Date.parse(q.get('from') ?? '')) / 86_400_000;
    expect(days).toBe(90);
    expect(q.get('sort')).toBe('date');
  });

  test('shows the rows of the range, three per page, with a count', async ({ page }) => {
    await open(page, RANGE);
    await expect(rows(page)).toHaveCount(3);
    await expect(byId(page, 'row-count')).toHaveText('3 entries so far');
    await byId(page, 'more').click();
    await expect(rows(page)).toHaveCount(6);
    await byId(page, 'more').click();
    await expect(rows(page)).toHaveCount(7);
    await expect(byId(page, 'more')).toHaveCount(0);
    await expect(byId(page, 'row-count')).toHaveText('7 entries');
  });

  test('sorts by a column header and keeps the sort in the URL', async ({ page }) => {
    const s = await open(page, `${RANGE}&sort=serviceName`);
    await expect(services(page)).toHaveText(['cart', 'cart', 'orders']);
    await expect(
      byId(page, 'schedule-table').locator('th[aria-sort="ascending"]').first(),
    ).toContainText('Service');
    await header(page, 'Service').click();
    await expect(services(page)).toHaveText(['payments', 'payments', 'payments']);
    await expect(page).toHaveURL(/sort=-serviceName/);
    expect(s.requests.at(-1)?.get('sort')).toBe('-serviceName');
    await header(page, 'Version').click();
    await expect(page).toHaveURL(/sort=version/);
    await expect(
      byId(page, 'schedule-table').locator('th[aria-sort="ascending"]').first(),
    ).toContainText('Version');
  });

  test('filters by state and by late, and the row counts follow', async ({ page }) => {
    const s = await open(page, `${RANGE}&state=released`);
    await expect(rows(page)).toHaveCount(3);
    await expect(byId(page, 'row-state')).toHaveText(['Released', 'Released', 'Released']);
    expect(s.requests.at(-1)?.get('state')).toBe('released');

    await page.goto(`${RANGE}&late=true`);
    await expect(rows(page)).toHaveCount(1);
    await expect(byId(page, 'row-late')).toHaveText('Late');
    expect(s.requests.at(-1)?.get('late')).toBe('true');

    await page.goto(`${RANGE}&late=false&state=planned`);
    await expect(rows(page)).toHaveCount(2);
    await expect(byId(page, 'row-late')).toHaveText(['', '']);
  });

  test('filters by chosen state from the select', async ({ page }) => {
    const s = await open(page, RANGE);
    await byId(page, 'filter-state').click();
    await page.locator('[data-testid="filter-state"] ix-select-item[value="skipped"]').click();
    await expect(rows(page)).toHaveCount(1);
    await expect(page).toHaveURL(/state=skipped/);
    expect(s.requests.at(-1)?.get('state')).toBe('skipped');
  });

  test('searches by text after a short pause', async ({ page }) => {
    const s = await open(page, RANGE);
    await input(page, 'filter-q').fill('orders');
    await expect(rows(page)).toHaveCount(2);
    await expect(page).toHaveURL(/q=orders/);
    expect(s.requests.at(-1)?.get('q')).toBe('orders');
    await input(page, 'filter-q').fill('zzz');
    await expect(byId(page, 'empty-state')).toBeVisible();
  });

  test('changing the range sends it; a bad range is explained and not sent', async ({ page }) => {
    const s = await open(page, RANGE);
    await input(page, 'filter-to').fill('2027-01-31');
    await expect(rows(page)).toHaveCount(3);
    expect(s.requests.at(-1)?.get('to')).toBe('2027-01-31');
    const sent = s.requests.length;
    await input(page, 'filter-to').fill('2026-12-01');
    await expect(byId(page, 'error-range')).toHaveText('The end date is before the start date.');
    await input(page, 'filter-to').fill('2029-01-01');
    await expect(byId(page, 'error-range')).toHaveText('The range is at most 400 days.');
    expect(s.requests.length).toBe(sent);
  });

  test('a row links to its version', async ({ page }) => {
    await open(page, `${RANGE}&sort=serviceName`);
    await byId(page, 'row-version').first().click();
    await expect(page).toHaveURL(/\/versions\//);
  });

  test('shows the problem when the API fails', async ({ page }) => {
    await open(page, RANGE, ENTRIES, true);
    await expect(byId(page, 'error-trace-id')).toContainText('trace-77');
  });

  test('the page passes axe', async ({ page }) => {
    await open(page, RANGE);
    await expect(rows(page)).toHaveCount(3);
    expect(await axe(page)).toEqual([]);
  });
});
