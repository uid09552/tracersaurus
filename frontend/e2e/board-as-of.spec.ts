import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend, type Scenario } from './mock-backend';
import { PROJECT, STAGES, V230, V240, mockVersions, type Versions } from './mock-versions';

const board = `/projects/${PROJECT}/staging`;
const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);
const picker = (page: Page) => byId(page, 'board-date').locator('input');
const cells = (page: Page) => byId(page, 'board-cell');
const banner = (page: Page) => byId(page, 'board-as-of');

async function open(page: Page, scenario: Scenario, path: string): Promise<Versions> {
  // Later than the dates of the mock's releases, so that they are in the past.
  await page.clock.setFixedTime(new Date('2027-03-01T10:00:00Z'));
  await mockBackend(page, scenario);
  const versions = await mockVersions(page);
  versions.events.push({
    id: '00000000-0000-4000-8000-000000999999',
    serviceVersionId: V230,
    stageId: STAGES[2].id,
    kind: 'released',
    // Entered by date: stored at midnight of the day after the one picked.
    actualAt: '2027-01-17T00:00:00Z',
    source: 'manual',
    recordedAt: '2027-02-01T00:00:00Z',
    recordedBy: { kind: 'user', id: 'user-1', displayName: 'Release Manager' },
  });
  await page.goto(path);
  return versions;
}

async function pick(page: Page, date: string) {
  await picker(page).fill(date.replaceAll('-', '/'));
  await picker(page).blur();
}

/** The current board of the mock: 2.4.0 in dev with qa planned, 2.3.0 in qa and prod. */
async function current(page: Page) {
  await expect(cells(page).nth(1)).toContainText('Next: 2.4.0');
  await expect(cells(page).nth(2)).toContainText('2.3.0');
  await expect(banner(page)).toHaveCount(0);
  await expect(page).not.toHaveURL(/asOf=/);
}

async function past(page: Page, date: string) {
  await expect(banner(page)).toContainText(`State at the end of ${date} (UTC)`);
  await expect(cells(page).nth(0)).toContainText('2.4.0');
  await expect(cells(page).nth(1)).not.toContainText('Next:');
  await expect(cells(page).nth(2)).toContainText('Not reached (mandatory)');
  // Withdrawn versions published then are always shown, so there is no choice to make.
  await expect(page.getByTestId('include-archived')).toHaveCount(0);
}

test.describe('the staging board on a past date (REQ-BOARD-007)', () => {
  for (const role of ['user', 'viewer'] as const) {
    test(`shows the state at the end of the picked day to a ${role}`, async ({ page }) => {
      const versions = await open(page, { roles: [role] }, board);
      await current(page);
      await pick(page, '2027-01-16');
      await past(page, '2027-01-16');
      await expect(page).toHaveURL(/[?&]asOf=2027-01-16(&|$)/);
      expect(versions.boards.at(-1)?.get('asOf')).toBe('2027-01-16T23:59:59.999999Z');
      expect(versions.boards[0].has('asOf')).toBe(false);
    });
  }

  test('keeps the date of a shared link, and a cell leads to the version', async ({ page }) => {
    await open(page, { roles: ['viewer'] }, `${board}?asOf=2027-01-16`);
    await past(page, '2027-01-16');
    await expect(picker(page)).toHaveValue('2027/01/16');
    const scan = await new AxeBuilder({ page }).analyze();
    expect(scan.violations.filter((v) => ['critical', 'serious'].includes(v.impact ?? ''))).toEqual(
      [],
    );
    await cells(page).nth(0).getByRole('link', { name: '2.4.0' }).click();
    await expect(page).toHaveURL(new RegExp(`/versions/${V240}$`));
  });

  test('"Today" and the back button change between the dates', async ({ page }) => {
    await open(page, { roles: ['user'] }, board);
    await current(page);
    await expect(byId(page, 'board-today')).toHaveCount(0);
    await pick(page, '2027-01-16');
    await past(page, '2027-01-16');
    await byId(page, 'board-today').click();
    await current(page);
    await expect(picker(page)).toHaveValue('');
    await page.goBack();
    await past(page, '2027-01-16');
  });

  test('shows the current board for today, and no later day can be picked', async ({ page }) => {
    await open(page, { roles: ['user'] }, `${board}?asOf=2027-01-16`);
    await past(page, '2027-01-16');
    await pick(page, '2027-03-01');
    await current(page);
    await byId(page, 'board-date')
      .getByRole('button', { name: /Choose date/ })
      .click();
    await expect(page.getByRole('gridcell', { name: /March 2, 2027/ })).toHaveAttribute(
      'aria-disabled',
      'true',
    );
  });

  for (const value of ['yesterday', '2027-02-30', '2027-05-01']) {
    test(`shows the current board for "${value}" in the URL`, async ({ page }) => {
      const versions = await open(page, { roles: ['user'] }, `${board}?asOf=${value}`);
      await expect(cells(page).nth(1)).toContainText('Next: 2.4.0');
      await expect(banner(page)).toHaveCount(0);
      await expect(byId(page, 'error-state')).toHaveCount(0);
      expect(versions.boards.every((q) => !q.has('asOf'))).toBe(true);
    });
  }

  test('does not use a cursor of one date for another', async ({ page }) => {
    await open(page, { roles: ['user'] }, board);
    const seen: URLSearchParams[] = [];
    // Two pages for every date; the cursor names the date it belongs to.
    await page.route(/\/api\/v1\/projects\/[0-9a-f-]+\/staging(\?.*)?$/, (route) => {
      const query = new URL(route.request().url()).searchParams;
      seen.push(query);
      const day = query.get('asOf')?.slice(0, 10) ?? 'now';
      const second = query.has('cursor');
      return route.fulfill({
        json: {
          projectId: PROJECT,
          stages: [],
          rows: [
            {
              serviceId: `${day}-${second}`,
              serviceName: `${day} ${second ? 'two' : 'one'}`,
              cells: [],
            },
          ],
          ...(second ? {} : { nextCursor: `after-${day}` }),
        },
      });
    });
    const services = byId(page, 'board-service');
    await pick(page, '2027-01-16');
    await expect(services).toHaveText(['2027-01-16 one', '2027-01-16 two']);
    await pick(page, '2027-01-10');
    await expect(services).toHaveText(['2027-01-10 one', '2027-01-10 two']);
    for (const query of seen.filter((q) => q.has('cursor'))) {
      expect(query.get('cursor')).toBe(`after-${query.get('asOf')?.slice(0, 10) ?? 'now'}`);
    }
  });
});
