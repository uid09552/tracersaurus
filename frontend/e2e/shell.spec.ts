import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { ACCESS_TOKEN, mockBackend, type Scenario } from './mock-backend';

const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);

async function open(page: Page, scenario: Scenario, path = '/') {
  const seen = await mockBackend(page, scenario);
  await page.goto(path);
  return seen;
}

async function axe(page: Page) {
  const result = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
    .analyze();
  return result.violations.map((v) => `${v.id}: ${v.help} (${v.nodes.length})`);
}

test.describe('sign-in and roles', () => {
  test('a user signs in with the code flow and sees the write controls', async ({ page }) => {
    const seen = await open(page, { roles: ['user'] });
    await expect(byId(page, 'new-project')).toBeVisible();
    await expect(byId(page, 'project-switcher')).toBeVisible();
    expect(
      await byId(page, 'profile-menu').evaluate(
        (el) => (el as unknown as { username: string }).username,
      ),
    ).toBe('Release Manager');
    expect(seen.meAuthorization.at(-1)).toBe(`Bearer ${ACCESS_TOKEN}`);
    await expect(byId(page, 'dev-banner')).toHaveCount(0);
  });

  test('a viewer signs in and sees no write controls', async ({ page }) => {
    await open(page, { roles: ['viewer'] });
    await expect(byId(page, 'project-switcher')).toBeVisible();
    await expect(byId(page, 'new-project')).toHaveCount(0);
  });

  test('returns to the page the user asked for after sign-in', async ({ page }) => {
    await open(page, { roles: ['user'] }, '/releases');
    await expect(page).toHaveURL(/\/releases$/);
    await expect(byId(page, 'page-title')).toHaveText('Releases');
  });

  test('a failed /me shows the error state with the trace ID and no controls', async ({ page }) => {
    await open(page, {
      roles: ['user'],
      meError: { status: 403, title: 'Forbidden', traceId: 'trace-e2e-1' },
    });
    await expect(byId(page, 'error-state')).toBeVisible();
    await expect(byId(page, 'error-trace-id')).toContainText('trace-e2e-1');
    await expect(byId(page, 'new-project')).toHaveCount(0);
  });
});

test.describe('dev mode', () => {
  test('shows the banner on every page and sends no token', async ({ page }) => {
    const seen = await open(page, { roles: ['user'], devMode: true });
    await expect(byId(page, 'dev-banner')).toContainText('Dev mode: authorization is disabled');
    await byId(page, 'nav-projects').click();
    await expect(byId(page, 'dev-banner')).toBeVisible();
    expect(seen.meAuthorization.every((h) => h === undefined)).toBe(true);
  });
});

test.describe('accessibility (axe, WCAG 2.2 AA)', () => {
  const cases: [string, Scenario][] = [
    ['user', { roles: ['user'] }],
    ['viewer', { roles: ['viewer'] }],
    ['dev mode', { roles: ['user'], devMode: true }],
    [
      'error state',
      { roles: ['user'], meError: { status: 500, title: 'Internal error', traceId: 't' } },
    ],
  ];
  for (const [name, scenario] of cases) {
    test(`the shell passes for ${name}`, async ({ page }) => {
      await open(page, scenario);
      await expect(page.locator('ix-content h1')).toBeVisible();
      await expect(page.locator('ix-application')).toBeVisible();
      expect(await axe(page)).toEqual([]);
    });
  }
});
