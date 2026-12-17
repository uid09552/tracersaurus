import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend } from './mock-backend';
import {
  ENTRIES,
  MILESTONES,
  TRAIN,
  mockSchedule,
  type MockEntry,
  type MockMilestone,
  type MockTrain,
  type Schedule,
} from './mock-schedule';

const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);
const cell = (page: Page, date: string) =>
  page.locator(`[data-testid="calendar-cell"][data-date="${date}"]`);

async function open(
  page: Page,
  path: string,
  entries: MockEntry[] = ENTRIES,
  fail = false,
  milestones: MockMilestone[] = [],
  timelineFails = false,
): Promise<Schedule> {
  await page.clock.setFixedTime(new Date('2027-01-20T10:00:00Z'));
  await mockBackend(page, { roles: ['viewer'] });
  const schedule = await mockSchedule(page, entries, { fail, milestones, timelineFails });
  await page.goto(path);
  return schedule;
}

const last = (schedule: Schedule) => schedule.requests[schedule.requests.length - 1];

test.describe('release calendar (REQ-SCH-005)', () => {
  test('month view: each entry sits on its date, planned and released told apart, late marked', async ({
    page,
  }) => {
    const schedule = await open(page, '/calendar?date=2027-01-16');
    await expect(byId(page, 'calendar-title')).toHaveText('January 2027');
    await expect(byId(page, 'calendar-cell')).toHaveCount(35);
    expect(last(schedule).get('from')).toBe('2026-12-28');
    expect(last(schedule).get('to')).toBe('2027-01-31');

    const released = cell(page, '2027-01-10').locator('[data-testid="calendar-entry"]');
    await expect(released).toContainText('payments 2.4.0');
    await expect(released).toContainText('dev');
    await expect(released).toHaveAttribute('data-kind', 'released');

    const planned = cell(page, '2027-01-15').locator('[data-testid="calendar-entry"]');
    await expect(planned).toHaveAttribute('data-kind', 'planned');
    await expect(planned).toContainText('Late');
    await expect(cell(page, '2027-01-04')).toContainText('payments 2.3.0');
    await expect(cell(page, '2027-01-20')).toHaveAttribute('data-today', 'true');
    await expect(cell(page, '2026-12-28')).toHaveAttribute('data-in-month', 'false');
  });

  test('week view shows seven days and asks for exactly that week', async ({ page }) => {
    const schedule = await open(page, '/calendar?view=week&date=2027-01-16');
    await expect(byId(page, 'calendar-cell')).toHaveCount(7);
    expect(last(schedule).get('from')).toBe('2027-01-11');
    expect(last(schedule).get('to')).toBe('2027-01-17');
    await expect(cell(page, '2027-01-15')).toContainText('payments 2.4.0');
    await expect(byId(page, 'calendar-title')).toHaveText('Jan 11 – Jan 17, 2027');
  });

  test('the view and the day are in the URL; previous, next and today move them', async ({
    page,
  }) => {
    const schedule = await open(page, '/calendar?date=2027-01-16');
    await byId(page, 'view-week').click();
    await expect(page).toHaveURL(/view=week/);
    await expect(byId(page, 'calendar-cell')).toHaveCount(7);
    await byId(page, 'calendar-next').click();
    await expect(page).toHaveURL(/date=2027-01-23/);
    expect(last(schedule).get('from')).toBe('2027-01-18');
    await byId(page, 'calendar-previous').click();
    await byId(page, 'calendar-previous').click();
    await expect(page).toHaveURL(/date=2027-01-09/);
    await byId(page, 'calendar-today').click();
    await expect(page).not.toHaveURL(/date=/);
    expect(last(schedule).get('from')).toBe('2027-01-18');
    await byId(page, 'view-month').click();
    await expect(page).not.toHaveURL(/view=/);
    await expect(byId(page, 'calendar-title')).toHaveText('January 2027');
  });

  test('filters go to the API and stay in the URL', async ({ page }) => {
    const schedule = await open(page, '/calendar?date=2027-01-16&late=true');
    await expect(byId(page, 'calendar-entry')).toHaveCount(1);
    expect(last(schedule).get('late')).toBe('true');
    await expect(byId(page, 'calendar-entry')).toHaveCount(1);
    await expect(cell(page, '2027-01-15')).toContainText('payments 2.4.0');
    await byId(page, 'calendar-filter-q').locator('input').fill('orders');
    await expect(page).toHaveURL(/q=orders/);
    await expect.poll(() => last(schedule).get('q')).toBe('orders');
    await expect(byId(page, 'calendar-entry')).toHaveCount(0);
  });

  test('all pages of the range are read, a cell shows three and counts the rest', async ({
    page,
  }) => {
    const many: MockEntry[] = Array.from({ length: 5 }, (_, i) => ({
      ...ENTRIES[3],
      serviceVersionId: `00000000-0000-4000-8000-00000000f00${i}`,
      serviceName: `svc${i}`,
      plannedDate: '2027-01-12',
    }));
    const schedule = await open(page, '/calendar?date=2027-01-16', many);
    await expect.poll(() => schedule.requests.length).toBe(2);
    await expect(cell(page, '2027-01-12').locator('[data-testid="calendar-entry"]')).toHaveCount(3);
    await byId(page, 'cell-more').click();
    await expect(page).toHaveURL(/view=week/);
    await expect(page).toHaveURL(/date=2027-01-12/);
    await expect(cell(page, '2027-01-12').locator('[data-testid="calendar-entry"]')).toHaveCount(5);
  });

  test('the table view is one click away and keeps the range and the filters', async ({ page }) => {
    await open(page, '/calendar?date=2027-01-16&late=true');
    const href = await byId(page, 'calendar-table-link').getAttribute('href');
    expect(href).toBe('/releases?from=2026-12-28&to=2027-01-31&late=true');
  });

  test('an entry opens its service version', async ({ page }) => {
    await open(page, '/calendar?date=2027-01-16');
    const link = cell(page, '2027-01-10').locator('a');
    expect(await link.getAttribute('href')).toMatch(/^\/projects\/[^/]+\/versions\/[^/]+$/);
  });

  test('an empty month still shows the grid, a failed load shows the trace ID', async ({
    page,
  }) => {
    await open(page, '/calendar?date=2030-05-10');
    await expect(byId(page, 'calendar-cell')).toHaveCount(35);
    await expect(byId(page, 'calendar-entry')).toHaveCount(0);
    const failing = await page.context().newPage();
    await open(failing, '/calendar?date=2027-01-16', ENTRIES, true);
    await expect(byId(failing, 'error-state')).toContainText('trace-77');
  });

  test('milestones of the release trains sit on their planned day, late and reached told apart', async ({
    page,
  }) => {
    const schedule = await open(page, '/calendar?date=2027-01-16', ENTRIES, false, MILESTONES);
    const reached = cell(page, '2027-01-12').locator('[data-testid="calendar-milestone"]');
    await expect(reached).toContainText('code freeze');
    await expect(reached).toContainText(TRAIN.name);
    await expect(reached).toHaveAttribute('data-state', 'reached');
    const late = cell(page, '2027-01-18').locator('[data-testid="calendar-milestone"]');
    await expect(late).toContainText('go/no-go');
    await expect(late).toContainText('Late');
    expect(await late.locator('a').getAttribute('href')).toBe(
      `/projects/${TRAIN.projectId}/trains/${TRAIN.id}`,
    );
    // The same range as the schedule.
    await expect.poll(() => schedule.timelines.length).toBeGreaterThan(0);
    expect(schedule.timelines[0].get('from')).toBe('2026-12-28');
    expect(schedule.timelines[0].get('to')).toBe('2027-01-31');
  });

  test('the late filter keeps only late milestones, a stage state hides them', async ({ page }) => {
    await open(page, '/calendar?date=2027-01-16&late=true', ENTRIES, false, MILESTONES);
    await expect(byId(page, 'calendar-milestone')).toHaveCount(1);
    await expect(byId(page, 'calendar-milestone')).toContainText('go/no-go');
    await open(page, '/calendar?date=2027-01-16&state=planned', ENTRIES, false, MILESTONES);
    await expect(byId(page, 'calendar-entry')).not.toHaveCount(0);
    await expect(byId(page, 'calendar-milestone')).toHaveCount(0);
  });

  test('milestones that cannot be loaded are reported and the entries stay', async ({ page }) => {
    await open(page, '/calendar?date=2027-01-16', ENTRIES, false, [], true);
    await expect(byId(page, 'calendar-entry')).toHaveCount(3);
    await expect(byId(page, 'calendar-milestones-error')).toContainText('trace-88');
  });

  test('has no accessibility violations', async ({ page }) => {
    await open(page, '/calendar?date=2027-01-16', ENTRIES, false, MILESTONES);
    await expect(byId(page, 'calendar-milestone')).toHaveCount(2);
    const result = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
      .analyze();
    expect(result.violations.map((v) => `${v.id}: ${v.help}`)).toEqual([]);
  });
});

const RT: MockTrain = {
  id: TRAIN.id,
  name: 'RT-2027.01',
  startDate: '2027-01-04',
  endDate: '2027-01-29',
  milestones: MILESTONES,
  members: [
    {
      id: ENTRIES[2].serviceVersionId,
      serviceName: 'payments',
      version: '2.4.0',
      stages: [
        {
          stageId: 'stage-dev',
          stageName: 'dev',
          requirement: 'optional',
          state: 'released',
          actualAt: '2027-01-10T09:00:00Z',
        },
        {
          stageId: 'stage-qa',
          stageName: 'qa',
          requirement: 'optional',
          state: 'planned',
          plannedDate: '2027-01-15',
        },
      ],
    },
  ],
};
const OLD: MockTrain = {
  id: '00000000-0000-4000-8000-0000000000c2',
  name: 'RT-2026.12',
  startDate: '2026-12-01',
  endDate: '2026-12-19',
  milestones: [],
  members: [],
};

async function openWithTrains(page: Page, path: string): Promise<void> {
  await page.clock.setFixedTime(new Date('2027-01-20T10:00:00Z'));
  await mockBackend(page, { roles: ['viewer'] });
  await mockSchedule(page, ENTRIES, { trains: [RT, OLD] });
  await page.goto(path);
}

test.describe('release calendar with release trains (REQ-SCH-007 to 011)', () => {
  test('an entry names the release train its version is in', async ({ page }) => {
    await openWithTrains(page, '/calendar?date=2027-01-16');
    const entry = cell(page, '2027-01-15').locator('[data-testid="calendar-entry"]');
    await expect(entry).toContainText('RT-2027.01');
    await expect(cell(page, '2027-01-04')).not.toContainText('RT-2027.01');
  });

  test('the strip shows current trains with milestone points, past ones on request', async ({
    page,
  }) => {
    await openWithTrains(page, '/calendar?date=2027-01-16');
    await expect(byId(page, 'train-card')).toHaveCount(1);
    await expect(byId(page, 'train-card')).toContainText('In progress');
    await expect(byId(page, 'train-card')).toContainText('04-01-2027');
    await expect(byId(page, 'train-point')).toHaveCount(2);
    await byId(page, 'calendar-show-past').click();
    await expect(page).toHaveURL(/past=true/);
    await expect(byId(page, 'train-card')).toHaveCount(2);
  });

  test('a train card opens the side panel with status, stages and services', async ({ page }) => {
    await openWithTrains(page, '/calendar?date=2027-01-16');
    await byId(page, 'train-card').click();
    await expect(page).toHaveURL(new RegExp(`panel=${RT.id}`));
    const panel = byId(page, 'train-panel');
    await expect(panel).toContainText('RT-2027.01');
    await expect(byId(page, 'panel-status')).toContainText('Delayed');
    await expect(byId(page, 'panel-stage')).toHaveCount(2);
    await expect(byId(page, 'panel-service')).toContainText(['payments']);
    await page.keyboard.press('Escape');
    await expect(panel).toHaveCount(0);
    await expect(page).not.toHaveURL(/panel=/);
  });

  test('a train that the API does not know is not shown', async ({ page }) => {
    await openWithTrains(
      page,
      '/calendar?date=2027-01-16&panel=00000000-0000-4000-8000-0000000000ff',
    );
    await expect(byId(page, 'train-panel')).toContainText('Release train not found');
  });

  test('the train and stage filters narrow the grid and come from the URL', async ({ page }) => {
    await openWithTrains(page, `/calendar?date=2027-01-16&train=${RT.id}`);
    await expect(byId(page, 'calendar-entry')).toHaveCount(1);
    await expect(byId(page, 'calendar-entry')).toContainText('payments 2.4.0');
    await page.goto('/calendar?date=2027-01-16&stages=dev,prod');
    await expect(byId(page, 'calendar-entry')).toHaveCount(2);
    await expect(cell(page, '2027-01-15').locator('[data-testid="calendar-entry"]')).toHaveCount(0);
  });

  test('export downloads the shown entries as CSV', async ({ page }) => {
    await openWithTrains(page, '/calendar?date=2027-01-16&stages=qa');
    await expect(byId(page, 'calendar-entry')).toContainText(['RT-2027.01']);
    const [download] = await Promise.all([
      page.waitForEvent('download'),
      byId(page, 'calendar-export').click(),
    ]);
    expect(download.suggestedFilename()).toBe('releases-2026-12-28-2027-01-31.csv');
    const text = await (await download.createReadStream()).toArray();
    expect(Buffer.concat(text).toString()).toBe(
      'Project,Service,Version,Stage,State,Planned,Actual,Late,Release trains\r\n' +
        'shop,payments,2.4.0,qa,planned,2027-01-15,,yes,RT-2027.01',
    );
  });

  test('has no accessibility violations with the panel open', async ({ page }) => {
    await openWithTrains(page, `/calendar?date=2027-01-16&panel=${RT.id}`);
    await expect(byId(page, 'panel-status')).toBeVisible();
    const result = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
      .analyze();
    expect(result.violations.map((v) => `${v.id}: ${v.help}`)).toEqual([]);
  });
});
