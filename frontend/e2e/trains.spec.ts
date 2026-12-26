import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { choose } from './select';
import { mockBackend, type Scenario } from './mock-backend';
import {
  P230,
  ORDERS,
  P240,
  PAYMENTS,
  PROJECT,
  SPRING,
  mockTrains,
  type Trains,
} from './mock-trains';

const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);
const input = (page: Page, id: string) => page.locator(`[data-testid="${id}"] input`);
const textarea = (page: Page, id: string) => page.locator(`[data-testid="${id}"] textarea`);

async function open(page: Page, scenario: Scenario, path: string): Promise<Trains> {
  await mockBackend(page, scenario);
  const trains = await mockTrains(page);
  await page.goto(path);
  return trains;
}

async function axe(page: Page) {
  const result = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
    .analyze();
  return result.violations.map((v) => `${v.id}: ${v.help} (${v.nodes.length})`);
}

/** The page behind an open modal dialog is inert until it has closed. */
async function closed(page: Page, dialog: string) {
  await expect(byId(page, dialog)).toBeHidden();
  await expect(page.locator('[role="dialog"]:visible')).toHaveCount(0);
}

const user: Scenario = { roles: ['user'] };
const viewer: Scenario = { roles: ['viewer'] };
const list = `/projects/${PROJECT}/trains`;
const trainPath = `/projects/${PROJECT}/trains/${SPRING}`;
const chooseService = async (page: Page, id: string) => {
  await choose(page, 'member-service-select', id);
};
const chooseVersion = async (page: Page, id: string) => {
  await choose(page, 'member-version-select', id);
};

const memberRows = (page: Page) => byId(page, 'member-table').locator('tbody tr');
const milestoneRows = (page: Page) => byId(page, 'milestone-table').locator('tbody tr');

test.describe('train list', () => {
  test('shows the trains with their dates', async ({ page }) => {
    await open(page, user, list);
    await expect(byId(page, 'train-link')).toHaveText(['Spring']);
    await expect(byId(page, 'train-dates')).toHaveText('01-02-2027 to 31-03-2027');
    await expect(byId(page, 'train-status')).toHaveText('Active');
  });

  test('create a train, then land on its page', async ({ page }) => {
    const t = await open(page, user, list);
    await byId(page, 'create-train').click();
    await byId(page, 'save-train').click();
    await expect(byId(page, 'error-name')).toBeVisible();
    await expect(byId(page, 'error-start')).toBeVisible();
    expect(t.writes).toHaveLength(0);

    await input(page, 'train-name').fill('Summer');
    await input(page, 'train-start').fill('2027/06/01');
    await input(page, 'train-end').fill('2027/05/01');
    await byId(page, 'save-train').click();
    await expect(byId(page, 'error-end')).toHaveText('The end date is before the start date.');

    await input(page, 'train-end').fill('2027/08/31');
    await textarea(page, 'train-description').fill('Summer train');
    await byId(page, 'save-train').click();
    await expect(byId(page, 'train-title')).toHaveText('Summer');
    expect(t.writes.at(-1)).toEqual({
      method: 'PUT',
      path: `/api/v1/projects/${PROJECT}/trains/Summer`,
      body: { startDate: '2027-06-01', endDate: '2027-08-31', description: 'Summer train' },
    });
  });

  test('refuses a name that is taken instead of overwriting that train', async ({ page }) => {
    const t = await open(page, user, list);
    await byId(page, 'create-train').click();
    await input(page, 'train-name').fill('Spring');
    await input(page, 'train-start').fill('2027/06/01');
    await input(page, 'train-end').fill('2027/08/31');
    await byId(page, 'save-train').click();
    await expect(byId(page, 'error-name')).toHaveText('A train with this name already exists.');
    expect(t.writes).toHaveLength(0);
  });

  test('a viewer sees no create button', async ({ page }) => {
    await open(page, viewer, list);
    await expect(byId(page, 'train-link')).toHaveCount(1);
    await expect(byId(page, 'create-train')).toHaveCount(0);
  });
});

test.describe('train page', () => {
  test('shows members with their stage status and the milestones', async ({ page }) => {
    await open(page, user, trainPath);
    await expect(byId(page, 'train-title')).toHaveText('Spring');
    await expect(byId(page, 'member-service')).toHaveText('payments');
    await expect(byId(page, 'member-version')).toHaveText('2.3.0');
    await expect(byId(page, 'member-stages')).toContainText('dev: Released');
    await expect(byId(page, 'member-stages')).toContainText('prod: Planned');
    await expect(byId(page, 'milestone-name')).toHaveText('Code freeze');
    await expect(byId(page, 'milestone-state')).toHaveText('Open');
  });

  test('REQ-TRN-017: a rolled back member says so', async ({ page }) => {
    await mockBackend(page, user);
    await mockTrains(page);
    await page.route(/\/trains\/[^/]+\/members/, (route) =>
      route.fulfill({
        json: {
          items: [
            {
              id: P230,
              serviceName: 'payments',
              projectId: PROJECT,
              version: '2.3.0',
              tags: {},
              stages: [
                {
                  stageId: 's1',
                  stageName: 'dev',
                  state: 'released',
                  actualAt: '2027-01-04T09:00:00Z',
                  rolledBackAt: '2027-01-05T09:00:00Z',
                },
              ],
              archived: false,
            },
          ],
        },
      }),
    );
    await page.goto(trainPath);
    const badge = byId(page, 'member-stages').getByText('dev: Rolled back');
    await expect(badge).toHaveAttribute('title', 'rolled back 05-01-2027');
  });

  test('add a member and remove it again', async ({ page }) => {
    const t = await open(page, user, trainPath);
    await chooseService(page, ORDERS);
    await chooseVersion(page, '00000000-0000-4000-8000-000000003011');
    await byId(page, 'add-member').click();
    await expect(memberRows(page)).toHaveCount(2);
    expect(t.writes.at(-1)?.method).toBe('PUT');
    await memberRows(page).nth(1).locator('[data-testid="remove-member"] button').click();
    await expect(memberRows(page)).toHaveCount(1);
  });

  test('a second version of the same service is explained', async ({ page }) => {
    await open(page, user, trainPath);
    await chooseService(page, PAYMENTS);
    await chooseVersion(page, P240);
    await byId(page, 'add-member').click();
    await expect(byId(page, 'error-member')).toContainText('another version of this service');
    await expect(memberRows(page)).toHaveCount(1);
  });

  test('add a milestone, then record it as reached', async ({ page }) => {
    const t = await open(page, user, trainPath);
    await byId(page, 'add-milestone').click();
    await byId(page, 'save-milestone').click();
    await expect(byId(page, 'error-m-name')).toBeVisible();
    await expect(byId(page, 'error-m-date')).toBeVisible();
    await input(page, 'milestone-name-input').fill('Go live');
    await input(page, 'milestone-kind-input').fill('release');
    await input(page, 'milestone-date-input').fill('2027/03/30');
    await byId(page, 'save-milestone').click();
    await closed(page, 'milestone-dialog');
    await expect(milestoneRows(page)).toHaveCount(2);
    expect(t.writes.at(-1)).toEqual({
      method: 'PUT',
      path: `/api/v1/trains/${SPRING}/milestones/Go%20live`,
      body: { plannedDate: '2027-03-30', kind: 'release' },
    });

    const row = milestoneRows(page).filter({ hasText: 'Go live' });
    await row.locator('[data-testid="reach-milestone"] button').click();
    await expect(row.locator('[data-testid="milestone-state"]')).toHaveText('Reached');
    await expect(row.locator('[data-testid="milestone-reached"]')).toContainText('20-02-2027');
    await expect(row.locator('[data-testid="reach-milestone"] button')).toHaveCount(0);
  });

  test('delete a milestone after a confirmation', async ({ page }) => {
    await open(page, user, trainPath);
    await byId(page, 'delete-milestone').click();
    await expect(byId(page, 'confirm-delete')).toBeVisible();
    await byId(page, 'confirm-delete').click();
    await closed(page, 'delete-dialog');
    await expect(byId(page, 'no-milestones')).toBeVisible();
  });

  test('change the dates with the ETag, archive and restore', async ({ page }) => {
    const t = await open(page, user, trainPath);
    await input(page, 'detail-end').fill('2027/01/01');
    await byId(page, 'save-details').click();
    await expect(byId(page, 'error-endDate')).toHaveText('The end date is before the start date.');
    await input(page, 'detail-end').fill('2027/04/15');
    await byId(page, 'save-details').click();
    await expect.poll(() => t.trains[0].endDate).toBe('2027-04-15');
    expect(t.writes.at(-1)?.body).toMatchObject({ endDate: '2027-04-15', startDate: '2027-02-01' });

    await byId(page, 'archive').click();
    await expect(byId(page, 'archived-note')).toBeVisible();
    await expect(byId(page, 'add-member')).toHaveCount(0);
    await expect(byId(page, 'add-milestone')).toHaveCount(0);
    await byId(page, 'restore').click();
    await expect(byId(page, 'archived-note')).toHaveCount(0);
    await expect(byId(page, 'add-member')).toBeVisible();
  });

  test('a change on an old ETag opens the conflict dialog', async ({ page }) => {
    const t = await open(page, user, trainPath);
    await input(page, 'detail-end').fill('2027/05/01');
    t.changeElsewhere(SPRING);
    await byId(page, 'save-details').click();
    await expect(byId(page, 'reload')).toBeVisible();
    await byId(page, 'reload').click();
    await closed(page, 'conflict-dialog');
    await expect(input(page, 'detail-end')).toHaveValue('2027/03/31');
  });

  test('a viewer can read but not change', async ({ page }) => {
    await open(page, viewer, trainPath);
    await expect(memberRows(page)).toHaveCount(1);
    for (const id of [
      'save-details',
      'archive',
      'add-member',
      'remove-member',
      'add-milestone',
      'reach-milestone',
    ]) {
      await expect(byId(page, id)).toHaveCount(0);
    }
  });
});

test.describe('accessibility', () => {
  test('list, train page and dialog pass axe', async ({ page }) => {
    await open(page, user, list);
    await expect(byId(page, 'train-link')).toBeVisible();
    expect(await axe(page)).toEqual([]);
    await page.goto(trainPath);
    await expect(milestoneRows(page)).toBeVisible();
    expect(await axe(page)).toEqual([]);
    await byId(page, 'add-milestone').click();
    await expect(byId(page, 'save-milestone')).toBeVisible();
    await expect.poll(() => axe(page)).toEqual([]);
  });
});
