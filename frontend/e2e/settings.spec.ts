import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend, type Scenario } from './mock-backend';
import { mockSettings, type Settings } from './mock-settings';
import { mockVersions } from './mock-versions';
import { choose } from './select';

const SHOP = '00000000-0000-4000-8000-000000000001';
const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);
const input = (page: Page, id: string) => page.locator(`[data-testid="${id}"] input`);

async function open(page: Page, scenario: Scenario, path: string): Promise<Settings> {
  await mockBackend(page, scenario);
  const settings = await mockSettings(page);
  await page.goto(path);
  return settings;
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

const stageNames = (page: Page) =>
  page.locator('[data-testid="stage-row"] [data-testid="stage-name"]');
const user: Scenario = { roles: ['user'], projects: [{ name: 'shop', labels: [] }] };

async function addTagRow(page: Page) {
  const keys = byId(page, 'tag-key-input').locator('input');
  const add = page.getByRole('button', { name: 'Add tag' });
  await expect(add).toBeVisible();
  const before = await keys.count();
  await add.click();
  await expect(keys).toHaveCount(before + 1);
}

test.describe('project settings: stages', () => {
  test('reorder with the buttons, then by dragging', async ({ page }) => {
    const s = await open(page, user, `/projects/${SHOP}`);
    await expect(stageNames(page)).toHaveText(['dev', 'qa', 'prod']);

    await page
      .locator('[data-testid="stage-row"]')
      .nth(2)
      .locator('[data-testid="move-up"]')
      .click();
    await expect(stageNames(page)).toHaveText(['dev', 'prod', 'qa']);
    await expect.poll(() => s.writes.at(-1)?.path).toContain('/stage-order');
    await expect(
      page.locator('[data-testid="stage-row"]').nth(0).locator('[data-testid="move-up"] button'),
    ).toBeDisabled();

    await page
      .locator('[data-testid="stage-row"]')
      .nth(0)
      .dragTo(page.locator('[data-testid="stage-row"]').nth(2));
    await expect(stageNames(page)).toHaveText(['prod', 'qa', 'dev']);
    await page.reload();
    await expect(stageNames(page)).toHaveText(['prod', 'qa', 'dev']);
  });

  test('move the release-of-record flag; the flagged stage cannot be archived', async ({
    page,
  }) => {
    await open(page, user, `/projects/${SHOP}`);
    const rows = page.locator('[data-testid="stage-row"]');
    await expect(rows.nth(2).locator('[data-testid="release-badge"]')).toBeVisible();
    await expect(rows.nth(2).locator('[data-testid="archive-stage"] button')).toBeDisabled();

    await rows.nth(1).locator('[data-testid="set-release"]').click();
    await expect(rows.nth(1).locator('[data-testid="release-badge"]')).toBeVisible();
    await expect(rows.nth(2).locator('[data-testid="release-badge"]')).toHaveCount(0);
    await expect(rows.nth(2).locator('[data-testid="archive-stage"] button')).toBeEnabled();
  });

  test('add, rename and archive a stage', async ({ page }) => {
    await open(page, user, `/projects/${SHOP}`);
    await byId(page, 'add-stage').click();
    await input(page, 'stage-name-input').fill('canary');
    await byId(page, 'save-stage').click();
    await closed(page, 'stage-dialog');
    await expect(stageNames(page)).toHaveText(['dev', 'qa', 'prod', 'canary']);

    await byId(page, 'add-stage').click();
    await input(page, 'stage-name-input').fill('QA');
    await byId(page, 'save-stage').click();
    await expect(byId(page, 'error-name')).toContainText('already exists');
    // The rejected field gets the focus back, so Escape still reaches the dialog.
    await expect(input(page, 'stage-name-input')).toBeFocused();
    await page.keyboard.press('Escape');
    await closed(page, 'stage-dialog');

    await page
      .locator('[data-testid="stage-row"]')
      .nth(3)
      .locator('[data-testid="rename-stage"]')
      .click();
    // The dialog shows the current name before it is replaced.
    await expect(input(page, 'stage-name-input')).toHaveValue('canary');
    await input(page, 'stage-name-input').fill('preview');
    await byId(page, 'save-stage').click();
    await closed(page, 'stage-dialog');
    await expect(stageNames(page)).toHaveText(['dev', 'qa', 'prod', 'preview']);

    await page
      .locator('[data-testid="stage-row"]')
      .nth(3)
      .locator('[data-testid="archive-stage"]')
      .click();
    await byId(page, 'confirm-ok').click();
    await expect(stageNames(page)).toHaveText(['dev', 'qa', 'prod']);
  });

  test('a viewer sees the stages and no controls', async ({ page }) => {
    await open(
      page,
      { roles: ['viewer'], projects: [{ name: 'shop', labels: [] }] },
      `/projects/${SHOP}`,
    );
    await expect(stageNames(page)).toHaveText(['dev', 'qa', 'prod']);
    for (const control of [
      'add-stage',
      'move-up',
      'rename-stage',
      'set-release',
      'archive-stage',
      'create-service',
    ]) {
      await expect(byId(page, control)).toHaveCount(0);
    }
  });

  test('axe finds nothing', async ({ page }) => {
    await open(page, user, `/projects/${SHOP}`);
    await expect(stageNames(page)).toHaveCount(3);
    expect(await axe(page)).toEqual([]);
  });
});

test.describe('project settings: services', () => {
  async function create(page: Page, name: string, purl = '') {
    await byId(page, 'create-service').click();
    await input(page, 'service-name').fill(name);
    if (purl) await input(page, 'service-purl').fill(purl);
    await byId(page, 'save-service').click();
  }

  test('create a service, see the server rules, open it', async ({ page }) => {
    await open(page, user, `/projects/${SHOP}`);
    await expect(byId(page, 'services-empty')).toBeVisible();
    await create(page, 'orders', 'pkg:generic/acme/orders@1');
    await expect(byId(page, 'error-purl')).toContainText('must not carry a version');
    await input(page, 'service-purl').fill('pkg:generic/acme/orders');
    await byId(page, 'save-service').click();
    await closed(page, 'service-dialog');
    await expect(page.locator('[data-testid="service-row"]')).toHaveCount(1);

    await create(page, 'orders');
    await expect(byId(page, 'error-name')).toContainText('already exists');
    // The rejected field gets the focus back, so Escape still reaches the dialog.
    await expect(input(page, 'service-name')).toBeFocused();
    await page.keyboard.press('Escape');
    await closed(page, 'service-dialog');

    await byId(page, 'open-service').click();
    await expect(byId(page, 'service-title')).toHaveText('orders');
  });
});

test.describe('service detail: tags and stage rules', () => {
  for (const viewport of [
    { width: 1280, height: 720 },
    { width: 390, height: 844 },
  ]) {
    test(`service details fit the page at ${viewport.width}px`, async ({ page }) => {
      await page.setViewportSize(viewport);
      await mockBackend(page, user);
      await mockVersions(page);
      const state = await mockSettings(page);
      const id = '00000000-0000-4000-8000-000000002001';
      state.services.push({
        id,
        projectId: SHOP,
        name: 'payments',
        tags: { team: 'checkout'.repeat(20) },
        archived: false,
        version: 1,
      });
      await page.goto(`/projects/${SHOP}/services/${id}?tab=settings`);
      await expect(byId(page, 'service-title')).toHaveText('payments');
      await expect(byId(page, 'detail-purl')).toBeVisible();
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
        viewport.width,
      );
    });
  }

  async function seeded(page: Page): Promise<Settings> {
    const s = await open(page, user, `/projects/${SHOP}`);
    for (const name of ['orders', 'cart']) {
      await byId(page, 'create-service').click();
      await input(page, 'service-name').fill(name);
      await byId(page, 'save-service').click();
      await closed(page, 'service-dialog');
    }
    s.services.find((x) => x.name === 'cart')!.tags = { team: 'checkout', tier: '1' };
    await page.reload();
    await page
      .locator('[data-testid="service-row"]')
      .filter({ hasText: 'orders' })
      .locator('[data-testid="open-service"]')
      .click();
    await expect(byId(page, 'service-title')).toHaveText('orders');
    await byId(page, 'tab-settings').click();
    return s;
  }

  test('set, change and remove the version rule (REQ-SVC-008)', async ({ page }) => {
    const s = await seeded(page);
    const rule = byId(page, 'detail-version-rule');
    const pattern = input(page, 'detail-version-pattern');
    const save = byId(page, 'save-service-details');
    const sent = () => s.writes.filter((w) => w.method === 'PATCH').at(-1)?.body;
    await expect(pattern).toHaveCount(0);

    await choose(page, 'detail-version-rule', 'regex');
    await pattern.fill('(');
    await save.click();
    await expect(byId(page, 'error-version-rule')).toContainText('regular expression');
    await pattern.fill('v[0-9]+');
    await save.click();
    await expect.poll(sent).toMatchObject({
      versionRule: { format: 'regex', pattern: 'v[0-9]+' },
    });
    await expect(byId(page, 'error-version-rule')).toHaveCount(0);
    await page.reload();
    await expect(pattern).toHaveValue('v[0-9]+');
    expect(await axe(page)).toEqual([]);

    await choose(page, 'detail-version-rule', 'semver');
    await expect(pattern).toHaveCount(0);
    await save.click();
    await expect.poll(sent).toMatchObject({ versionRule: { format: 'semver' } });

    await choose(page, 'detail-version-rule', 'none');
    await save.click();
    await expect.poll(sent).toMatchObject({ versionRule: { format: 'none' } });
    await page.reload();
    await expect(rule.getByRole('button').first()).toContainText('Any version');
  });

  test('add tags with key suggestions, remove one, and it persists', async ({ page }) => {
    const s = await seeded(page);
    await addTagRow(page);
    const keys = byId(page, 'tag-key-input').locator('input');
    await keys.last().fill('te');
    await expect(page.getByRole('option', { name: 'team' })).toBeVisible();
    await page.getByRole('option', { name: 'team' }).click();
    await byId(page, 'tag-value-input').locator('input').last().fill('checkout');
    await addTagRow(page);
    await keys.last().fill('Bad Key');
    await byId(page, 'tag-value-input').locator('input').last().fill('x');
    await expect(page.getByText('lowercase letters')).toBeVisible();
    await expect(byId(page, 'save-tags')).toHaveAttribute('disabled', '');
    await keys.last().fill('tier');
    await byId(page, 'tag-value-input').locator('input').last().fill('2');
    await expect(keys).toHaveCount(2);
    await page.getByRole('button', { name: 'Remove tag tier' }).click();
    await byId(page, 'save-tags').click();
    await expect(byId(page, 'saved-tags')).toBeVisible();
    expect(s.services.find((x) => x.name === 'orders')?.tags).toEqual({ team: 'checkout' });
    await page.reload();
    await expect(byId(page, 'tag-key-input')).toHaveCount(1);
  });

  test('set a mandatory stage and keep it after a reload', async ({ page }) => {
    const s = await seeded(page);
    await expect(page.locator('[data-testid="rule-row"]')).toHaveCount(3);
    await byId(page, 'rule-mandatory-prod').click();
    await byId(page, 'save-rules').click();
    await expect(byId(page, 'saved-rules')).toBeVisible();
    const stored = [...s.rules.values()][0];
    expect([...stored.items.entries()].filter(([, r]) => r === 'mandatory')).toHaveLength(1);
    await page.reload();
    await expect(page.locator('[data-testid="rule-mandatory-prod"] input')).toBeChecked();
    await byId(page, 'rule-mandatory-prod').click();
    await byId(page, 'save-rules').click();
    await expect(byId(page, 'saved-rules')).toBeVisible();
    await page.reload();
    await expect(page.locator('[data-testid="rule-mandatory-prod"] input')).not.toBeChecked();
  });

  test('a viewer reads tags and rules and cannot change them', async ({ page }) => {
    const s = await seeded(page);
    const id = s.services.find((x) => x.name === 'orders')!.id;
    await page.goto('about:blank');
    await mockBackend(page, { roles: ['viewer'], projects: [{ name: 'shop', labels: [] }] });
    // keep the same in-memory data: the settings mock is registered again on the old state
    await mockSettings(page).then((fresh) => fresh.services.push(...s.services));
    await page.goto(`/projects/${SHOP}/services/${id}?tab=settings`);
    await expect(byId(page, 'service-title')).toHaveText('orders');
    for (const control of ['save-tags', 'save-rules', 'save-service-details']) {
      await expect(byId(page, control)).toHaveCount(0);
    }
  });

  test('axe finds nothing', async ({ page }) => {
    await seeded(page);
    await expect(page.locator('[data-testid="rule-row"]')).toHaveCount(3);
    expect(await axe(page)).toEqual([]);
  });
});
