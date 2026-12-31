import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend } from './mock-backend';
import { LODASH, mockPackages, PROD_STAGE } from './mock-packages';
import { choose } from './select';

const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);

async function open(
  page: Page,
  path: string,
  archivedHidden = 0,
  role: 'viewer' | 'user' = 'viewer',
  conflict = false,
) {
  await mockBackend(page, { roles: [role] });
  const packages = await mockPackages(page, { archivedHidden, conflict });
  await page.goto(path);
  return packages;
}

async function addTagRow(page: Page) {
  const keys = byId(page, 'tag-key-input').locator('input');
  const add = page.getByRole('button', { name: 'Add tag' });
  await expect(add).toBeVisible();
  const before = await keys.count();
  await add.click();
  await expect(keys).toHaveCount(before + 1);
}

test.describe('package tags (REQ-PKG-004)', () => {
  test('a user adds a tag and saves it with the ETag of the package', async ({ page }) => {
    const packages = await open(page, `/search?package=${LODASH.id}`, 0, 'user');
    await addTagRow(page);
    await byId(page, 'tag-key-input').locator('input').last().fill('license-file');
    await byId(page, 'tag-value-input')
      .locator('input')
      .last()
      .fill('https://oss.example.com/LICENSE');
    await byId(page, 'save-tags').click();
    await expect(byId(page, 'detail-tags')).toContainText('license-file: https://oss.example.com');
    expect(packages.updates).toEqual([
      {
        ifMatch: '"1"',
        body: { tags: { source: 'github', 'license-file': 'https://oss.example.com/LICENSE' } },
      },
    ]);
  });

  test('a tag is removed', async ({ page }) => {
    const packages = await open(page, `/search?package=${LODASH.id}`, 0, 'user');
    await page.getByRole('button', { name: 'Remove tag source' }).click();
    await byId(page, 'save-tags').click();
    await expect(byId(page, 'detail-tags')).toHaveCount(0);
    expect(packages.updates.map((u) => u.body)).toEqual([{ tags: {} }]);
  });

  test('a viewer reads the tags and cannot change them', async ({ page }) => {
    await open(page, `/search?package=${LODASH.id}`);
    await expect(byId(page, 'detail-tags')).toContainText('source: github');
    await expect(byId(page, 'tag-key-input')).toHaveCount(0);
    await expect(page.getByRole('button', { name: /^Remove tag/ })).toHaveCount(0);
  });

  test('an invalid key is refused before anything is sent', async ({ page }) => {
    const packages = await open(page, `/search?package=${LODASH.id}`, 0, 'user');
    await byId(page, 'tag-key-input').locator('input').first().fill('Bad Key');
    await expect(page.getByText('lowercase letters')).toBeVisible();
    await expect(byId(page, 'save-tags')).toHaveAttribute('disabled', '');
    expect(packages.updates).toEqual([]);
  });

  test('a changed package (412) says so and keeps the edit', async ({ page }) => {
    await open(page, `/search?package=${LODASH.id}`, 0, 'user', true);
    await page.getByRole('button', { name: 'Remove tag source' }).click();
    await byId(page, 'save-tags').click();
    await expect(byId(page, 'error-tags')).toContainText('changed');
  });

  test('has no accessibility violations while editing', async ({ page }) => {
    await open(page, `/search?package=${LODASH.id}`, 0, 'user');
    await expect(byId(page, 'tag-key-input').first()).toBeVisible();
    const result = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
      .analyze();
    expect(
      result.violations.map((v) => v.id + v.nodes.map((n) => n.html.slice(0, 200)).join()),
    ).toEqual([]);
  });
});

test.describe('package search (REQ-PKG-005)', () => {
  test('which services contain a package: search, open, see the dependents and tags', async ({
    page,
  }) => {
    await open(page, '/search');
    await byId(page, 'search-q').locator('input').fill('lodash');
    await expect(byId(page, 'package-table').locator('tbody tr')).toHaveCount(2);
    await byId(page, 'package-link').first().click();
    await expect(byId(page, 'package-detail')).toContainText('lodash 4.17.21');
    await expect(byId(page, 'detail-licenses')).toContainText('MIT');
    await expect(byId(page, 'detail-tags')).toContainText('source: github');
    await expect(byId(page, 'dependent-service')).toHaveText(['orders', 'cart']);
    await expect(byId(page, 'dependent-version')).toHaveText(['3.4.0', '2.0.0']);
    await expect(page).toHaveURL(/package=/);
  });

  test('a package nobody contains says so', async ({ page }) => {
    await open(page, '/search?q=lodash');
    await byId(page, 'package-link').nth(1).click();
    await expect(byId(page, 'dependents-empty')).toBeVisible();
  });

  test('indirect dependents are asked for and show their path', async ({ page }) => {
    const packages = await open(page, `/search?q=lodash&package=${LODASH.id}`);
    await expect(byId(page, 'dependents-table').locator('tbody tr')).toHaveCount(2);
    await byId(page, 'transitive').locator('input').click();
    await expect(byId(page, 'dependents-table').locator('tbody tr')).toHaveCount(3);
    await expect(byId(page, 'dependents-table')).toContainText('checkout 1.0.0 → cart 2.0.0');
    expect(packages.transitive).toEqual([null, 'true']);
  });

  test('withdrawn versions that are left out are counted, never silent', async ({ page }) => {
    await open(page, `/search?package=${LODASH.id}`, 2);
    await expect(byId(page, 'archived-hidden')).toContainText('2 withdrawn versions');
  });

  test('a search without a match shows an empty state, a short one asks nothing', async ({
    page,
  }) => {
    await open(page, '/search');
    await byId(page, 'search-q').locator('input').fill('l');
    await expect(byId(page, 'package-table').locator('tbody tr')).toHaveCount(0);
    await byId(page, 'search-q').locator('input').fill('zzzz');
    await expect(byId(page, 'empty-state')).toBeVisible();
  });

  test('has no accessibility violations', async ({ page }) => {
    await open(page, `/search?q=lodash&package=${LODASH.id}`);
    await expect(byId(page, 'dependents-table').locator('tbody tr')).toHaveCount(2);
    const result = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
      .analyze();
    expect(
      result.violations.map((v) => v.id + v.nodes.map((n) => n.html.slice(0, 200)).join()),
    ).toEqual([]);
  });
});

test.describe('dependents on a past date (REQ-PKG-012)', () => {
  test('a date filters by project and stage, is kept in the URL and is explained', async ({
    page,
  }) => {
    const packages = await open(page, `/search?package=${LODASH.id}`);
    await expect(byId(page, 'as-of')).toHaveCount(0);
    await choose(page, 'filter-project', '00000000-0000-4000-8000-000000000001');
    await choose(page, 'filter-stage', PROD_STAGE);
    await byId(page, 'as-of').locator('input').fill('2027/01/03');
    await expect(page).toHaveURL(/asOf=2027-01-03/);
    await expect(byId(page, 'as-of-note')).toContainText(
      'prod at the end of 2027-01-03 (UTC), with today\u2019s dependencies',
    );
    await expect
      .poll(() => packages.filters.at(-1))
      .toEqual({ stageId: PROD_STAGE, asOf: '2027-01-03T23:59:59.999999Z' });

    await page.reload();
    await expect(byId(page, 'as-of-note')).toContainText('2027-01-03');
    await expect
      .poll(() => packages.filters.at(-1))
      .toEqual({ stageId: PROD_STAGE, asOf: '2027-01-03T23:59:59.999999Z' });
  });
});
