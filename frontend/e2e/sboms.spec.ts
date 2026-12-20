import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend, type Scenario } from './mock-backend';
import { mockSboms } from './mock-sboms';
import { PROJECT, V240, mockVersions } from './mock-versions';

const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);
const FIXTURE = {
  name: 'cyclonedx-1.6-orders.json',
  mimeType: 'application/json',
  buffer: Buffer.from('{"bomFormat":"CycloneDX","specVersion":"1.6","components":[]}'),
};

async function open(page: Page, scenario: Scenario, options: Parameters<typeof mockSboms>[1] = {}) {
  await mockBackend(page, scenario);
  await mockVersions(page);
  const sboms = await mockSboms(page, options);
  await page.goto(`/projects/${PROJECT}/versions/${V240}`);
  return sboms;
}

test.describe('SBOM upload (REQ-SBOM-008)', () => {
  test('uploads a file, shows the progress and the summary, and lists the revision with a download link', async ({
    page,
  }) => {
    const sboms = await open(page, { roles: ['user'] }, { existing: true });
    await expect(byId(page, 'sbom-table').locator('tbody tr')).toHaveCount(1);
    await byId(page, 'sbom-file').setInputFiles(FIXTURE);
    await expect(byId(page, 'upload-summary')).toHaveText('parsed, 3 components', {
      timeout: 10_000,
    });
    await expect(byId(page, 'sbom-table').locator('tbody tr')).toHaveCount(2);
    await expect(byId(page, 'sbom-status').first()).toHaveText('parsed');
    await expect(byId(page, 'sbom-components').first()).toHaveText('3');
    expect(sboms.uploads).toHaveLength(1);
    expect(sboms.uploads[0].contentType).toBe('application/vnd.cyclonedx+json');
    const download = page.waitForEvent('download');
    await byId(page, 'sbom-download').first().click();
    expect((await download).suggestedFilename()).toMatch(/^sbom-.*\.json$/);
  });

  test('a rejected file shows the problem, never a summary', async ({ page }) => {
    await open(page, { roles: ['user'] }, { rejectUpload: true });
    await byId(page, 'sbom-file').setInputFiles(FIXTURE);
    await expect(byId(page, 'upload-error')).toContainText('the file is empty');
    await expect(byId(page, 'upload-summary')).toHaveCount(0);
  });

  test('a file that cannot be parsed shows why', async ({ page }) => {
    await open(page, { roles: ['user'] }, { failParse: true });
    await byId(page, 'sbom-file').setInputFiles(FIXTURE);
    await expect(byId(page, 'upload-error')).toContainText('component 3 has no name', {
      timeout: 10_000,
    });
  });

  test('a viewer sees the revisions but has no upload control', async ({ page }) => {
    await open(page, { roles: ['viewer'] }, { existing: true });
    await expect(byId(page, 'sbom-table').locator('tbody tr')).toHaveCount(1);
    await expect(byId(page, 'sbom-file')).toHaveCount(0);
  });

  test('has no accessibility violations', async ({ page }) => {
    await open(page, { roles: ['user'] }, { existing: true });
    await expect(byId(page, 'sbom-table').locator('tbody tr')).toHaveCount(1);
    const result = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
      .analyze();
    expect(result.violations.map((v) => `${v.id}: ${v.help}`)).toEqual([]);
  });
});
