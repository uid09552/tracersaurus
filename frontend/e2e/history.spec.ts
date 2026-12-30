import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend } from './mock-backend';
import { PROJECT, SERVICE, V240, mockVersions } from './mock-versions';
import { mockSettings } from './mock-settings';
import { mockDependents } from './mock-dependents';
import { mockSboms } from './mock-sboms';
import { mockHistory } from './mock-history';

const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);
const rows = (page: Page) => byId(page, 'history-table').locator('tbody tr');

async function axe(page: Page) {
  const result = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
    .analyze();
  return result.violations.map((v) => `${v.id}: ${v.help} (${v.nodes.length})`);
}

test.describe('REQ-AUD-003: the audit log', () => {
  test('is in the menu, lists old and new values and can be searched', async ({ page }) => {
    await page.addInitScript(() => localStorage.setItem('tracersaurus.navigation-open', '1'));
    await mockBackend(page, { roles: ['viewer'] });
    const asked = await mockHistory(page);
    await page.goto('/');
    await page
      .getByRole('navigation', { name: 'Main navigation' })
      .getByRole('link', { name: 'Audit log' })
      .click();
    await expect(page).toHaveURL(/\/audit$/);
    await expect(rows(page)).toHaveCount(2);
    await expect(rows(page).first()).toContainText('Grace');
    await expect(rows(page).first()).toContainText('shop / orders 2.4.0 prod');
    await expect(rows(page).first()).toContainText('plannedDate: 2027-02-01 → 2027-03-15');
    expect(await axe(page)).toEqual([]);

    await byId(page, 'history-search').locator('input').fill('release');
    await expect(rows(page)).toHaveCount(1);
    await expect(rows(page).first()).toContainText('releaseNotes: first → second');
    expect(asked.at(-1)?.get('q')).toBe('release');
  });
});

test.describe('REQ-AUD-004: history where the record is shown', () => {
  test('the version page asks for the changes of that version', async ({ page }) => {
    await mockBackend(page, { roles: ['user'] });
    await mockVersions(page);
    await mockSboms(page);
    await mockDependents(page);
    const asked = await mockHistory(page);
    await page.goto(`/projects/${PROJECT}/versions/${V240}`);
    await expect(rows(page)).toHaveCount(2);
    expect(asked[0].get('serviceVersionId')).toBe(V240);
  });

  test('the service page asks for the changes of that service', async ({ page }) => {
    await mockBackend(page, { roles: ['user'] });
    await mockVersions(page);
    const state = await mockSettings(page);
    state.services.push({
      id: SERVICE,
      projectId: PROJECT,
      name: 'orders',
      tags: {},
      archived: false,
      version: 1,
    });
    const asked = await mockHistory(page);
    await page.goto(`/projects/${PROJECT}/services/${SERVICE}?tab=history`);
    await expect(rows(page)).toHaveCount(2);
    expect(asked[0].get('serviceId')).toBe(SERVICE);
  });
});
