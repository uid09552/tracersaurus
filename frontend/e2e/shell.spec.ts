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
    await byId(page, 'nav-workspace').click();
    await byId(page, 'nav-projects').click();
    await expect(byId(page, 'dev-banner')).toBeVisible();
    expect(seen.meAuthorization.every((h) => h === undefined)).toBe(true);
  });
});

test.describe('navigation (REQ-NAV-001)', () => {
  test('groups related routes and navigates to a workspace view', async ({ page }) => {
    await open(page, { roles: ['user'] });

    const rootLabels = await byId(page, 'side-menu').evaluate((menu) =>
      Array.from(menu.children)
        .filter((item) => ['ix-menu-item', 'ix-menu-category'].includes(item.localName))
        .map((item) => (item as HTMLElement & { label: string }).label),
    );
    expect(rootLabels).toEqual(['Dashboard', 'Workspace', 'Release Management', 'Search']);

    const workspaceLabels = await byId(page, 'nav-workspace').evaluate((category) =>
      Array.from(category.children)
        .filter((item) => item.localName === 'ix-menu-item')
        .map((item) => (item as HTMLElement & { label: string }).label),
    );
    expect(workspaceLabels).toEqual(['Projects', 'Services']);

    await byId(page, 'nav-workspace').click();
    await byId(page, 'nav-services').click();
    await expect(page).toHaveURL(/\/services$/);
    await expect(byId(page, 'nav-services')).toHaveJSProperty('active', true);
    expect(
      await byId(page, 'nav-workspace').evaluate(
        (category) =>
          (
            category.shadowRoot?.querySelector('ix-menu-item') as
              (HTMLElement & { active: boolean }) | null
          )?.active ?? false,
      ),
    ).toBe(true);
  });

  test('marks Projects active on a project-specific route', async ({ page }) => {
    await open(page, { roles: ['user'] }, '/projects/00000000-0000-4000-8000-000000000001');
    await expect(byId(page, 'nav-projects')).toHaveJSProperty('active', true);
    expect(
      await byId(page, 'nav-workspace').evaluate(
        (category) =>
          (
            category.shadowRoot?.querySelector('ix-menu-item') as
              (HTMLElement & { active: boolean }) | null
          )?.active ?? false,
      ),
    ).toBe(true);
  });

  test('selected category icon remains visible against its background', async ({ page }) => {
    await open(page, { roles: ['user'] }, '/projects');
    await expect(byId(page, 'nav-projects')).toHaveJSProperty('active', true);

    await expect
      .poll(() =>
        byId(page, 'nav-workspace').evaluate((category) => {
          const trigger = category.shadowRoot?.querySelector('ix-menu-item');
          const tab = trigger?.shadowRoot?.querySelector('.tab');
          const icon = trigger?.shadowRoot?.querySelector('.tab-icon');
          if (!trigger?.classList.contains('active') || !tab || !icon) return 0;

          const luminance = (color: string) => {
            const channels = color.match(/\d+/g)?.slice(0, 3).map(Number);
            if (!channels || channels.length !== 3) throw new Error(`Invalid color: ${color}`);
            const [r, g, b] = channels.map((channel) => {
              const normalized = channel / 255;
              return normalized <= 0.04045
                ? normalized / 12.92
                : ((normalized + 0.055) / 1.055) ** 2.4;
            });
            return 0.2126 * r + 0.7152 * g + 0.0722 * b;
          };
          const foreground = luminance(getComputedStyle(icon).color);
          const background = luminance(getComputedStyle(tab).backgroundColor);
          return (
            (Math.max(foreground, background) + 0.05) / (Math.min(foreground, background) + 0.05)
          );
        }),
      )
      .toBeGreaterThanOrEqual(3);
  });

  test('navigates to Calendar from Release Management', async ({ page }) => {
    await open(page, { roles: ['user'] });
    await byId(page, 'nav-release-management').click();
    await byId(page, 'nav-calendar').click();
    await expect(page).toHaveURL(/\/calendar$/);
    await expect(byId(page, 'nav-calendar')).toHaveJSProperty('active', true);
  });

  test('opens a collapsed category with the keyboard and restores focus on Escape', async ({
    page,
  }) => {
    await open(page, { roles: ['user'] });
    const category = byId(page, 'nav-workspace');

    await category.evaluate((host) => {
      const trigger = host.shadowRoot?.querySelector('ix-menu-item');
      if (!trigger) throw new Error('Workspace category trigger was not rendered');
      trigger.focus();
    });
    await page.keyboard.press('Enter');
    await expect(byId(page, 'nav-projects')).toBeFocused();
    await page.keyboard.press('Escape');
    await expect
      .poll(() =>
        category.evaluate(
          (host) => host.shadowRoot?.querySelector('ix-menu-item')?.matches(':focus') ?? false,
        ),
      )
      .toBe(true);
  });

  test('grouped navigation passes axe when expanded and at compact width', async ({ page }) => {
    await open(page, { roles: ['user'] });
    await byId(page, 'nav-workspace').click();
    await byId(page, 'nav-release-management').click();
    expect(await axe(page)).toEqual([]);

    await page.setViewportSize({ width: 390, height: 844 });
    await page.getByRole('button', { name: 'More Menu' }).click();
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
      await expect(page.locator('ix-content h1')).toBeVisible();
      await expect(page.locator('ix-application')).toBeVisible();
      expect(await axe(page)).toEqual([]);
    });
  }
});
