import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend } from './mock-backend';
import { PROJECT_ID, TRAIN, mockDashboard } from './mock-dashboard';
import { mockHistory } from './mock-history';
import { mockSettings } from './mock-settings';
import { PROJECT, SERVICE, mockVersions } from './mock-versions';

async function openService(page: Page) {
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
  await mockHistory(page);
  await page.goto(`/projects/${PROJECT}/services/${SERVICE}?tab=settings`);
}

/** The box around the panel with this content. */
const panel = (page: Page, id: string) => page.locator(`[data-board-item="${id}"]`);

/** Uses the drag or resize handle of the nth panel as the keyboard does. */
async function steps(
  page: Page,
  handle: 'Drag handle' | 'Resize handle',
  nth: number,
  keys: string[],
) {
  await page.getByRole('button', { name: handle }).nth(nth).focus();
  await page.keyboard.press('Enter');
  for (const key of keys) await page.keyboard.press(key);
  await page.keyboard.press('Enter');
}

const stored = (page: Page, view: string) =>
  page.evaluate((key) => localStorage.getItem(key) ?? '', `tracersaurus.board.${view}`);

test.describe('movable boxes (REQ-NAV-004)', () => {
  test.use({ viewport: { width: 1440, height: 900 } });

  test('the boxes of the dashboard can be moved', async ({ page }) => {
    await mockBackend(page, { roles: ['user'], projects: [{ name: 'shop', labels: [] }] });
    await mockDashboard(page, {});
    await page.goto(`/?project=${PROJECT_ID}&train=${TRAIN}`);
    for (const id of ['timeline', 'releases', 'graph', 'tree', 'overview']) {
      await expect(panel(page, id)).toBeVisible();
    }
    const handles = page.getByRole('button', { name: 'Drag handle' });
    await expect(handles).toHaveCount(5);
    // The second box is the releases: one step down makes it a row taller.
    await steps(page, 'Resize handle', 1, ['ArrowDown']);
    await expect.poll(() => stored(page, 'dashboard')).toContain('"id":"releases"');
    const saved = await stored(page, 'dashboard');
    await page.reload();
    await expect(panel(page, 'releases')).toBeVisible();
    expect(await stored(page, 'dashboard')).toBe(saved);
  });
});

test.describe('curl snippets of a service (REQ-SVC-007)', () => {
  test('show the one call for a release with the key placeholder, and copy it', async ({
    page,
    context,
  }) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await openService(page);
    const release = page.getByTestId('snippet-register');
    await expect(release).toContainText('/api/v1/releases');
    await expect(release).toContainText(`"project": "${PROJECT}"`);
    await expect(release).toContainText('"service": "orders"');
    await expect(page.getByTestId('snippet-add')).not.toHaveAttribute('open');
    await expect(release).toContainText('-H "X-API-Key: ${TRACERSAURUS_KEY}"');
    await release.getByTestId('copy-snippet').click();
    await expect(release.getByTestId('copied-snippet')).toBeVisible();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toContain('curl -X POST');

    await page.getByTestId('snippet-archive').locator('summary').click();
    await expect(page.getByTestId('snippet-archive')).toContainText('"archived": true');
    const scan = await new AxeBuilder({ page }).analyze();
    expect(scan.violations.filter((v) => ['critical', 'serious'].includes(v.impact ?? ''))).toEqual(
      [],
    );
  });
});

test.describe('service page tabs (REQ-SVC-010)', () => {
  test('opens on the versions, a chosen tab stays after a reload', async ({ page }) => {
    await openService(page);
    await page.goto(`/projects/${PROJECT}/services/${SERVICE}`);
    await expect(page.getByTestId('versions-table')).toBeVisible();
    await expect(page.getByTestId('snippet-register')).toHaveCount(0);
    await page.getByTestId('tab-settings').click();
    await expect(page).toHaveURL(/tab=settings/);
    await expect(page.getByTestId('snippet-register')).toBeVisible();
    await expect(page.getByTestId('rule-list')).toBeVisible();
    await mockHistory(page);
    await page.reload();
    await expect(page.getByTestId('tab-settings')).toHaveAttribute('aria-current', 'page');
    await expect(page.getByTestId('detail-purl')).toBeVisible();
  });
});
