import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend } from './mock-backend';
import { mockDependents } from './mock-dependents';
import { mockSboms } from './mock-sboms';
import { PROJECT, V240, mockVersions } from './mock-versions';

const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);

async function open(page: Page, options: Parameters<typeof mockDependents>[1] = {}) {
  await mockBackend(page, { roles: ['viewer'] });
  await mockVersions(page);
  await mockSboms(page);
  const dependents = await mockDependents(page, options);
  await page.goto(`/projects/${PROJECT}/versions/${V240}`);
  return dependents;
}

test.describe('used by (REQ-DEP-007)', () => {
  test('lists the direct dependents with their stages', async ({ page }) => {
    await open(page);
    await expect(byId(page, 'dependents-table').locator('tbody tr')).toHaveCount(1);
    await expect(byId(page, 'dependents-table')).toContainText('orders');
    await expect(byId(page, 'dependents-table')).toContainText('dev: Released, qa: Planned');
    await expect(byId(page, 'dependents-version')).toHaveText('3.4.0');
  });

  test('indirect dependents are asked for and show their path', async ({ page }) => {
    const dependents = await open(page);
    await expect(byId(page, 'dependents-table').locator('tbody tr')).toHaveCount(1);
    await byId(page, 'dependents-transitive').locator('input').click();
    await expect(byId(page, 'dependents-table').locator('tbody tr')).toHaveCount(2);
    await expect(byId(page, 'dependents-table')).toContainText('web 9.0.0 → orders 3.4.0');
    expect(dependents.transitive).toEqual([null, 'true']);
  });

  test('a version nobody uses says so; withdrawn versions that are left out are counted', async ({
    page,
  }) => {
    await open(page, { none: true, archivedHidden: 3 });
    await expect(byId(page, 'dependents-empty')).toBeVisible();
    await expect(byId(page, 'dependents-archived')).toContainText(
      '3 withdrawn versions are not shown',
    );
  });

  test('a failed load shows the trace ID', async ({ page }) => {
    await open(page, { fail: true });
    await expect(byId(page, 'dependents-panel')).toContainText('trace-88');
  });

  test('has no accessibility violations', async ({ page }) => {
    await open(page);
    await expect(byId(page, 'dependents-table').locator('tbody tr')).toHaveCount(1);
    const result = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
      .analyze();
    expect(result.violations.map((v) => `${v.id}: ${v.help}`)).toEqual([]);
  });
});
