import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend } from './mock-backend';
import { mockSettings } from './mock-settings';
import { PROJECT } from './mock-versions';

const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);

test.describe('guided tour (REQ-NAV-005)', () => {
  test('leads to the first open step, marks what to click and stays open', async ({ page }) => {
    await mockBackend(page, { roles: ['user'] });
    await mockSettings(page);
    await page.goto(`/projects/${PROJECT}`);
    await page.evaluate(() => localStorage.setItem('tracersaurus.tour', 'open'));
    await page.reload();

    await expect(byId(page, 'tour')).toBeVisible();
    await byId(page, 'tour-step-stages').click();
    await expect(byId(page, 'add-stage')).toHaveClass(/tour-target/);
    await byId(page, 'tour-next').click();
    await expect(byId(page, 'create-service')).toHaveClass(/tour-target/);
    await expect(byId(page, 'create-service')).toBeInViewport();

    const results = await new AxeBuilder({ page }).include('[data-testid="tour"]').analyze();
    expect(results.violations).toEqual([]);

    await byId(page, 'tour-close').click();
    await page.reload();
    await expect(byId(page, 'create-service')).toBeVisible();
    await expect(byId(page, 'tour')).toHaveCount(0);
  });
});
