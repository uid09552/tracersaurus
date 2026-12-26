import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend } from './mock-backend';
import { ENTRIES, TRAIN, mockSchedule, type MockEntry, type MockTrain } from './mock-schedule';
import { choose } from './select';
import { settled } from './settled';

const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);
const cell = (page: Page, date: string) =>
  page.locator(`[data-testid="calendar-cell"][data-date="${date}"]`);
const menu = (page: Page) => byId(page, 'context-menu');
const item = (page: Page, id: string) => menu(page).locator(`[data-item="${id}"]`);
const type = (page: Page, id: string, text: string) =>
  byId(page, id).locator('input, textarea').fill(text);
/** The date field shows and takes slashes. */
const typeDate = (page: Page, id: string, iso: string) => type(page, id, iso.replaceAll('-', '/'));

const PROJECT = TRAIN.projectId;
const SERVICE = '00000000-0000-4000-8000-000000002001';
const LATE = ENTRIES[2]; // payments 2.4.0, planned for qa on 15 January
const RT: MockTrain = {
  id: TRAIN.id,
  name: 'RT-2027.01',
  startDate: '2027-01-04',
  endDate: '2027-01-29',
  milestones: [
    {
      id: 'm1',
      trainId: TRAIN.id,
      name: 'code freeze',
      plannedDate: '2027-01-12',
      state: 'open',
      late: true,
    },
  ],
  members: [{ id: LATE.serviceVersionId, serviceName: 'payments', version: '2.4.0', stages: [] }],
};

interface Write {
  method: string;
  path: string;
  body: unknown;
  match: string | undefined;
}

/** The calendar as a signed-in user. Every write is recorded and answered with `status`. */
async function open(
  page: Page,
  options: { roles?: string[]; status?: number; entries?: MockEntry[]; trains?: MockTrain[] } = {},
): Promise<Write[]> {
  const writes: Write[] = [];
  const status = options.status ?? 200;
  await page.clock.setFixedTime(new Date('2027-01-20T10:00:00Z'));
  await mockBackend(page, { roles: options.roles ?? ['user'] });
  await page.route(/sprint-schedule$/, (route) =>
    route.fulfill({
      headers: { ETag: '"1"' },
      json: {
        endExclusive: '2027-06-01',
        segments: [{ startDate: '2027-01-04', startNumber: 21, cycleWeeks: 2 }],
      },
    }),
  );
  await mockSchedule(page, options.entries ?? ENTRIES, { trains: options.trains ?? [RT] });
  await page.route(/\/projects\/[^/]+\/services\?/, (route) =>
    route.fulfill({ json: { items: [{ id: SERVICE, name: 'payments' }] } }),
  );
  await page.route(/\/projects\/[^/]+\/stages$/, (route) =>
    route.fulfill({ json: { items: [{ id: 'stage-prod', name: 'prod' }] } }),
  );
  await page.route(/\/service-versions\/[^/]+(\?.*)?$/, (route) =>
    route.fulfill({ headers: { ETag: '"4"' }, json: { id: LATE.serviceVersionId } }),
  );
  await page.route(/\/stage-events(\?.*)?$/, (route) =>
    route.fulfill({
      json: {
        items: [
          {
            id: 'event-1',
            stageId: LATE.stageId,
            kind: 'planned',
            plannedDate: '2027-01-15',
            recordedAt: '2027-01-02T09:00:00Z',
          },
        ],
      },
    }),
  );
  await page.route(/\/trains\/[^/]+$/, (route) =>
    route.request().method() === 'GET' && route.request().url().includes(TRAIN.id)
      ? route.fulfill({
          headers: { ETag: '"7"' },
          json: { ...TRAIN, name: RT.name, description: 'January', audit: {} },
        })
      : route.fallback(),
  );
  await page.route(/\/trains\/[^/]+\/milestones$/, (route) =>
    route.fulfill({ json: { items: [{ ...RT.milestones[0], kind: 'freeze', audit: {} }] } }),
  );
  await page.route(/\/api\/v1\//, async (route) => {
    const request = route.request();
    if (request.method() === 'GET') return route.fallback();
    writes.push({
      method: request.method(),
      path: decodeURIComponent(new URL(request.url()).pathname.replace('/api/v1', '')),
      body: request.postData() ? request.postDataJSON() : null,
      match: request.headers()['if-match'],
    });
    if (status >= 400) {
      return route.fulfill({
        status,
        contentType: 'application/problem+json',
        json: { type: 'about:blank', title: 'Not possible', status },
      });
    }
    return request.method() === 'DELETE'
      ? route.fulfill({ status: 204 })
      : route.fulfill({ status, json: { id: 'new-version' } });
  });
  await page.goto('/calendar?date=2027-01-16');
  await expect(byId(page, 'calendar-entry').first()).toBeVisible();
  await expect(byId(page, 'train-bar').first()).toBeVisible();
  await expect(byId(page, 'calendar-sprint').first()).toBeVisible();
  return writes;
}

const entry = (page: Page) => cell(page, '2027-01-15').locator('[data-testid="calendar-entry"]');
const save = (page: Page) => byId(page, 'edit-save').click();

test.describe('editing in the calendar (REQ-SCH-013)', () => {
  test('a right click selects a release and changes its date', async ({ page }) => {
    const writes = await open(page);
    await entry(page).click({ button: 'right' });
    await expect(entry(page)).toHaveClass(/selected/);
    await item(page, 'edit-event').click();
    await expect(byId(page, 'edit-date').locator('input')).toHaveValue('2027/01/15');
    await typeDate(page, 'edit-date', '2027-01-22');
    await save(page);
    // A change replaces the earlier plan and needs a reason.
    await expect(page.getByText('Say why the event is corrected.')).toBeVisible();
    expect(writes).toEqual([]);
    await type(page, 'edit-reason', 'Waiting for the audit');
    await save(page);
    await expect(byId(page, 'calendar-saved')).toHaveText('Release changed');
    expect(writes).toEqual([
      {
        method: 'POST',
        path: `/service-versions/${LATE.serviceVersionId}/stage-events`,
        body: {
          stageId: LATE.stageId,
          kind: 'planned',
          plannedDate: '2027-01-22',
          reason: 'Waiting for the audit',
          supersedes: 'event-1',
        },
        match: undefined,
      },
    ]);
  });

  test('a release is marked as released, taken out of its train and removed', async ({ page }) => {
    const writes = await open(page);
    await entry(page).click({ button: 'right' });
    await item(page, 'mark-released').click();
    await save(page);
    await expect.poll(() => writes.length).toBe(1);
    expect(writes[0].body).toEqual({ stageId: LATE.stageId, kind: 'released' });

    await expect(byId(page, 'edit-save')).toBeHidden();
    await entry(page).click({ button: 'right' });
    await item(page, `remove-from:${RT.id}`).click();
    await byId(page, 'confirm-ok').click();
    await expect.poll(() => writes.length).toBe(2);
    expect(writes[1]).toMatchObject({
      method: 'DELETE',
      path: `/trains/${RT.id}/members/${LATE.serviceVersionId}`,
    });

    await expect(byId(page, 'confirm-ok')).toBeHidden();
    await entry(page).click({ button: 'right' });
    await item(page, 'withdraw').click();
    await byId(page, 'confirm-cancel').click();
    await expect(byId(page, 'confirm-ok')).toBeHidden();
    expect(writes.length).toBe(2);
    await entry(page).click({ button: 'right' });
    await item(page, 'withdraw').click();
    await byId(page, 'confirm-ok').click();
    await expect.poll(() => writes.length).toBe(3);
    expect(writes[2]).toEqual({
      method: 'PATCH',
      path: `/service-versions/${LATE.serviceVersionId}`,
      body: { archived: true },
      match: '"4"',
    });
  });

  test('a release is added on an empty day', async ({ page }) => {
    const writes = await open(page);
    // A plain click on an empty day opens the same menu.
    await cell(page, '2027-01-21').locator('[data-testid=\"cell-open\"]').click();
    await item(page, 'new-release').click();
    await save(page);
    await expect(page.getByText('Choose a service.')).toBeVisible();
    await choose(page, 'edit-service', SERVICE);
    await type(page, 'edit-version', '2.5.0');
    await choose(page, 'edit-stage', 'stage-prod');
    await expect(byId(page, 'edit-date').locator('input')).toHaveValue('2027/01/21');
    await save(page);
    await expect(byId(page, 'calendar-saved')).toHaveText('2.5.0 saved');
    // The only train on that day is suggested.
    expect(writes.map((w) => `${w.method} ${w.path}`)).toEqual([
      `PUT /services/${SERVICE}/versions/2.5.0`,
      'POST /service-versions/new-version/stage-events',
      `PUT /trains/${RT.id}/members/new-version`,
    ]);
    expect(writes[1].body).toEqual({
      stageId: 'stage-prod',
      kind: 'planned',
      plannedDate: '2027-01-21',
    });
  });

  test('a version the service rule refuses is explained on the form (REQ-VER-012)', async ({
    page,
  }) => {
    await open(page);
    await page.route(`**/api/v1/services/${SERVICE}/versions/v2`, (route) =>
      route.fulfill({
        status: 422,
        contentType: 'application/problem+json',
        json: {
          type: 'about:blank',
          title: 'Unprocessable',
          status: 422,
          errors: [{ pointer: '#/path/version', message: 'must be a SemVer 2.0.0 version' }],
        },
      }),
    );
    await cell(page, '2027-01-21').locator('[data-testid="cell-open"]').click();
    await item(page, 'new-release').click();
    await choose(page, 'edit-service', SERVICE);
    await type(page, 'edit-version', 'v2');
    await choose(page, 'edit-stage', 'stage-prod');
    await save(page);
    await expect(byId(page, 'edit-error')).toHaveText('must be a SemVer 2.0.0 version');
  });

  test('a release train is edited with its ETag, and removed after a question', async ({
    page,
  }) => {
    const writes = await open(page);
    const bar = byId(page, 'train-bar').first();
    await bar.click({ button: 'right' });
    await expect(bar).toHaveClass(/selected/);
    await item(page, 'edit-train').click();
    await expect(byId(page, 'edit-name').locator('input')).toBeDisabled();
    await typeDate(page, 'edit-end', '2027-01-01');
    await save(page);
    await expect(page.getByText('The end date is before the start date.')).toBeVisible();
    await typeDate(page, 'edit-end', '2027-02-05');
    await save(page);
    await expect.poll(() => writes.length).toBe(1);
    expect(writes[0]).toEqual({
      method: 'PATCH',
      path: `/trains/${RT.id}`,
      body: { startDate: '2027-01-04', endDate: '2027-02-05', description: 'January' },
      match: '"7"',
    });
    await expect(byId(page, 'edit-save')).toBeHidden();
    await bar.click({ button: 'right' });
    await item(page, 'archive-train').click();
    await byId(page, 'confirm-ok').click();
    await expect.poll(() => writes.length).toBe(2);
    expect(writes[1]).toMatchObject({ method: 'PATCH', body: { archived: true }, match: '"7"' });
  });

  test('a release train is created from a day', async ({ page }) => {
    const writes = await open(page);
    await cell(page, '2027-01-25')
      .locator('[data-testid=\"cell-open\"]')
      .click({ button: 'right' });
    await item(page, 'new-train').click();
    await expect(byId(page, 'edit-project')).toBeVisible();
    await choose(page, 'edit-project', PROJECT);
    await type(page, 'edit-name', 'RT-2027.02');
    await typeDate(page, 'edit-end', '2027-02-19');
    await save(page);
    await expect.poll(() => writes.length).toBe(1);
    expect(writes[0]).toMatchObject({
      method: 'PUT',
      path: `/projects/${PROJECT}/trains/RT-2027.02`,
      body: { startDate: '2027-01-25', endDate: '2027-02-19' },
    });
  });

  test('a milestone is moved, keeps its label, and is deleted', async ({ page }) => {
    const writes = await open(page);
    const milestone = byId(page, 'calendar-milestone');
    await milestone.click({ button: 'right' });
    await item(page, 'edit-milestone').click();
    await typeDate(page, 'edit-date', '2027-01-14');
    await save(page);
    await expect.poll(() => writes.length).toBe(1);
    expect(writes[0]).toMatchObject({
      method: 'PUT',
      path: `/trains/${RT.id}/milestones/code freeze`,
      body: { plannedDate: '2027-01-14', kind: 'freeze' },
    });
    await expect(byId(page, 'edit-save')).toBeHidden();
    await milestone.click({ button: 'right' });
    await item(page, 'delete-milestone').click();
    await byId(page, 'confirm-ok').click();
    await expect.poll(() => writes.length).toBe(2);
    expect(writes[1].method).toBe('DELETE');
  });

  test('a refused change says so and keeps the form', async ({ page }) => {
    await open(page, { status: 412 });
    await byId(page, 'train-bar').first().click({ button: 'right' });
    await item(page, 'edit-train').click();
    await save(page);
    await expect(byId(page, 'edit-error')).toContainText('Someone else changed this');
    await expect(byId(page, 'edit-save')).toBeVisible();
  });

  test('the keyboard selects an entry and opens its menu', async ({ page }) => {
    await open(page);
    await entry(page).focus();
    await expect(entry(page)).toHaveClass(/selected/);
    await entry(page).press('Shift+F10');
    await expect(item(page, 'open-version')).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(item(page, 'mark-released')).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(menu(page)).toHaveCount(0);
    await expect(entry(page)).toBeFocused();
  });

  test('a stage in the day dialog opens the same menu', async ({ page }) => {
    await open(page);
    await entry(page).click();
    await byId(page, 'day-stage').click();
    await expect(page.getByRole('dialog')).toBeHidden();
    await expect(item(page, 'edit-event')).toBeVisible();
  });

  test('a viewer can only open things', async ({ page }) => {
    await open(page, { roles: ['viewer'] });
    await expect(byId(page, 'edit-hint')).toHaveCount(0);
    await expect(cell(page, '2027-01-21').locator('[data-testid=\"cell-open\"]')).toHaveCount(0);
    await entry(page).click({ button: 'right' });
    await expect(menu(page).getByRole('menuitem')).toHaveText(['Open version']);
  });

  test('has no accessibility violations with dense days, the menu and the form', async ({
    page,
  }) => {
    const many = Array.from({ length: 4 }, (_, i) => ({
      ...LATE,
      serviceVersionId: `00000000-0000-4000-8000-00000000f00${i}`,
      serviceName: `svc${i}`,
    }));
    const second = {
      ...RT,
      id: RT.id.replace(/1$/, '2'),
      name: 'RT-B',
      milestones: [],
      members: [],
    };
    await open(page, { entries: many, trains: [RT, second] });
    const axe = async () => {
      await settled(page);
      const result = await new AxeBuilder({ page })
        .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
        .analyze();
      return result.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.html).join(' ')}`);
    };
    expect(await axe()).toEqual([]);
    await cell(page, '2027-01-21')
      .locator('[data-testid=\"cell-open\"]')
      .click({ button: 'right' });
    await expect(menu(page)).toBeVisible();
    expect(await axe()).toEqual([]);
    await item(page, 'new-release').click();
    await expect(byId(page, 'edit-version')).toBeVisible();
    expect(await axe()).toEqual([]);
  });
});

test('REQ-SCH-015: changing a rolled back entry amends the release, not the rollback', async ({
  page,
}) => {
  const released = ENTRIES[1]; // payments 2.4.0, released to dev on 10 January
  const writes = await open(page, {
    entries: [{ ...released, rolledBackAt: '2027-01-12T11:00:00Z' }],
  });
  const at = (id: string, kind: string, actualAt: string) => ({
    id,
    stageId: released.stageId,
    kind,
    actualAt,
    recordedAt: actualAt,
  });
  await page.route(/\/stage-events(\?.*)?$/, (route) => {
    if (route.request().method() !== 'GET') return route.fallback();
    return route.fulfill({
      json: {
        items: [
          at('release-1', 'released', '2027-01-10T09:00:00Z'),
          at('rollback-1', 'rolledBack', '2027-01-12T11:00:00Z'),
        ],
      },
    });
  });
  const chip = cell(page, '2027-01-10').locator('[data-testid="calendar-entry"]');
  await chip.click({ button: 'right' });
  await expect(item(page, 'mark-released')).toHaveCount(0);
  await item(page, 'edit-event').click();
  await type(page, 'edit-reason', 'Wrong day');
  await byId(page, 'edit-save').click();
  await expect
    .poll(() => writes.at(-1)?.body)
    .toMatchObject({
      kind: 'released',
      supersedes: 'release-1',
    });
});
