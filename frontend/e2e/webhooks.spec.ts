import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend } from './mock-backend';
import { mockSettings } from './mock-settings';
import { RELAY_ID, mockWebhooks, type Webhooks } from './mock-webhooks';

const SHOP = '00000000-0000-4000-8000-000000000001';
const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);
const input = (page: Page, id: string) => page.locator(`[data-testid="${id}"] input`);
const rows = (page: Page) => byId(page, 'webhooks-table').locator('tbody tr');
const ADDRESS = 'https://hooks.example.com/t/token-abc';

async function open(
  page: Page,
  role: 'user' | 'viewer',
  initial: Parameters<typeof mockWebhooks>[1] = [],
): Promise<Webhooks> {
  await mockBackend(page, { roles: [role], projects: [{ name: 'shop', labels: [] }] });
  await mockSettings(page);
  // Registered last, so it answers instead of the empty one of the settings mock.
  const webhooks = await mockWebhooks(page, initial);
  await page.goto(`/projects/${SHOP}`);
  return webhooks;
}

/** `within` limits the check to an open dialog: the page behind it is covered. */
async function axe(page: Page, within?: string) {
  const builder = new AxeBuilder({ page }).withTags([
    'wcag2a',
    'wcag2aa',
    'wcag21a',
    'wcag21aa',
    'wcag22aa',
  ]);
  if (within) builder.include(within);
  const result = await builder.analyze();
  return result.violations.map((v) => `${v.id}: ${v.help} (${v.nodes.length})`);
}

/** The page behind an open modal dialog is inert until it has closed. */
async function closed(page: Page, dialog: string) {
  await expect(byId(page, dialog)).toBeHidden();
  await expect(page.locator('[role="dialog"]:visible')).toHaveCount(0);
}

async function add(page: Page, name: string, url: string) {
  await byId(page, 'add-webhook').click();
  await expect(input(page, 'webhook-name')).toBeVisible();
  await input(page, 'webhook-name').fill(name);
  await input(page, 'webhook-url').fill(url);
  await byId(page, 'save-webhook').click();
}

/** Everywhere the page could have kept a value. */
async function kept(page: Page): Promise<string> {
  const stored = await page.evaluate(() => JSON.stringify({ ...localStorage, ...sessionStorage }));
  return `${page.url()} ${stored} ${await page.content()}`;
}

test.describe('REQ-WHK-010: webhooks in the project settings', () => {
  test('REQ-WHK-010: a viewer sees the webhook with its host and no action', async ({ page }) => {
    const state = await open(page, 'viewer', [{ name: 'relay' }]);
    state.deliveries.set(RELAY_ID, [
      {
        id: '50000000-0000-4000-8000-000000000001',
        type: 'release.recorded',
        stageEventId: '60000000-0000-4000-8000-000000000001',
        state: 'failed',
        attempts: 10,
        lastStatusCode: 503,
        lastError: 'status',
        createdAt: '2027-01-02T10:30:00Z',
      },
    ]);
    await page.reload();
    await expect(rows(page)).toHaveCount(1);
    await expect(byId(page, 'webhook-row-name')).toHaveText('relay');
    await expect(byId(page, 'webhook-row-host')).toHaveText('hooks.example.com');
    await expect(byId(page, 'webhook-row-state')).toHaveText('On');
    await expect(byId(page, 'webhook-row-last')).toHaveText('Failed, 02-01-2027 10:30');
    for (const control of ['add-webhook', 'change-webhook', 'delete-webhook']) {
      await expect(byId(page, control)).toHaveCount(0);
    }

    // Reading what was sent is not a change.
    await byId(page, 'webhooks-table').getByRole('link', { name: 'relay' }).click();
    await expect(byId(page, 'delivery-type')).toHaveText('release.recorded');
    await expect(byId(page, 'delivery-state')).toHaveText('Failed');
    await expect(byId(page, 'delivery-attempts')).toHaveText('10');
    await expect(byId(page, 'delivery-status')).toHaveText('503');
    await expect(byId(page, 'delivery-reason')).toHaveText('Error status');
    await expect(byId(page, 'delivery-time')).toHaveText('02-01-2027 10:30');
    expect(page.url()).toMatch(new RegExp(`/projects/${SHOP}$`));
    expect(await axe(page)).toEqual([]);
    await byId(page, 'close-deliveries').click();
    await expect(byId(page, 'deliveries-panel')).toHaveCount(0);
  });

  test('REQ-WHK-010: add a webhook and see the secret once', async ({ page, context }) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    const logged: string[] = [];
    page.on('console', (m) => logged.push(m.text()));
    const state = await open(page, 'user');
    await expect(byId(page, 'webhooks-empty')).toBeVisible();
    await add(page, 'relay', ADDRESS);

    await expect(byId(page, 'webhook-secret-warning')).toContainText('only once');
    const secret = state.secrets[0];
    await expect(byId(page, 'webhook-secret')).toHaveText(secret);
    await byId(page, 'copy-webhook-secret').click();
    await expect(byId(page, 'webhook-copied')).toBeVisible();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(secret);
    expect(state.writes[0].body).toEqual({
      name: 'relay',
      url: ADDRESS,
      events: ['release.recorded', 'release.rolledBack', 'release.corrected'],
      active: true,
    });

    await byId(page, 'done-webhook-secret').click();
    await closed(page, 'webhook-dialog');
    await expect(byId(page, 'webhook-row-host')).toHaveText('hooks.example.com');
    await expect(byId(page, 'webhook-row-last')).toHaveText('None in 30 days');
    for (const hidden of [secret, 'token-abc']) {
      expect(await kept(page)).not.toContain(hidden);
      expect(logged.join(' ')).not.toContain(hidden);
    }

    // Opening the dialog again brings back neither the secret nor the address.
    await byId(page, 'add-webhook').click();
    await expect(input(page, 'webhook-url')).toBeVisible();
    await expect(input(page, 'webhook-url')).toHaveValue('');
    await expect(byId(page, 'webhook-secret')).toHaveCount(0);
  });

  test('REQ-WHK-010: change a webhook, keeping the address, and switch it off', async ({
    page,
  }) => {
    const state = await open(page, 'user', [
      { name: 'relay', active: false, pausedAt: '2027-01-02T10:30:00Z' },
    ]);
    await expect(byId(page, 'webhook-row-state')).toHaveText('Paused since 02-01-2027 10:30');
    await byId(page, 'change-webhook').getByRole('button').click();
    await expect(input(page, 'webhook-name')).toHaveValue('relay');
    await expect(input(page, 'webhook-url')).toHaveValue('');
    await input(page, 'webhook-name').fill('chat');
    await input(page, 'webhook-active').click();
    await expect(input(page, 'webhook-active')).toBeChecked();
    await byId(page, 'save-webhook').click();
    await closed(page, 'webhook-dialog');
    await expect(byId(page, 'webhook-row-name')).toHaveText('chat');
    await expect(byId(page, 'webhook-row-state')).toHaveText('On');
    expect(state.writes.at(-1)).toEqual({
      method: 'PATCH',
      ifMatch: '"1"',
      body: { name: 'chat', active: true },
    });

    await byId(page, 'change-webhook').getByRole('button').click();
    await expect(input(page, 'webhook-name')).toBeVisible();
    await input(page, 'webhook-active').click();
    await expect(input(page, 'webhook-active')).not.toBeChecked();
    await byId(page, 'save-webhook').click();
    await closed(page, 'webhook-dialog');
    await expect(byId(page, 'webhook-row-state')).toHaveText('Off');
    expect(state.writes.at(-1)?.body).toEqual({ active: false });
  });

  test('REQ-WHK-010: delete a webhook after a confirmation', async ({ page }) => {
    const state = await open(page, 'user', [{ name: 'relay' }]);
    await byId(page, 'delete-webhook').getByRole('button').click();
    await expect(byId(page, 'webhook-delete-dialog')).toContainText('relay');
    expect(state.writes).toHaveLength(0);
    await byId(page, 'confirm-delete-webhook').click();
    await closed(page, 'webhook-delete-dialog');
    await expect(byId(page, 'webhooks-empty')).toBeVisible();
    expect(state.writes.map((w) => w.method)).toEqual(['DELETE']);
  });

  test('REQ-WHK-010: problems show at the form', async ({ page }) => {
    const state = await open(page, 'user');
    await expect(byId(page, 'webhooks-empty')).toBeVisible();
    expect(await axe(page)).toEqual([]);
    await byId(page, 'add-webhook').click();
    await expect(input(page, 'webhook-name')).toBeVisible();
    await byId(page, 'save-webhook').click();
    await expect(byId(page, 'webhook-error-name')).toBeVisible();
    await expect(byId(page, 'webhook-error-url')).toBeVisible();
    expect(state.writes).toHaveLength(0);

    await input(page, 'webhook-name').fill('relay');
    await input(page, 'webhook-url').fill('https://other.example.net/x');
    await byId(page, 'save-webhook').click();
    await expect(byId(page, 'webhook-error-url')).toContainText('not allowed');
    await expect(input(page, 'webhook-url')).toBeFocused();
    // The dialog fades in; colors are only final after that.
    await expect.poll(() => axe(page, '[role="dialog"]')).toEqual([]);
    await page.keyboard.press('Escape');
    await closed(page, 'webhook-dialog');
  });

  test('REQ-WHK-010: says that an operator has to allow hosts', async ({ page }) => {
    const state = await open(page, 'user');
    state.disabled = true;
    await add(page, 'relay', ADDRESS);
    await closed(page, 'webhook-dialog');
    await expect(byId(page, 'webhooks-disabled')).toContainText('operator');
    expect(await kept(page)).not.toContain('token-abc');
  });
});
