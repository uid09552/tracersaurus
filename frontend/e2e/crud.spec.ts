import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend, type Scenario } from './mock-backend';
import { mockSettings } from './mock-settings';
import { PROJECT, SERVICE, V220, V230, V240, mockVersions } from './mock-versions';

/** Create, edit and delete buttons for stages, services, versions and components. */

const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);
const input = (page: Page, id: string) => page.locator(`[data-testid="${id}"] input`);
const user: Scenario = { roles: ['user'], projects: [{ name: 'shop', labels: [] }] };
const viewer: Scenario = { roles: ['viewer'], projects: [{ name: 'shop', labels: [] }] };

async function closed(page: Page, dialog: string) {
  await expect(byId(page, dialog)).toBeHidden();
  await page.waitForFunction(
    () =>
      !Array.from(document.querySelectorAll('ix-modal')).some(
        (m) => m.shadowRoot?.querySelector('dialog')?.open,
      ),
  );
}

async function axe(page: Page) {
  const result = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
    .analyze();
  return result.violations.map((v) => `${v.id}: ${v.help} (${v.nodes.length})`);
}

const svcRows = (page: Page) => byId(page, 'services-table').locator('tbody tr');

const verRows = (page: Page) => byId(page, 'versions-table').locator('tbody tr');

test.describe('stages (REQ-STAGE-008)', () => {
  const names = (page: Page) =>
    page.locator('[data-testid="stage-row"] [data-testid="stage-name"]');

  test('delete asks first and can be cancelled', async ({ page }) => {
    await mockBackend(page, user);
    const s = await mockSettings(page);
    await page.goto(`/projects/${PROJECT}`);
    const remove = page.locator('[data-testid="stage-row"]').nth(1).getByText('Delete');
    await remove.click();
    await expect(byId(page, 'confirm-dialog')).toContainText('qa');
    await byId(page, 'confirm-cancel').click();
    await closed(page, 'confirm-dialog');
    expect(s.writes).toEqual([]);
    await remove.click();
    await byId(page, 'confirm-ok').click();
    await expect(names(page)).toHaveText(['dev', 'prod']);
  });
});

test.describe('services (REQ-SVC-007)', () => {
  async function withService(page: Page, scenario: Scenario) {
    await mockBackend(page, scenario);
    const settings = await mockSettings(page);
    settings.services.push({
      id: SERVICE,
      projectId: PROJECT,
      name: 'payments',
      tags: {},
      archived: false,
      version: 1,
    });
    return settings;
  }

  test('the service page lists its versions on the left, without another click', async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1600, height: 1000 });
    await mockBackend(page, user);
    await mockVersions(page);
    const settings = await mockSettings(page);
    settings.services.push({
      id: SERVICE,
      projectId: PROJECT,
      name: 'payments',
      tags: {},
      archived: false,
      version: 1,
    });
    await page.goto(`/projects/${PROJECT}/services/${SERVICE}`);
    const rows = verRows(page);
    await expect(rows).toHaveCount(2);
    await expect(byId(page, 'new-version')).toBeVisible();
    await expect(rows.first().locator('[data-testid="edit-version"] button')).toBeVisible();
    await expect(rows.first().locator('[data-testid="delete-version"] button')).toBeVisible();
    const versions = (await byId(page, 'versions-table').boundingBox())!;
    const details = (await byId(page, 'detail-purl').boundingBox())!;
    expect(versions.x).toBeLessThan(details.x);
    expect(await axe(page)).toEqual([]);
  });

  test('project settings: edit and delete on each service', async ({ page }) => {
    const s = await withService(page, user);
    await page.goto(`/projects/${PROJECT}`);
    const row = byId(page, 'service-row');
    await expect(row.locator('[data-testid="open-service"]')).toHaveText('Edit');
    await row.locator('[data-testid="delete-service"]').click();
    await byId(page, 'confirm-ok').click();
    await expect.poll(() => s.services[0].archived).toBe(true);
  });

  test('services page: create a service in a project', async ({ page }) => {
    const s = await withService(page, user);
    await page.goto('/services');
    await byId(page, 'new-service').click();
    await input(page, 'new-service-name').fill('invoices');
    await byId(page, 'save-new-service').click();
    await closed(page, 'new-service-dialog');
    await expect(svcRows(page).filter({ hasText: 'invoices' })).toHaveCount(1);
    expect(s.services.map((x) => x.name)).toContain('invoices');
  });

  test('services page: the server reason is shown when a name is taken', async ({ page }) => {
    await withService(page, user);
    await page.goto('/services');
    await byId(page, 'new-service').click();
    await input(page, 'new-service-name').fill('payments');
    await byId(page, 'save-new-service').click();
    await expect(byId(page, 'new-service-error')).toContainText('already exists');
  });

  test('services page: delete a row, and undo it', async ({ page }) => {
    const s = await withService(page, user);
    await page.goto('/services');
    await svcRows(page)
      .getByRole('button', { name: /^Delete/ })
      .click();
    await byId(page, 'confirm-ok').click();
    await expect.poll(() => s.services[0].archived).toBe(true);
    await expect(svcRows(page)).toHaveCount(0);
    await closed(page, 'confirm-dialog');
    await byId(page, 'undo-delete').click();
    await expect.poll(() => s.services[0].archived).toBe(false);
    await expect(svcRows(page)).toHaveCount(1);
  });

  test('a viewer gets none of it', async ({ page }) => {
    await withService(page, viewer);
    await page.goto('/services');
    await expect(svcRows(page)).toHaveCount(1);
    await expect(byId(page, 'new-service')).toHaveCount(0);
    await expect(page.getByRole('button', { name: /^(Delete|Edit) / })).toHaveCount(0);
  });
});

test.describe('versions (REQ-VER-008)', () => {
  const list = `/projects/${PROJECT}/services/${SERVICE}/versions`;

  async function open(page: Page, scenario: Scenario = user) {
    await mockBackend(page, scenario);
    const state = await mockVersions(page);
    const puts: string[] = [];
    await page.route(new RegExp(`/api/v1/services/${SERVICE}/versions/[^/?]+$`), async (route) => {
      if (route.request().method() !== 'PUT') return route.fallback();
      const name = decodeURIComponent(new URL(route.request().url()).pathname.split('/').pop()!);
      puts.push(name);
      expect(route.request().postDataJSON()).toEqual({});
      const found = state.versions.find((v) => v.version === name);
      if (found?.archived)
        return route.fulfill({ status: 409, json: { title: 'Conflict', status: 409 } });
      if (!found)
        state.versions.unshift({ id: V240, version: name, tags: {}, archived: false, etag: 1 });
      return route.fulfill({
        status: found ? 200 : 201,
        json: { id: found?.id ?? V240, version: name },
      });
    });
    await page.goto(list);
    return { state, puts };
  }

  async function create(page: Page, version: string) {
    await byId(page, 'new-version').click();
    await input(page, 'new-version-name').fill(version);
    await byId(page, 'save-new-version').click();
  }

  test('create opens the new version', async ({ page }) => {
    const { puts } = await open(page);
    await create(page, '3.0.0');
    await expect(page).toHaveURL(new RegExp(`/versions/${V240}$`));
    expect(puts).toEqual(['3.0.0']);
  });

  test('a version that exists is reported, not opened or changed', async ({ page }) => {
    await open(page);
    await create(page, '2.3.0');
    await expect(byId(page, 'new-version-error')).toContainText('2.3.0 already exists');
    await expect(page).toHaveURL(new RegExp(`${list}$`));
  });

  test('a deleted version with that number is reported', async ({ page }) => {
    await open(page);
    await create(page, '2.2.0');
    await expect(byId(page, 'new-version-error')).toContainText('was deleted');
  });

  test('edit opens the version, delete asks first', async ({ page }) => {
    const { state } = await open(page);
    const row = verRows(page).filter({ hasText: '2.3.0' });
    await row.locator('[data-testid="delete-version"] button').click();
    await byId(page, 'confirm-ok').click();
    await expect.poll(() => state.versions.find((v) => v.id === V230)?.archived).toBe(true);
    await closed(page, 'confirm-dialog');
    await verRows(page)
      .filter({ hasText: '2.4.0' })
      .locator('[data-testid="edit-version"] button')
      .click();
    await expect(page).toHaveURL(new RegExp(`/versions/${V240}$`));
  });

  test('a deleted version can be restored', async ({ page }) => {
    const { state } = await open(page);
    await byId(page, 'include-archived').click();
    await verRows(page)
      .filter({ hasText: '2.2.0' })
      .locator('[data-testid="restore-version"] button')
      .click();
    await expect.poll(() => state.versions.find((v) => v.id === V220)?.archived).toBe(false);
  });

  test('a viewer gets none of it', async ({ page }) => {
    await open(page, viewer);
    await expect(verRows(page)).not.toHaveCount(0);
    await expect(byId(page, 'new-version')).toHaveCount(0);
    await expect(page.getByRole('button', { name: /^(Delete|Edit) / })).toHaveCount(0);
  });
});

test.describe('components (REQ-DEP-009)', () => {
  const audit = {
    createdAt: '2026-01-01T00:00:00Z',
    createdBy: { kind: 'user', id: 'user-1', displayName: 'Release Manager' },
  };
  const pkg = (n: number, name: string, source: 'manual' | 'sbom') => ({
    id: `00000000-0000-4000-8000-00000000900${n}`,
    serviceVersionId: V240,
    source,
    audit,
    target: {
      kind: 'package',
      packageId: `00000000-0000-4000-8000-00000000910${n}`,
      key: `pkg:npm/${name}@1.0.0`,
      purlMissing: false,
      name,
      version: '1.0.0',
    },
  });

  async function open(page: Page, scenario: Scenario = user) {
    await mockBackend(page, scenario);
    await mockVersions(page);
    let items = [pkg(1, 'left-pad', 'manual'), pkg(2, 'react', 'sbom')];
    const added: unknown[] = [];
    await page.route(
      new RegExp(`/api/v1/service-versions/${V240}/dependencies(/[^?]+)?(\\?.*)?$`),
      (route) => {
        const request = route.request();
        if (request.method() === 'POST') {
          added.push(request.postDataJSON());
          items = [...items, pkg(3, 'axios', 'manual')];
          return route.fulfill({ status: 201, json: items[2] });
        }
        if (request.method() === 'DELETE') {
          items = items.filter((d) => !request.url().endsWith(d.id));
          return route.fulfill({ status: 204 });
        }
        return route.fulfill({ json: { items } });
      },
    );
    await page.goto(`/projects/${PROJECT}/versions/${V240}`);
    return { added };
  }

  const rows = (page: Page) => byId(page, 'components-table').locator('tbody tr');

  test('only components added by hand can be deleted', async ({ page }) => {
    await open(page);
    await expect(rows(page)).toHaveCount(2);
    await expect(rows(page).filter({ hasText: 'react' })).toContainText('From SBOM');
    await expect(
      rows(page).filter({ hasText: 'react' }).locator('[data-testid="delete-component"] button'),
    ).toHaveCount(0);
    await rows(page)
      .filter({ hasText: 'left-pad' })
      .locator('[data-testid="delete-component"] button')
      .click();
    await byId(page, 'confirm-ok').click();
    await expect(rows(page)).toHaveCount(1);
  });

  test('add a package by its package URL', async ({ page }) => {
    const { added } = await open(page);
    await byId(page, 'add-component').click();
    await input(page, 'component-purl').fill('pkg:npm/axios@1.0.0');
    await byId(page, 'save-component').click();
    await expect(rows(page)).toHaveCount(3);
    expect(added).toEqual([{ target: { kind: 'package', purl: 'pkg:npm/axios@1.0.0' } }]);
  });

  test('a viewer sees the components and no controls', async ({ page }) => {
    await open(page, viewer);
    await expect(rows(page)).toHaveCount(2);
    await expect(byId(page, 'add-component')).toHaveCount(0);
    await expect(byId(page, 'delete-component')).toHaveCount(0);
  });

  test('has no accessibility violations', async ({ page }) => {
    await open(page);
    await expect(rows(page)).toHaveCount(2);
    expect(await axe(page)).toEqual([]);
  });
});
