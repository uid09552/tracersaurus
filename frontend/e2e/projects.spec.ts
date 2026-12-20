import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend, type Scenario } from './mock-backend';

const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);

async function open(page: Page, scenario: Scenario, path = '/projects') {
  await mockBackend(page, scenario);
  await page.goto(path);
}

async function axe(page: Page) {
  const result = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
    .analyze();
  return result.violations.map((v) => `${v.id}: ${v.help} (${v.nodes.length})`);
}

/** Saves and waits for the dialog to close: the page behind it is inert until then. */
async function save(page: Page) {
  await byId(page, 'save-project').click();
  await expect(byId(page, 'project-dialog')).toBeHidden();
  // The host is hidden before the modal <dialog> inside it has closed, and the
  // page behind an open modal dialog is inert.
  await page.waitForFunction(() => {
    const modal = document.querySelector('ix-modal');
    return !modal?.shadowRoot?.querySelector('dialog')?.open;
  });
}

const rows = (page: Page) => page.locator('[data-testid="project-row"]');

test.describe('projects', () => {
  test('create, label, search, open', async ({ page }) => {
    await open(page, { roles: ['user'], projects: [] });
    await expect(byId(page, 'empty-state')).toBeVisible();

    await byId(page, 'create-project').click();
    await page.locator('[data-testid="project-name"] input').fill('shop');
    await page.locator('[data-testid="project-labels"] input').fill('web, payments');
    await save(page);
    await expect(rows(page)).toHaveCount(1);

    await byId(page, 'create-project').click();
    await page.locator('[data-testid="project-name"] input').fill('billing');
    await page.locator('[data-testid="project-labels"] input').fill('payments');
    await save(page);
    await expect(rows(page)).toHaveCount(2);

    await page.locator('[data-testid="search"] input').fill('sho');
    await expect(rows(page)).toHaveCount(1);
    await expect(rows(page).first()).toContainText('shop');
    expect(page.url()).toContain('q=sho');

    await page.locator('[data-testid="search"] input').fill('');
    await byId(page, 'label-chip-payments').click();
    await expect(rows(page)).toHaveCount(2);
    await byId(page, 'label-chip-web').click();
    await expect(rows(page)).toHaveCount(1);
    expect(page.url()).toContain('label=web');

    await rows(page).first().locator('[data-testid="open-project"]').click();
    await expect(page).toHaveURL(
      'http://localhost:4300/?project=00000000-0000-4000-8000-000000000001',
    );
  });

  test('REQ-PROJ-008: double-clicking a project opens its dashboard without list filters', async ({
    page,
  }) => {
    await open(
      page,
      { roles: ['user'], projects: [{ name: 'shop', labels: ['web'] }] },
      '/projects?q=shop&label=web&sort=-name',
    );
    await expect(rows(page)).toHaveCount(1);
    await rows(page).first().getByTestId('project-name-text').dblclick();
    await expect(page).toHaveURL(
      'http://localhost:4300/?project=00000000-0000-4000-8000-000000000001',
    );
  });

  test('REQ-PROJ-008: row action buttons have names and do not trigger row navigation', async ({
    page,
  }) => {
    await open(page, { roles: ['user'], projects: [{ name: 'shop', labels: [] }] });
    const row = rows(page).first();
    await expect(row.getByRole('button', { name: 'Open shop dashboard' })).toBeVisible();
    await expect(row.getByRole('button', { name: 'Stages and services for shop' })).toBeVisible();
    await row.getByRole('button', { name: 'Edit shop' }).dblclick();
    await expect(byId(page, 'save-project')).toBeVisible();
    await expect(page).toHaveURL('http://localhost:4300/projects');
  });

  test('REQ-PROJ-008: stages and services opens independently of row navigation', async ({
    page,
  }) => {
    await open(page, { roles: ['user'], projects: [{ name: 'shop', labels: [] }] });
    await rows(page)
      .first()
      .getByRole('button', { name: 'Stages and services for shop' })
      .dblclick();
    await expect(page).toHaveURL(
      'http://localhost:4300/projects/00000000-0000-4000-8000-000000000001',
    );
  });

  test('REQ-PROJ-008: a viewer can open a project with the keyboard', async ({ page }) => {
    await open(page, { roles: ['viewer'], projects: [{ name: 'shop', labels: [] }] });
    const row = rows(page).first();
    await expect(row.getByTestId('edit-project')).toHaveCount(0);
    await row.getByRole('button', { name: 'Open shop dashboard' }).focus();
    await page.keyboard.press('Enter');
    await expect(page).toHaveURL(
      'http://localhost:4300/?project=00000000-0000-4000-8000-000000000001',
    );
  });

  test('REQ-PROJ-008: action tooltip appears on focus and hover', async ({ page }) => {
    await open(page, { roles: ['user'], projects: [{ name: 'shop', labels: [] }] });
    const button = rows(page).first().getByRole('button', { name: 'Open shop dashboard' });
    const tooltip = page.locator('ix-tooltip').filter({ hasText: 'Open shop dashboard' });
    const shown = () =>
      tooltip.evaluate((host) =>
        host.shadowRoot?.querySelector('dialog')?.matches(':popover-open'),
      );
    await button.focus();
    await expect.poll(shown).toBe(true);
    await button.blur();
    await expect.poll(shown).toBe(false);
    await button.hover();
    await expect.poll(shown).toBe(true);
  });

  test('the project table scrolls within the page at compact width', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, { roles: ['user'], projects: [{ name: 'shop', labels: ['a'.repeat(63)] }] });
    const table = page.getByRole('region', { name: 'Projects table' });
    await expect(rows(page)).toHaveCount(1);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
      390,
    );
    expect(await table.evaluate((element) => element.scrollWidth > element.clientWidth)).toBe(true);
    await table.focus();
    await page.keyboard.press('ArrowRight');
    await expect.poll(() => table.evaluate((element) => element.scrollLeft)).toBeGreaterThan(0);
  });

  for (const viewport of [
    { width: 1280, height: 720 },
    { width: 390, height: 844 },
  ]) {
    test(`project edit fields are stacked at ${viewport.width}px`, async ({ page }) => {
      await page.setViewportSize(viewport);
      await open(page, { roles: ['user'], projects: [{ name: 'shop', labels: ['web'] }] });
      await rows(page).first().getByRole('button', { name: 'Edit shop' }).click();
      const name = byId(page, 'project-name');
      const description = byId(page, 'project-description');
      const labels = byId(page, 'project-labels');
      await expect(labels).toBeVisible();
      const bounds = await Promise.all(
        [name, description, labels].map((field) => field.boundingBox()),
      );
      expect(bounds.every((box) => box !== null)).toBe(true);
      expect(bounds[1]!.y).toBeGreaterThanOrEqual(bounds[0]!.y + bounds[0]!.height);
      expect(bounds[2]!.y).toBeGreaterThanOrEqual(bounds[1]!.y + bounds[1]!.height);
      const textarea = await description.locator('textarea').boundingBox();
      expect(textarea!.width).toBeGreaterThanOrEqual(bounds[0]!.width - 2);
    });
  }

  test('problem details show on the fields and the dialog stays open', async ({ page }) => {
    await open(page, { roles: ['user'], projects: [] });
    await byId(page, 'create-project').click();
    await page.locator('[data-testid="project-name"] input').fill('shop');
    await page.locator('[data-testid="project-labels"] input').fill('Bad!');
    await byId(page, 'save-project').click();
    await expect(byId(page, 'error-labels')).toContainText('label');
    await expect(byId(page, 'save-project')).toBeVisible();
  });

  test('a duplicate name is reported', async ({ page }) => {
    await open(page, { roles: ['user'], projects: [{ name: 'shop', labels: [] }] });
    await byId(page, 'create-project').click();
    await page.locator('[data-testid="project-name"] input').fill('shop');
    await byId(page, 'save-project').click();
    await expect(byId(page, 'error-form')).toContainText('already exists');
  });

  test('edit renames and archives a project', async ({ page }) => {
    await open(page, { roles: ['user'], projects: [{ name: 'shop', labels: ['web'] }] });
    await rows(page).first().locator('[data-testid="edit-project"]').click();
    await page.locator('[data-testid="project-name"] input').fill('store');
    await save(page);
    await expect(rows(page).first()).toContainText('store');
    await rows(page).first().locator('[data-testid="edit-project"]').click();
    await byId(page, 'project-archived').click();
    await save(page);
    await expect(rows(page)).toHaveCount(0);
  });

  test('a viewer sees no write controls', async ({ page }) => {
    await open(page, { roles: ['viewer'], projects: [{ name: 'shop', labels: [] }] });
    await expect(rows(page)).toHaveCount(1);
    await expect(byId(page, 'create-project')).toHaveCount(0);
    await expect(byId(page, 'edit-project')).toHaveCount(0);
  });

  test('a failed load shows the trace id', async ({ page }) => {
    await open(page, {
      roles: ['user'],
      projects: [],
      listError: { status: 503, title: 'Service unavailable', traceId: 'trace-77' },
    });
    await expect(byId(page, 'error-trace-id')).toContainText('trace-77');
  });

  test('the page passes axe, with and without the dialog', async ({ page }) => {
    await open(page, { roles: ['user'], projects: [{ name: 'shop', labels: ['web'] }] });
    await expect(rows(page)).toHaveCount(1);
    expect(await axe(page)).toEqual([]);
    await byId(page, 'create-project').click();
    await expect(byId(page, 'save-project')).toBeVisible();
    // The dialog fades in; colors are only final after that.
    await expect.poll(() => axe(page)).toEqual([]);
  });

  test('the project table sorts by a column header and keeps the sort in the URL', async ({
    page,
  }) => {
    await open(page, {
      roles: ['user'],
      projects: [
        { name: 'beta', labels: [] },
        { name: 'alpha', labels: [] },
        { name: 'gamma', labels: [] },
      ],
    });
    const names = rows(page).locator('[data-testid="project-name-text"]');
    await expect(names).toHaveText(['alpha', 'beta', 'gamma']);
    await expect(page.locator('th', { has: byId(page, 'sort-name') })).toHaveAttribute(
      'aria-sort',
      'ascending',
    );

    await byId(page, 'sort-name').click();
    await expect(names).toHaveText(['gamma', 'beta', 'alpha']);
    await expect(page.locator('th', { has: byId(page, 'sort-name') })).toHaveAttribute(
      'aria-sort',
      'descending',
    );
    expect(page.url()).toContain('sort=-name');

    await byId(page, 'sort-created').click();
    await expect(names).toHaveText(['beta', 'alpha', 'gamma']);
    await expect(page.locator('th', { has: byId(page, 'sort-created') })).toHaveAttribute(
      'aria-sort',
      'ascending',
    );
    await byId(page, 'sort-created').click();
    await expect(names).toHaveText(['gamma', 'alpha', 'beta']);
    expect(page.url()).toContain('sort=-createdAt');
  });

  test('the table shows labels and the creation date, and the filters narrow it', async ({
    page,
  }) => {
    await open(page, {
      roles: ['user'],
      projects: [
        { name: 'shop', labels: ['web'] },
        { name: 'billing', labels: ['payments'] },
      ],
    });
    await expect(page.locator('table[data-testid="project-table"]')).toBeVisible();
    await expect(page.locator('th')).toContainText(['Name', 'Labels', 'Created']);
    await expect(rows(page).first().locator('td').nth(2)).toContainText('2026');
    await byId(page, 'label-chip-web').click();
    await expect(rows(page)).toHaveCount(1);
  });

  test('New project opens the form again after it was closed, with the URL still on new=1', async ({
    page,
  }) => {
    await open(page, { roles: ['user'], projects: [{ name: 'shop', labels: [] }] });
    for (let i = 0; i < 2; i++) {
      await page.locator('#top-nav').getByRole('button', { name: 'New project' }).click();
      await expect(page.locator('[data-testid="project-name"] input')).toBeVisible();
      await page.locator('ix-modal-footer ix-button', { hasText: 'Cancel' }).first().click();
      await expect(byId(page, 'project-dialog')).toBeHidden();
      await page.waitForFunction(() => {
        const modal = document.querySelector('ix-modal');
        return !modal?.shadowRoot?.querySelector('dialog')?.open;
      });
    }
    expect(page.url()).not.toContain('new=1');
  });
});
