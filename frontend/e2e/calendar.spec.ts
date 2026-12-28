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
import { settled } from './settled';

const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);
const cell = (page: Page, date: string) =>
  page.locator(`[data-testid="calendar-cell"][data-date="${date}"]`);

/** Two-week sprints from 4 January on; the numbers go on after the shown months. */
async function mockSprints(page: Page) {
  await page.route(/\/api\/v1\/projects\/[^/]+\/sprint-schedule$/, (route) =>
    route.fulfill({
      headers: { ETag: '"1"' },
      json: {
        endExclusive: '2027-06-01',
        segments: [{ startDate: '2027-01-04', startNumber: 21, cycleWeeks: 2 }],
      },
    }),
  );
}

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
  await mockSprints(page);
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
    await expect.poll(() => last(schedule)?.get('from')).toBe('2026-12-28');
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
    await expect.poll(() => last(schedule)?.get('from')).toBe('2027-01-11');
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

  test('all pages of the range are read; a day counts what does not fit, its dialog shows all', async ({
    page,
  }) => {
    const many: MockEntry[] = Array.from({ length: 5 }, (_, i) => ({
      ...ENTRIES[3],
      serviceId: `00000000-0000-4000-8000-00000000e00${i}`,
      serviceVersionId: `00000000-0000-4000-8000-00000000f00${i}`,
      serviceName: `svc${i}`,
      plannedDate: '2027-01-12',
    }));
    const schedule = await open(page, '/calendar?date=2027-01-16', many);
    await expect.poll(() => schedule.requests.length).toBe(2);
    const day = cell(page, '2027-01-12');
    await expect(day.locator('[data-testid="cell-more"]')).toBeVisible();
    // The sprints arrive later and take room: compare until both numbers belong together.
    await expect
      .poll(async () => {
        const fit = await day.locator('[data-testid="calendar-entry"]').count();
        const more = await day.locator('[data-testid="cell-more"]').innerText();
        return fit > 0 ? fit + Number.parseInt(more.replace('+', ''), 10) : 0;
      })
      .toBe(5);
    await day.locator('[data-testid=\"cell-open\"]').click();
    await expect(byId(page, 'day-version')).toHaveCount(5);
  });

  for (const [width, height] of [
    [1280, 720],
    [1440, 900],
    [1920, 1080],
  ]) {
    test(`the month fits on one page without scrolling (${width} x ${height})`, async ({
      page,
    }) => {
      await page.setViewportSize({ width, height });
      // Six weeks: the longest month.
      await open(page, '/calendar?date=2027-05-16', ENTRIES, false, MILESTONES);
      await expect(byId(page, 'calendar-week')).toHaveCount(6);
      await expect(byId(page, 'calendar-sprint').first()).toBeVisible();
      const size = () =>
        page.evaluate(() => {
          const root = document.documentElement;
          const grid = document.querySelector('[data-testid="calendar-grid"]')!;
          return {
            x: root.scrollWidth - root.clientWidth,
            y: root.scrollHeight - root.clientHeight,
            below: root.clientHeight - grid.getBoundingClientRect().bottom,
          };
        });
      await expect.poll(async () => (await size()).y).toBeLessThanOrEqual(0);
      const { x, below } = await size();
      expect(x).toBeLessThanOrEqual(0);
      // The height is used: no large gap below.
      expect(below).toBeGreaterThanOrEqual(0);
      expect(below).toBeLessThan(60);
    });
  }

  test('each week names its number and its sprints, a sprint keeps its color (REQ-SPR-006)', async ({
    page,
  }) => {
    await open(page, '/calendar?date=2027-01-16', ENTRIES, false, MILESTONES);
    const week = (n: number) => page.locator(`[data-testid="calendar-week"][data-week="${n}"]`);
    await expect(week(53)).toBeVisible();
    const sprint = (n: number) => week(n).locator('[data-testid="calendar-sprint"]');
    await expect(sprint(53)).toHaveCount(0);
    await expect(sprint(1)).toContainText('Sprint 21');
    await expect(sprint(2)).toContainText('Sprint 21');
    await expect(sprint(3)).toContainText('Sprint 22');
    const color = (n: number) => sprint(n).evaluate((el) => getComputedStyle(el).backgroundColor);
    expect(await color(1)).toBe(await color(2));
    expect(await color(1)).not.toBe(await color(3));
  });

  test('a day opens its services as a tree, a version leads to its page (REQ-SCH-012)', async ({
    page,
  }) => {
    await open(page, '/calendar?date=2027-01-16', ENTRIES, false, MILESTONES);
    await cell(page, '2027-01-15').locator('[data-testid=\"cell-open\"]').click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('Friday, 15 January 2027');
    await expect(dialog.getByRole('button', { name: /close/i })).toHaveCount(1);
    await expect(byId(page, 'day-sprints')).toContainText('Sprint 21');
    await expect(byId(page, 'day-project')).toContainText('shop');
    await expect(byId(page, 'day-service')).toContainText('payments');
    await expect(byId(page, 'day-stage')).toContainText('qa');
    await expect(byId(page, 'day-stage')).toContainText('Late');
    const version = byId(page, 'day-version');
    await expect(version).toHaveText('2.4.0');
    const href = (await version.getAttribute('href'))!;
    expect(href).toMatch(/^\/projects\/[^/]+\/versions\/[^/]+$/);
    await version.click();
    await expect(page).toHaveURL(new RegExp(`${href}$`));
    await expect(dialog).toBeHidden();
  });

  test('a day opens with the keyboard and closes with Escape', async ({ page }) => {
    await open(page, '/calendar?date=2027-01-16', ENTRIES, false, MILESTONES);
    await cell(page, '2027-01-18').locator('[data-testid=\"cell-open\"]').focus();
    await page.keyboard.press('Enter');
    await expect(byId(page, 'day-milestone')).toBeVisible();
    await expect(byId(page, 'day-milestone')).toHaveText('go/no-go');
    // The dialog takes the focus once it is open.
    await expect(page.getByRole('dialog').locator(':focus')).toHaveCount(1);
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog')).toBeHidden();
  });

  test('the table view is one click away and keeps the range and the filters', async ({ page }) => {
    await open(page, '/calendar?date=2027-01-16&late=true');
    const href = await byId(page, 'calendar-table-link').getAttribute('href');
    expect(href).toBe('/releases?tab=dates&from=2026-12-28&to=2027-01-31&late=true');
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
    await cell(page, '2027-01-18').locator('[data-testid=\"cell-open\"]').click();
    expect(await byId(page, 'day-milestone').getAttribute('href')).toBe(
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

  for (const scheme of ['light', 'dark']) {
    test(`has no accessibility violations (${scheme})`, async ({ page }) => {
      if (scheme === 'dark') {
        await page.addInitScript(() =>
          document.addEventListener('DOMContentLoaded', () => {
            document.documentElement.dataset['ixColorSchema'] = 'dark';
          }),
        );
      }
      const axe = async () => {
        await settled(page);
        const result = await new AxeBuilder({ page })
          .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
          .analyze();
        return result.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.html).join(' ')}`);
      };
      await open(page, '/calendar?date=2027-01-16', ENTRIES, false, MILESTONES);
      await expect(byId(page, 'calendar-milestone')).toHaveCount(2);
      await expect(byId(page, 'calendar-sprint').first()).toBeVisible();
      expect(await axe()).toEqual([]);
      await cell(page, '2027-01-15').locator('[data-testid=\"cell-open\"]').click();
      await expect(byId(page, 'day-version')).toBeVisible();
      expect(await axe()).toEqual([]);
    });
  }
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
  await mockSprints(page);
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

  test('release trains are bars over their days, week by week (REQ-SCH-008)', async ({ page }) => {
    await openWithTrains(page, '/calendar?date=2027-01-16');
    // RT-2027.01 runs from 4 to 29 January: four weeks. The December train is not in the range.
    await expect(byId(page, 'train-bar')).toHaveCount(4);
    await expect(byId(page, 'train-bar').first()).toHaveText('RT-2027.01');
    await expect(byId(page, 'train-bar').first()).toHaveAttribute(
      'title',
      'RT-2027.01: 04-01-2027 – 29-01-2027, In progress',
    );
    // The last bar ends on Friday: it is as wide as five days.
    const bar = (await byId(page, 'train-bar').last().boundingBox())!;
    const day = (await cell(page, '2027-01-29').boundingBox())!;
    expect(Math.abs(bar.x + bar.width - (day.x + day.width))).toBeLessThan(2);
    await page.goto('/calendar?date=2026-12-10');
    await expect(byId(page, 'train-bar').filter({ hasText: 'RT-2026.12' })).toHaveCount(3);
  });

  test('a week counts the release trains that have no room (REQ-SCH-008)', async ({ page }) => {
    await page.clock.setFixedTime(new Date('2027-01-20T10:00:00Z'));
    await mockBackend(page, { roles: ['viewer'] });
    await mockSprints(page);
    await mockSchedule(page, [], {
      trains: [1, 2, 3].map((n) => ({
        ...RT,
        id: `00000000-0000-4000-8000-0000000000d${n}`,
        name: `RT-${n}`,
        members: [],
      })),
    });
    await page.goto('/calendar?date=2027-01-16');
    // A low window has room for one bar per week, a high one for two.
    await expect(byId(page, 'week-more-trains').first()).toHaveText('+2 more release trains');
    await page.setViewportSize({ width: 1280, height: 1080 });
    await expect(byId(page, 'week-more-trains').first()).toHaveText('+1 more release trains');
    await page.goto('/calendar?view=week&date=2027-01-13');
    await expect(byId(page, 'train-bar')).toHaveCount(3);
    await expect(byId(page, 'week-more-trains')).toHaveCount(0);
  });

  test('a train bar opens the side panel with status, stages and services', async ({ page }) => {
    await openWithTrains(page, '/calendar?date=2027-01-16');
    await byId(page, 'train-bar').first().click();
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

test.describe('rolled back releases (REQ-SCH-015)', () => {
  const WEAK = 'rgb(66, 70, 80)'; // the theme's weak text color
  const back = [{ ...ENTRIES[1], rolledBackAt: '2027-01-12T11:00:00Z' }];

  test('REQ-SCH-015: a rolled back release stays on its day, muted and named', async ({ page }) => {
    await open(page, '/calendar?date=2027-01-16', back);
    const entry = cell(page, '2027-01-10').locator('[data-testid="calendar-entry"]');
    await expect(entry).toContainText('payments 2.4.0');
    await expect(entry).toContainText('rolled back');
    await expect(entry).toHaveAttribute('title', 'rolled back 12-01-2027');
    await expect(entry).toHaveCSS('color', WEAK);
    await cell(page, '2027-01-10').locator('[data-testid="cell-open"]').click();
    const stage = byId(page, 'day-stage');
    await expect(stage).toContainText('dev · Rolled back');
    await expect(stage).toHaveAttribute('title', 'rolled back 12-01-2027');
  });

  test('REQ-TRN-017: the train panel does not tick a rolled back member', async ({ page }) => {
    const member = (id: string, serviceName: string, rolledBackAt?: string) => ({
      id,
      serviceName,
      version: '1.0.0',
      releasedAt: '2027-01-10T09:00:00Z',
      stages: [
        {
          stageId: 'stage-prod',
          stageName: 'prod',
          requirement: 'mandatory',
          state: 'released',
          actualAt: '2027-01-10T09:00:00Z',
          ...(rolledBackAt ? { rolledBackAt } : {}),
        },
      ],
    });
    const train: MockTrain = {
      ...TRAIN,
      milestones: [],
      members: [member('v1', 'cart'), member('v2', 'orders', '2027-01-12T11:00:00Z')],
    };
    await page.clock.setFixedTime(new Date('2027-01-20T10:00:00Z'));
    await mockBackend(page, { roles: ['viewer'] });
    await mockSprints(page);
    await mockSchedule(page, ENTRIES, { trains: [train] });
    await page.goto('/calendar?date=2027-01-16');
    await byId(page, 'train-bar').first().click();
    const services = byId(page, 'panel-service');
    await expect(services.filter({ hasText: 'cart' })).toContainText('✓');
    const orders = services.filter({ hasText: 'orders' });
    await expect(orders).toContainText('rolled back');
    await expect(orders).not.toContainText('✓');
    await expect(byId(page, 'panel-stage')).not.toHaveAttribute('data-state', 'done');
  });
});
