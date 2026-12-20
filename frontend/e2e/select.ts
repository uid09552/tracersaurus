import type { Page } from '@playwright/test';

/** Opens the drop-down with this test id and picks the option with this value. */
export async function choose(page: Page, testid: string, value: string): Promise<void> {
  const host = page.locator(`[data-testid="${testid}"]`);
  const label = await host
    .locator(`ix-select-item[value="${value}"]`)
    .evaluate(
      (el) => (el as unknown as { label?: string }).label ?? el.getAttribute('label') ?? '',
    );
  await host.getByRole('button').first().click();
  await page.getByRole('option', { name: label, exact: true }).click();
}
