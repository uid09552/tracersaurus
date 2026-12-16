import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend } from './mock-backend';
import { LODASH, mockPackages } from './mock-packages';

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

test.describe('package tags (REQ-PKG-004)', () => {
  test('a user adds a tag and saves it with the ETag of the package', async ({ page }) => {
    const packages = await open(page, `/search?package=${LODASH.id}`, 0, 'user');
    await byId(page, 'tag-key-input').locator('input').fill('license-file');
    await byId(page, 'tag-value-input').locator('input').fill('https://oss.example.com/LICENSE');
    await byId(page, 'add-tag').click();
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
    await byId(page, 'remove-tag').click();
    await byId(page, 'save-tags').click();
    await expect(byId(page, 'detail-tags')).toHaveCount(0);
    expect(packages.updates.map((u) => u.body)).toEqual([{ tags: {} }]);
  });

  test('a viewer reads the tags and cannot change them', async ({ page }) => {
    await open(page, `/search?package=${LODASH.id}`);
    await expect(byId(page, 'detail-tags')).toContainText('source: github');
    await expect(byId(page, 'tag-key-input')).toHaveCount(0);
    await expect(byId(page, 'remove-tag')).toHaveCount(0);
  });

  test('an invalid key is refused before anything is sent', async ({ page }) => {
    const packages = await open(page, `/search?package=${LODASH.id}`, 0, 'user');
    await byId(page, 'tag-key-input').locator('input').fill('Bad Key');
    await byId(page, 'add-tag').click();
    await expect(byId(page, 'error-tag')).toContainText('lowercase');
    expect(packages.updates).toEqual([]);
  });

  test('a changed package (412) says so and keeps the edit', async ({ page }) => {
    await open(page, `/search?package=${LODASH.id}`, 0, 'user', true);
    await byId(page, 'remove-tag').click();
    await byId(page, 'save-tags').click();
    await expect(byId(page, 'error-tags')).toContainText('changed');
  });

  test('has no accessibility violations while editing', async ({ page }) => {
    await open(page, `/search?package=${LODASH.id}`, 0, 'user');
    await expect(byId(page, 'tag-key-input')).toBeVisible();
    const result = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
      .analyze();
    expect(result.violations.map((v) => `${v.id}: ${v.help}`)).toEqual([]);
  });
});

test.describe('package search (REQ-PKG-005)', () => {
  test('which services contain a package: search, open, see the dependents and tags', async ({
    page,
  }) => {
    await open(page, '/search');
    await byId(page, 'search-q').locator('input').fill('lodash');
    await expect(byId(page, 'package-row')).toHaveCount(2);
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
    await expect(byId(page, 'dependent-row')).toHaveCount(2);
    await byId(page, 'transitive').locator('input').check();
    await expect(byId(page, 'dependent-row')).toHaveCount(3);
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
    await expect(byId(page, 'package-row')).toHaveCount(0);
    await byId(page, 'search-q').locator('input').fill('zzzz');
    await expect(byId(page, 'empty-state')).toBeVisible();
  });

  test('has no accessibility violations', async ({ page }) => {
    await open(page, `/search?q=lodash&package=${LODASH.id}`);
    await expect(byId(page, 'dependent-row')).toHaveCount(2);
    const result = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
      .analyze();
    expect(result.violations.map((v) => `${v.id}: ${v.help}`)).toEqual([]);
  });
});
