import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend } from './mock-backend';

const SHOP = '00000000-0000-4000-8000-000000000001';
const PAYMENTS = '00000000-0000-4000-8000-000000000a01';
const LEDGER = '00000000-0000-4000-8000-000000000a02';
const VERSION = '00000000-0000-4000-8000-000000000b01';
const TRAIN = '00000000-0000-4000-8000-000000000c01';
const audit = {
  createdAt: '2027-01-05T10:00:00Z',
  createdBy: { id: 'u', displayName: 'U' },
};
const service = (id: string, name: string, archived = false) => ({
  id,
  projectId: SHOP,
  name,
  tags: {},
  archived,
  audit,
});
const SERVICES = [
  service(PAYMENTS, 'payments-api'),
  service(LEDGER, 'ledger'),
  service('00000000-0000-4000-8000-000000000a03', 'payments-old', true),
];
const train = {
  id: TRAIN,
  projectId: SHOP,
  name: 'RT-2027-01',
  startDate: '2027-01-04',
  endDate: '2027-01-29',
  archived: false,
  audit,
};
const down = {
  status: 503,
  contentType: 'application/problem+json',
  json: { type: 'about:blank', title: 'Service unavailable', status: 503, traceId: 't' },
};

const palette = (page: Page) => page.getByRole('dialog', { name: 'Search', exact: true });
const field = (page: Page) => palette(page).getByRole('combobox');
const option = (page: Page, name: RegExp) => palette(page).getByRole('option', { name });
const chosen = (page: Page) => palette(page).locator('[aria-selected="true"]');
const tab = (page: Page, name: RegExp) => palette(page).getByRole('button', { name });
const trigger = (page: Page) =>
  page.locator('#top-nav').getByRole('button', { name: 'Search or run a command' });

async function open(page: Page, role: 'viewer' | 'user' = 'viewer', path = '/projects') {
  const calls = { services: 0, fail: false };
  await mockBackend(page, { roles: [role] });
  await page.route(/\/api\/v1\/projects\/[0-9a-f-]+\/services(\?.*)?$/, (route) => {
    calls.services += 1;
    if (calls.fail) return route.fulfill(down);
    return route.fulfill({
      json: { items: route.request().url().includes(SHOP) ? SERVICES : [] },
    });
  });
  await page.route(/\/api\/v1\/services\/[0-9a-f-]+$/, (route) =>
    route.fulfill({
      headers: { etag: '"1"' },
      json: SERVICES.find((s) => route.request().url().endsWith(s.id)),
    }),
  );
  await page.route(/\/api\/v1\/services\/[0-9a-f-]+\/versions(\?.*)?$/, (route) =>
    route.fulfill({
      json: {
        items: [
          {
            id: VERSION,
            serviceId: PAYMENTS,
            serviceName: 'payments-api',
            projectId: SHOP,
            version: '2.10.0',
            tags: {},
            stages: [],
            archived: false,
            audit,
          },
        ].filter((v) => route.request().url().includes(v.serviceId)),
      },
    }),
  );
  await page.route(/\/api\/v1\/schedule\?/, (route) => route.fulfill({ json: { items: [] } }));
  await page.route(/\/api\/v1\/timeline\?/, (route) =>
    route.fulfill({
      json: { items: [{ train, milestones: [], stageWindows: [] }], truncated: false },
    }),
  );
  await page.goto(path);
  await expect(trigger(page)).toBeVisible();
  return calls;
}

async function search(page: Page, text: string) {
  await page.keyboard.press('Control+k');
  await expect(field(page)).toBeFocused();
  await page.keyboard.type(text);
}

test.describe('global search (REQ-NAV-002)', () => {
  test('the shortcut opens it and Enter opens the first menu match', async ({ page }) => {
    await open(page);
    await search(page, 'calen');
    await expect(chosen(page)).toContainText('Calendar');
    await page.keyboard.press('Enter');
    await expect(page).toHaveURL(/\/calendar$/);
    await expect(palette(page)).toBeHidden();
    await search(page, '');
    await expect(field(page)).toHaveValue('');
  });

  test('the field in the top navigation opens it, Escape and the shortcut close it', async ({
    page,
  }) => {
    await open(page);
    await trigger(page).click();
    await expect(field(page)).toBeFocused();
    await expect(option(page, /Dashboard/)).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(palette(page)).toBeHidden();
    await page.keyboard.press('Control+k');
    await expect(palette(page)).toBeVisible();
    await page.keyboard.press('Control+k');
    await expect(palette(page)).toBeHidden();
  });

  test('finds services, versions and release trains, each with its page', async ({ page }) => {
    await open(page);
    await search(page, 'payments');
    await expect(option(page, /payments-api Service in Payments/)).toBeVisible();
    await expect(option(page, /payments-old/)).toHaveCount(0);
    await option(page, /payments-api 2\.10\.0 Version in Payments/).click();
    await expect(page).toHaveURL(new RegExp(`/projects/${SHOP}/versions/${VERSION}$`));

    await search(page, 'rt-2027');
    await expect(chosen(page)).toContainText('RT-2027-01');
    await page.keyboard.press('Enter');
    await expect(page).toHaveURL(new RegExp(`/projects/${SHOP}/trains/${TRAIN}$`));
  });

  test('the tabs show one kind and how many match', async ({ page }) => {
    await open(page);
    await search(page, 'payments');
    await expect(tab(page, /^Versions/)).toHaveText('Versions1');
    await expect(tab(page, /^Release trains/)).toHaveText('Release trains1');
    // A tab without results is left out.
    await expect(tab(page, /^Commands/)).toHaveCount(0);
    await tab(page, /^Versions/).click();
    await expect(palette(page).getByRole('option')).toHaveCount(1);
    await expect(option(page, /2\.10\.0/)).toBeVisible();
  });

  test('the arrow keys choose, and the right arrow completes the name', async ({ page }) => {
    await open(page);
    await search(page, '');
    await expect(chosen(page)).toContainText('Dashboard');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowDown');
    await expect(chosen(page)).toContainText('Services');
    await page.keyboard.press('ArrowUp');
    await expect(chosen(page)).toContainText('Projects');
    await page.keyboard.type('ledg');
    await expect(chosen(page)).toContainText('ledger');
    await page.keyboard.press('ArrowRight');
    await expect(field(page)).toHaveValue('ledger');
  });

  test('a jump from one service to another shows the other one', async ({ page }) => {
    await open(page, 'viewer', `/projects/${SHOP}/services/${PAYMENTS}`);
    await expect(page.getByRole('heading', { name: 'payments-api' })).toBeVisible();
    await search(page, 'ledger');
    await expect(chosen(page)).toContainText('ledger');
    await page.keyboard.press('Enter');
    await expect(page).toHaveURL(new RegExp(LEDGER));
    await expect(page.getByRole('heading', { name: 'ledger' })).toBeVisible();
  });

  test('runs commands: the create forms open', async ({ page }) => {
    await open(page, 'user', `/projects?project=${SHOP}`);
    for (const [command, dialog] of [
      ['New service', 'New service'],
      ['New release train', 'New release train'],
      ['New project', 'New project'],
    ]) {
      await search(page, command);
      await page.keyboard.press('Enter');
      await expect(page.getByRole('dialog', { name: dialog })).toBeVisible();
      await expect(page).not.toHaveURL(/new=/);
      await page.keyboard.press('Escape');
      await expect(page.getByRole('dialog', { name: dialog })).toBeHidden();
    }
  });

  test('runs commands: log out', async ({ page }) => {
    await open(page);
    await search(page, 'log out');
    await page.keyboard.press('Enter');
    await expect(page).toHaveURL(/\/signed-out$/);
  });

  test('a viewer gets no create commands', async ({ page }) => {
    await open(page);
    await search(page, '');
    await tab(page, /^Commands/).click();
    await expect(option(page, /Show late releases/)).toBeVisible();
    await expect(option(page, /^New/)).toHaveCount(0);
  });

  test('reads the data only when it is used', async ({ page }) => {
    const calls = await open(page);
    await page.waitForTimeout(300);
    expect(calls.services).toBe(0);
    await trigger(page).click();
    await expect.poll(() => calls.services).toBeGreaterThan(0);
  });

  test('the menu still works when the data cannot be read, and a retry reads it', async ({
    page,
  }) => {
    const calls = await open(page);
    calls.fail = true;
    await search(page, 'ledger');
    await expect(palette(page).getByText('Some results could not be loaded.')).toBeVisible();
    calls.fail = false;
    await palette(page).getByRole('button', { name: 'Retry' }).click();
    await expect(option(page, /ledger/)).toBeVisible();
  });

  test('says when nothing matches', async ({ page }) => {
    await open(page);
    await search(page, 'nothing-like-this');
    await expect(palette(page).getByText('No results')).toBeVisible();
    await page.keyboard.press('Enter');
    await expect(palette(page)).toBeVisible();
  });

  test('works on a narrow screen', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 800 });
    await open(page);
    await trigger(page).click();
    await expect(field(page)).toBeFocused();
    await page.keyboard.type('calen');
    await page.keyboard.press('Enter');
    await expect(page).toHaveURL(/\/calendar$/);
  });

  test('the shortcut does nothing while another dialog is open', async ({ page }) => {
    await open(page, 'user', '/projects?new=1');
    await expect(page.getByRole('dialog', { name: 'New project' })).toBeVisible();
    await page.keyboard.press('Control+k');
    await expect(palette(page)).toBeHidden();
  });

  test('the signed-out page has no search', async ({ page }) => {
    await mockBackend(page, { roles: ['viewer'] });
    await page.goto('/signed-out');
    await expect(page.locator('#top-nav')).toBeVisible();
    await expect(trigger(page)).toHaveCount(0);
  });

  for (const scheme of ['light', 'dark']) {
    test(`has no accessibility violations (${scheme})`, async ({ page }) => {
      if (scheme === 'dark') {
        await page.addInitScript(() =>
          document.addEventListener('DOMContentLoaded', () => {
            document.documentElement.dataset['ixColorSchema'] = 'dark';
          }),
        );
      }
      const axe = async () => {
        const result = await new AxeBuilder({ page })
          .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
          .analyze();
        return result.violations.map((v) => `${v.id}: ${v.help}`);
      };
      await open(page);
      // The open dialog hides the field in the top navigation from the check.
      expect(await axe()).toEqual([]);
      await search(page, 'payments');
      await expect(option(page, /2\.10\.0/)).toBeVisible();
      expect(await axe()).toEqual([]);
    });
  }
});
