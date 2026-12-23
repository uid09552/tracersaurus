import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend } from './mock-backend';

const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);
const name = (page: Page) => page.getByRole('link', { name: 'Tracersaurus' }).first();

test.describe('release snake (REQ-NAV-006)', () => {
  test('a long press on the name opens the game; a click stays a click', async ({ page }) => {
    await mockBackend(page, { roles: ['viewer'] });
    await page.goto('/projects');

    await name(page).click({ delay: 1200 });
    await expect(byId(page, 'snake')).toBeVisible();
    await expect(page).toHaveURL(/\/projects$/);

    const results = await new AxeBuilder({ page }).include('[data-testid="snake"]').analyze();
    expect(results.violations).toEqual([]);

    await page.keyboard.press('ArrowUp');
    await expect(byId(page, 'snake-status')).toContainText('A bug got you');
    await page.keyboard.press(' ');
    await expect(byId(page, 'snake-status')).toContainText('Start with an arrow key');

    await page.keyboard.press('Escape');
    await expect(byId(page, 'snake')).toHaveCount(0);
    await name(page).click();
    await expect(page).toHaveURL(/\/(\?.*)?$/);
  });
});
