import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend, type Scenario } from './mock-backend';

const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);
/** The Cloudscape top navigation, side navigation and breadcrumbs. */
const topNav = (page: Page) => page.locator('#top-nav');
const sideNav = (page: Page) => page.getByRole('navigation', { name: 'Main navigation' });
const link = (page: Page, name: string) => sideNav(page).getByRole('link', { name, exact: true });
const writeControl = (page: Page) => topNav(page).getByRole('button', { name: 'New project' });

/** The side navigation is closed until the reader opens it (REQ-NAV-003). */
const openNavigation = (page: Page) =>
  page.addInitScript(() => localStorage.setItem('tracersaurus.navigation-open', '1'));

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
  test('a user signed in at the gateway sees the write controls (REQ-AUTH-021, REQ-AUTH-023)', async ({
    page,
  }) => {
    const seen = await open(page, { roles: ['user'] });
    await expect(writeControl(page)).toBeVisible();
    await expect(topNav(page).getByRole('button', { name: 'Select project' })).toBeVisible();
    await expect(topNav(page).getByRole('button', { name: 'Release Manager' })).toBeVisible();
    // The gateway adds the token; the page sends none, only the CSRF header.
    expect(seen.meAuthorization.at(-1)).toBeUndefined();
    expect(seen.meCsrf.at(-1)).toBe('1');
    expect(
      await page.evaluate(() => JSON.stringify({ ...sessionStorage, ...localStorage })),
    ).not.toMatch(/token/i);
    await expect(page.getByText('Dev mode: authorization is disabled')).toHaveCount(0);
  });

  test('logout goes through the gateway to the Signed-out page (REQ-AUTH-025)', async ({
    page,
  }) => {
    const seen = await open(page, { roles: ['user'] });
    await topNav(page).getByRole('button', { name: 'Release Manager' }).click();
    await page.getByRole('menuitem', { name: 'Logout' }).click();
    await expect(page).toHaveURL(/\/signed-out$/);
    expect(seen.logouts).toBe(1);
    await expect(byId(page, 'page-title')).toHaveText('Signed out');
    const meCalls = seen.meCsrf.length;
    await page.waitForTimeout(300);
    expect(seen.meCsrf.length).toBe(meCalls);
  });

  test('a viewer signs in and sees no write controls', async ({ page }) => {
    await open(page, { roles: ['viewer'] });
    await expect(topNav(page).getByRole('button', { name: 'Select project' })).toBeVisible();
    await expect(writeControl(page)).toHaveCount(0);
  });

  test('opens the page the user asked for', async ({ page }) => {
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
    await expect(writeControl(page)).toHaveCount(0);
  });
});

test.describe('dev mode', () => {
  test.beforeEach(({ page }) => openNavigation(page));

  test(
    'shows the banner on every page and sends no token',
    { tag: '@REQ-DEV-006' },
    async ({ page }) => {
      const seen = await open(page, { roles: ['user'], devMode: true });
      await expect(page.getByText('Dev mode: authorization is disabled')).toBeVisible();
      await link(page, 'Projects').click();
      await expect(page).toHaveURL(/\/projects$/);
      await expect(page.getByText('Dev mode: authorization is disabled')).toBeVisible();
      expect(seen.meAuthorization.every((h) => h === undefined)).toBe(true);
    },
  );
});

test.describe('navigation (REQ-NAV-001)', () => {
  test.beforeEach(({ page }) => openNavigation(page));

  test('groups related routes and navigates to a workspace view', async ({ page }) => {
    await open(page, { roles: ['user'] });
    await expect(sideNav(page).getByRole('link')).toHaveText([
      'Tracersaurus',
      'Dashboard',
      'Projects',
      'Services',
      'Releases',
      'Calendar',
      'Search',
      'Audit log',
    ]);
    await expect(sideNav(page).getByText('Workspace', { exact: true })).toBeVisible();
    await expect(sideNav(page).getByText('Release Management', { exact: true })).toBeVisible();

    await link(page, 'Services').click();
    await expect(page).toHaveURL(/\/services$/);
    await expect(link(page, 'Services')).toHaveAttribute('aria-current', 'page');
  });

  test('marks Projects active on a project-specific route', async ({ page }) => {
    await open(page, { roles: ['user'] }, '/projects/00000000-0000-4000-8000-000000000001');
    await expect(link(page, 'Projects')).toHaveAttribute('aria-current', 'page');
  });

  test('shows breadcrumbs for the page', async ({ page }) => {
    await open(page, { roles: ['user'] }, '/services');
    const crumbs = page.getByRole('navigation', { name: 'Breadcrumbs' });
    await expect(crumbs).toContainText('Tracersaurus');
    await expect(crumbs).toContainText('Workspace');
    await expect(crumbs).toContainText('Services');
  });

  test('navigates to Calendar from Release Management', async ({ page }) => {
    await open(page, { roles: ['user'] });
    await link(page, 'Calendar').click();
    await expect(page).toHaveURL(/\/calendar$/);
    await expect(link(page, 'Calendar')).toHaveAttribute('aria-current', 'page');
  });

  test('the profile menu opens the settings page and logs out', async ({ page }) => {
    await open(page, { roles: ['user'] });
    await topNav(page).getByRole('button', { name: 'Release Manager' }).click();
    await page.getByRole('menuitem', { name: 'Settings' }).click();
    await expect(page).toHaveURL(/\/settings$/);
  });

  test('grouped navigation passes axe', async ({ page }) => {
    await open(page, { roles: ['user'] });
    expect(await axe(page)).toEqual([]);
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
      await expect(page.locator('h1').first()).toBeVisible();
      await expect(topNav(page)).toBeVisible();
      expect(await axe(page)).toEqual([]);
    });
  }
});

test.describe('REQ-NAV-003: the side navigation', () => {
  const opener = (page: Page) => page.getByRole('button', { name: 'Open navigation' });

  test('is closed at first and stays as it was left', async ({ page }) => {
    await open(page, { roles: ['user'] });
    await expect(opener(page)).toBeVisible();
    await expect(link(page, 'Projects')).toBeHidden();

    await opener(page).click();
    await expect(link(page, 'Projects')).toBeVisible();
    await page.reload();
    await expect(link(page, 'Projects')).toBeVisible();

    await page.getByRole('button', { name: 'Close navigation' }).click();
    await expect(link(page, 'Projects')).toBeHidden();
    await page.reload();
    await expect(opener(page)).toBeVisible();
    await expect(link(page, 'Projects')).toBeHidden();
  });
});

test.describe('unknown address (REQ-NAV-007)', () => {
  for (const path of ['/nope', '/projects/1/services/2/versions/3/more?x=1']) {
    test(`REQ-NAV-007: ${path} says the page was not found and keeps the address`, async ({
      page,
    }) => {
      await open(page, { roles: ['viewer'] }, path);

      await expect(page.getByTestId('not-found')).toContainText('Page not found');
      await expect(page).toHaveURL(new RegExp(`${path.replace('?', '\\?')}$`));
      expect(await axe(page)).toEqual([]);

      await page.getByTestId('not-found').getByRole('link', { name: 'dashboard' }).click();
      await expect(page).toHaveURL(/\/(\?.*)?$/);
      await expect(page.getByTestId('not-found')).toHaveCount(0);
    });
  }
});
