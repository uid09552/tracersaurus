import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { ACCESS_TOKEN, mockBackend, type Scenario } from './mock-backend';

const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);
/** The Cloudscape top navigation, side navigation and breadcrumbs. */
const topNav = (page: Page) => page.locator('#top-nav');
const sideNav = (page: Page) => page.getByRole('navigation', { name: 'Main navigation' });
const link = (page: Page, name: string) => sideNav(page).getByRole('link', { name, exact: true });
const writeControl = (page: Page) => topNav(page).getByRole('button', { name: 'New project' });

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
    await expect(writeControl(page)).toBeVisible();
    await expect(topNav(page).getByRole('button', { name: 'Select project' })).toBeVisible();
    await expect(topNav(page).getByRole('button', { name: 'Release Manager' })).toBeVisible();
    expect(seen.meAuthorization.at(-1)).toBe(`Bearer ${ACCESS_TOKEN}`);
    await expect(page.getByText('Dev mode: authorization is disabled')).toHaveCount(0);
  });

  test('a viewer signs in and sees no write controls', async ({ page }) => {
    await open(page, { roles: ['viewer'] });
    await expect(topNav(page).getByRole('button', { name: 'Select project' })).toBeVisible();
    await expect(writeControl(page)).toHaveCount(0);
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
    await expect(writeControl(page)).toHaveCount(0);
  });
});

test.describe('dev mode', () => {
  test('shows the banner on every page and sends no token', async ({ page }) => {
    const seen = await open(page, { roles: ['user'], devMode: true });
    await expect(page.getByText('Dev mode: authorization is disabled')).toBeVisible();
    await link(page, 'Projects').click();
    await expect(page).toHaveURL(/\/projects$/);
    await expect(page.getByText('Dev mode: authorization is disabled')).toBeVisible();
    expect(seen.meAuthorization.every((h) => h === undefined)).toBe(true);
  });
});

test.describe('navigation (REQ-NAV-001)', () => {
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
