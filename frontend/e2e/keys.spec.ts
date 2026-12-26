import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend, type Scenario } from './mock-backend';
import { mockKeys, type Keys } from './mock-keys';

const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);
const input = (page: Page, id: string) => page.locator(`[data-testid="${id}"] input`);

async function open(
  page: Page,
  scenario: Scenario,
  initial: Parameters<typeof mockKeys>[2] = [],
): Promise<Keys> {
  await mockBackend(page, scenario);
  const keys = await mockKeys(page, scenario.roles.includes('user') ? 'user' : 'viewer', initial);
  await page.goto('/settings');
  return keys;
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

test.describe('personal settings: API keys', () => {
  test('shows the profile and an empty list', async ({ page }) => {
    await open(page, user);
    await expect(byId(page, 'profile-name')).toHaveText('Release Manager');
    await expect(byId(page, 'profile-tenant')).toHaveText('Acme');
    await expect(byId(page, 'profile-role')).toHaveText('user');
    await expect(byId(page, 'empty-state')).toBeVisible();
    await expect(byId(page, 'dev-notice')).toHaveCount(0);
  });

  test('create a key, see the secret once, then revoke it', async ({ page }) => {
    const keys = await open(page, user);
    await byId(page, 'create-key').click();
    await input(page, 'new-key-name').fill('release pipeline');
    await byId(page, 'save-key').click();

    // The secret is in the dialog, with the warning.
    await expect(byId(page, 'secret')).toHaveText(/^trsk_abcdefghij01_[A-Z]{8}/);
    await expect(byId(page, 'secret-warning')).toContainText('only once');
    const secret = [...keys.secrets.values()][0];
    expect(await byId(page, 'secret').textContent()).toBe(secret);
    expect(keys.created).toHaveLength(1);
    expect((keys.created[0] as { role: string }).role).toBe('user');

    await byId(page, 'done-secret').click();
    await closed(page, 'key-dialog');
    // The list shows the prefix, never the secret.
    const row = byId(page, 'keys-table').locator('tbody tr');
    await expect(row).toHaveCount(1);
    await expect(row.locator('[data-testid="key-name"]')).toHaveText('release pipeline');
    await expect(row.locator('[data-testid="key-prefix"]')).toHaveText('trsk_abcdefghij01');
    await expect(row.locator('[data-testid="key-last-used"]')).toHaveText('Never');
    await expect(row.locator('[data-testid="key-state"]')).toHaveText('Active');
    // The MCP card keeps the key until the page is left (REQ-KEY-009).
    await expect(byId(page, 'mcp-config')).toContainText(secret);
    await page.reload();
    await expect(byId(page, 'keys-table')).toBeVisible();
    expect(await page.content()).not.toContain(secret);

    // Opening the dialog again does not bring the secret back.
    await byId(page, 'create-key').click();
    await expect(byId(page, 'secret')).toHaveCount(0);
    await expect(input(page, 'new-key-name')).toBeVisible();
    await expect(page.getByRole('dialog').locator(':focus')).toHaveCount(1);
    await page.keyboard.press('Escape');
    await closed(page, 'key-dialog');

    // Revoking asks first.
    await row.locator('[data-testid="revoke-key"] button').click();
    await expect(byId(page, 'revoke-dialog')).toContainText('release pipeline');
    await byId(page, 'confirm-revoke').click();
    await closed(page, 'revoke-dialog');
    await expect(row.locator('[data-testid="key-state"]')).toHaveText('Revoked');
    await expect(row.locator('[data-testid="revoke-key"]')).toHaveCount(0);
  });

  test('a form with problems is not sent', async ({ page }) => {
    const keys = await open(page, user);
    await byId(page, 'create-key').click();
    await byId(page, 'save-key').click();
    await expect(byId(page, 'error-name')).toBeVisible();
    await input(page, 'new-key-name').fill('ci');
    await input(page, 'new-key-expiry').fill('2000/01/01');
    await byId(page, 'save-key').click();
    await expect(byId(page, 'error-expiry')).toContainText('future');
    expect(keys.created).toHaveLength(0);
  });

  test('a viewer can only create viewer keys', async ({ page }) => {
    const keys = await open(page, viewer);
    await expect(byId(page, 'profile-role')).toHaveText('viewer');
    await byId(page, 'create-key').click();
    await expect(byId(page, 'new-key-role').locator('ix-select-item')).toHaveCount(1);
    await expect(byId(page, 'new-key-role').locator('ix-select-item')).toHaveAttribute(
      'value',
      'viewer',
    );
    await input(page, 'new-key-name').fill('read-only dashboard');
    await byId(page, 'save-key').click();
    await expect(byId(page, 'secret')).toBeVisible();
    expect((keys.created[0] as { role: string }).role).toBe('viewer');
    await byId(page, 'done-secret').click();
    await closed(page, 'key-dialog');
    await expect(byId(page, 'key-role')).toHaveText('viewer');
  });

  test('a user may choose between user and viewer', async ({ page }) => {
    await open(page, user);
    await byId(page, 'create-key').click();
    await expect(byId(page, 'new-key-role').locator('ix-select-item')).toHaveCount(2);
  });

  test('lists expired and revoked keys without a revoke button', async ({ page }) => {
    await open(page, user, [
      { name: 'live', expiresAt: '2099-01-01T23:59:59Z', lastUsedAt: '2027-01-02T10:30:00Z' },
      { name: 'old', expiresAt: '2020-01-01T23:59:59Z' },
      { name: 'gone', revokedAt: '2027-01-03T00:00:00Z' },
    ]);
    const states = page.locator('[data-testid="key-state"]');
    await expect(states).toHaveText(['Active', 'Expired', 'Revoked']);
    await expect(page.locator('[data-testid="revoke-key"]')).toHaveCount(1);
    await expect(page.locator('[data-testid="key-last-used"]').first()).toHaveText(
      '02-01-2027 10:30',
    );
  });

  test('says in dev mode that keys are not checked', async ({ page }) => {
    await open(page, { roles: ['user'], devMode: true });
    await expect(byId(page, 'dev-notice')).toContainText('API keys are not checked');
  });

  test('axe finds nothing', async ({ page }) => {
    await open(page, user, [{ name: 'live' }]);
    await expect(byId(page, 'keys-table').locator('tbody tr')).toHaveCount(1);
    expect(await axe(page)).toEqual([]);
    await byId(page, 'create-key').click();
    await expect(byId(page, 'save-key')).toBeVisible();
    // The dialog fades in; colors are only final after that.
    await expect.poll(() => axe(page)).toEqual([]);
  });
});

test.describe('REQ-KEY-009: MCP configuration', () => {
  const config = async (page: Page, id: string) =>
    JSON.parse((await byId(page, id).textContent()) ?? '') as unknown;
  const expected = (page: Page, key: string) => ({
    mcpServers: {
      tracersaurus: {
        type: 'http',
        url: `${new URL(page.url()).origin}/mcp`,
        headers: { 'X-API-Key': key },
      },
    },
  });

  test('shows the JSON with a placeholder, then with the new key, and copies it', async ({
    page,
    context,
  }) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    const keys = await open(page, user);
    expect(await config(page, 'mcp-config')).toEqual(expected(page, '${TRACERSAURUS_KEY}'));

    await byId(page, 'create-key').click();
    await input(page, 'new-key-name').fill('assistant');
    await byId(page, 'save-key').click();
    await expect(byId(page, 'dialog-mcp-config')).toBeVisible();
    const secret = [...keys.secrets.values()][0];
    expect(await config(page, 'dialog-mcp-config')).toEqual(expected(page, secret));
    expect(await axe(page)).toEqual([]);

    await byId(page, 'done-secret').click();
    await closed(page, 'key-dialog');
    await byId(page, 'copy-mcp').click();
    const copied = await page.evaluate(() => navigator.clipboard.readText());
    expect(JSON.parse(copied)).toEqual(expected(page, secret));
    const stored = await page.evaluate(() =>
      JSON.stringify({ ...localStorage, ...sessionStorage }),
    );
    expect(stored).not.toContain(secret);

    await byId(page, 'keys-table').getByRole('button', { name: 'Revoke assistant' }).click();
    await byId(page, 'confirm-revoke').click();
    await expect(byId(page, 'mcp-config')).not.toContainText(secret);
  });

  test('links to the API explorer, without the key (REQ-KEY-010)', async ({ page }) => {
    const keys = await open(page, user);
    const link = byId(page, 'api-explorer');
    await expect(link).toHaveAttribute('href', '/swagger/');
    await expect(link).toHaveAttribute('target', '_blank');
    await expect(link).toHaveAttribute('rel', 'noopener');
    await expect(page.getByText('under "Authorize"')).toBeVisible();

    await byId(page, 'create-key').click();
    await input(page, 'new-key-name').fill('explorer');
    await byId(page, 'save-key').click();
    const dialog = byId(page, 'dialog-api-explorer');
    await expect(dialog).toHaveAttribute('href', '/swagger/');
    await expect(dialog).toHaveAttribute('target', '_blank');
    const secret = [...keys.secrets.values()][0];
    for (const each of [link, dialog]) {
      expect(await each.getAttribute('href')).not.toContain(secret);
    }
    expect(await axe(page)).toEqual([]);
  });
});
