import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockBackend, type Scenario } from './mock-backend';
import {
  PROJECT,
  SERVICE,
  STAGES,
  V220,
  V230,
  V240,
  mockVersions,
  type Versions,
} from './mock-versions';

const byId = (page: Page, id: string) => page.locator(`[data-testid="${id}"]`);
const input = (page: Page, id: string) => page.locator(`[data-testid="${id}"] input`);
const textarea = (page: Page, id: string) => page.locator(`[data-testid="${id}"] textarea`);

async function open(page: Page, scenario: Scenario, path: string): Promise<Versions> {
  await mockBackend(page, scenario);
  const versions = await mockVersions(page);
  await page.goto(path);
  return versions;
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
  await page.waitForFunction(
    () =>
      !Array.from(document.querySelectorAll('ix-modal')).some(
        (m) => m.shadowRoot?.querySelector('dialog')?.open,
      ),
  );
}

const user: Scenario = { roles: ['user'] };
const viewer: Scenario = { roles: ['viewer'] };
const list = `/projects/${PROJECT}/services/${SERVICE}/versions`;
const detail = (id: string) => `/projects/${PROJECT}/versions/${id}`;
const card = (page: Page, stage: string) =>
  page
    .locator('[data-testid="stage-card"]')
    .filter({ has: page.locator(`text="${stage}"`) })
    .first();

test.describe('version list', () => {
  test('shows versions with their stage status and hides withdrawn ones', async ({ page }) => {
    await open(page, user, list);
    await expect(byId(page, 'versions-title')).toHaveText('payments versions');
    await expect(byId(page, 'version-link')).toHaveText(['2.4.0', '2.3.0']);
    await expect(byId(page, 'version-stages').first()).toContainText('dev: Released');
    await expect(byId(page, 'version-stages').first()).toContainText('qa: Planned');
    await byId(page, 'include-archived').click();
    await expect(byId(page, 'version-link')).toHaveText(['2.4.0', '2.3.0', '2.2.0']);
    await expect(byId(page, 'version-status').last()).toHaveText('Withdrawn');
  });

  test('a version links to its page', async ({ page }) => {
    await open(page, user, list);
    await byId(page, 'version-link').first().click();
    await expect(byId(page, 'version-title')).toHaveText('payments 2.4.0');
  });
});

test.describe('version detail', () => {
  test('release notes are rendered without running anything from them', async ({ page }) => {
    await open(page, user, detail(V240));
    const notes = byId(page, 'notes');
    await expect(notes.locator('h3')).toHaveText('2.4.0');
    await expect(notes.locator('strong')).toHaveText('payouts');
    await expect(notes.locator('script, img, iframe')).toHaveCount(0);
    await expect(notes).toContainText('<script>');
    await expect(notes.locator('a[href^="javascript"]')).toHaveCount(0);
    expect(
      await page.evaluate(() => (window as unknown as { __xss?: number }).__xss),
    ).toBeUndefined();
  });

  test('edit the notes with a preview, then save with the ETag', async ({ page }) => {
    const v = await open(page, user, detail(V230));
    await byId(page, 'edit-notes').click();
    await textarea(page, 'notes-input').fill('## Changed\n\n<script>1</script>\n\n* one');
    await byId(page, 'toggle-preview').click();
    const preview = byId(page, 'notes-preview');
    await expect(preview.locator('h3')).toHaveText('Changed');
    await expect(preview.locator('script')).toHaveCount(0);
    await byId(page, 'save-notes').click();
    await expect(byId(page, 'notes').locator('h3')).toHaveText('Changed');
    expect(v.writes.at(-1)).toEqual({
      method: 'PATCH',
      path: `/api/v1/service-versions/${V230}`,
      body: { releaseNotes: '## Changed\n\n<script>1</script>\n\n* one' },
    });
  });

  test('add a tag and save', async ({ page }) => {
    const v = await open(page, user, detail(V240));
    await expect(byId(page, 'save-tags')).toHaveAttribute('disabled', '');
    await input(page, 'tag-key-input').fill('Bad Key');
    await byId(page, 'add-tag').click();
    await expect(byId(page, 'error-tag')).toBeVisible();
    await input(page, 'tag-key-input').fill('pipeline');
    await input(page, 'tag-value-input').fill('run-12');
    await byId(page, 'add-tag').click();
    await byId(page, 'save-tags').click();
    await expect(byId(page, 'tag-row')).toHaveCount(2);
    expect(v.writes.at(-1)?.body).toEqual({ tags: { commit: '4f2a9c1', pipeline: 'run-12' } });
  });

  test('withdraw asks first; a withdrawn version takes no events; restore brings it back', async ({
    page,
  }) => {
    const v = await open(page, user, detail(V230));
    await byId(page, 'withdraw').click();
    await byId(page, 'confirm-withdraw').click();
    await closed(page, 'withdraw-dialog');
    await expect(byId(page, 'archived-note')).toBeVisible();
    await expect(byId(page, 'record-event')).toHaveCount(0);
    expect(v.writes.at(-1)?.body).toEqual({ archived: true });
    await byId(page, 'restore').click();
    await expect(byId(page, 'archived-note')).toHaveCount(0);
    await expect(byId(page, 'record-event').first()).toBeVisible();
  });

  test('record a release; the timeline shows it with its history', async ({ page }) => {
    const v = await open(page, user, detail(V240));
    const qa = card(page, 'qa');
    await expect(qa.locator('[data-testid="stage-state"]')).toHaveText('Planned');
    await qa.locator('[data-testid="record-event"]').click();
    await byId(page, 'save-event').click();
    await closed(page, 'event-dialog');
    await expect(qa.locator('[data-testid="stage-state"]')).toHaveText('Released');
    await expect(qa.locator('[data-testid="event-row"]')).toHaveCount(2);
    expect(v.keys).toHaveLength(1);
    expect(v.keys[0]).toMatch(/^[0-9a-f-]{36}$/);
    expect(v.writes.at(-1)?.body).toMatchObject({ stageId: STAGES[1].id, kind: 'released' });
  });

  test('a skip needs a reason', async ({ page }) => {
    const v = await open(page, user, detail(V240));
    await card(page, 'prod').locator('[data-testid="record-event"]').click();
    await byId(page, 'event-kind').click();
    await page.locator('[data-testid="event-kind"] ix-select-item[value="skipped"]').click();
    await byId(page, 'save-event').click();
    await expect(byId(page, 'error-reason')).toBeVisible();
    expect(v.writes).toHaveLength(0);
    await textarea(page, 'event-reason-input').fill('Hotfix goes straight to qa');
    await byId(page, 'save-event').click();
    await closed(page, 'event-dialog');
    await expect(card(page, 'prod').locator('[data-testid="stage-state"]')).toHaveText('Skipped');
    expect(v.writes.at(-1)?.body).toMatchObject({
      kind: 'skipped',
      reason: 'Hotfix goes straight to qa',
    });
  });

  test('amending asks for a reason and replaces the event', async ({ page }) => {
    const v = await open(page, user, detail(V240));
    const qa = card(page, 'qa');
    await qa.locator('[data-testid="amend-event"]').click();
    await expect(byId(page, 'event-dialog')).toContainText('Amend event');
    await input(page, 'event-date').fill('2027-01-20');
    await byId(page, 'save-event').click();
    await expect(byId(page, 'error-reason')).toBeVisible();
    expect(v.writes).toHaveLength(0);
    await textarea(page, 'event-reason-input').fill('Freeze moved');
    await byId(page, 'save-event').click();
    await closed(page, 'event-dialog');
    await expect(qa.locator('[data-testid="event-row"]')).toHaveCount(2);
    await expect(qa.locator('[data-testid="event-superseded"]')).toHaveCount(1);
    await expect(qa.locator('[data-testid="event-reason"]')).toContainText('Freeze moved');
    expect(v.writes.at(-1)?.body).toMatchObject({
      kind: 'planned',
      plannedDate: '2027-01-20',
      reason: 'Freeze moved',
    });
    expect((v.writes.at(-1)?.body as { supersedes?: string }).supersedes).toBeTruthy();
  });

  test('a change on an old ETag opens the conflict dialog and keeps the server version', async ({
    page,
  }) => {
    const v = await open(page, user, detail(V230));
    await byId(page, 'edit-notes').click();
    await textarea(page, 'notes-input').fill('my text');
    v.changeElsewhere(V230);
    await byId(page, 'save-notes').click();
    await expect(byId(page, 'reload')).toBeVisible();
    await byId(page, 'reload').click();
    await closed(page, 'conflict-dialog');
    await expect(byId(page, 'notes').locator('h3')).toHaveText('2.3.0');
    await expect(byId(page, 'notes-input')).toHaveCount(0);
  });

  test('a viewer can read but not change', async ({ page }) => {
    await open(page, viewer, detail(V240));
    await expect(byId(page, 'notes')).toBeVisible();
    for (const id of ['edit-notes', 'withdraw', 'record-event', 'amend-event', 'add-tag']) {
      await expect(byId(page, id)).toHaveCount(0);
    }
  });

  test('a withdrawn version is marked', async ({ page }) => {
    await open(page, user, detail(V220));
    await expect(byId(page, 'archived-note')).toBeVisible();
    await expect(byId(page, 'no-notes')).toBeVisible();
  });
});

test.describe('staging board', () => {
  test('shows the newest released version per service and stage', async ({ page }) => {
    await open(page, user, `/projects/${PROJECT}/staging`);
    await expect(byId(page, 'board-stage')).toHaveText(['dev', 'qa', 'prod']);
    const cells = byId(page, 'board-cell');
    await expect(cells.nth(0)).toContainText('2.4.0');
    await expect(cells.nth(1)).toContainText('2.3.0');
    await expect(cells.nth(1)).toContainText('Next: 2.4.0 on 2027-01-15');
    await expect(cells.nth(2)).toContainText('Not reached (mandatory)');
    await cells.nth(0).locator('a').click();
    await expect(byId(page, 'version-title')).toHaveText('payments 2.4.0');
  });
});

test.describe('accessibility', () => {
  test('list, detail with dialog, and board pass axe', async ({ page }) => {
    await open(page, user, list);
    await expect(byId(page, 'version-link').first()).toBeVisible();
    expect(await axe(page)).toEqual([]);

    await page.goto(detail(V240));
    await expect(byId(page, 'notes')).toBeVisible();
    expect(await axe(page)).toEqual([]);
    await card(page, 'qa').locator('[data-testid="record-event"]').click();
    await expect(byId(page, 'save-event')).toBeVisible();
    // The dialog fades in; colors are only final after that.
    await expect.poll(() => axe(page)).toEqual([]);

    await page.goto(`/projects/${PROJECT}/staging`);
    await expect(byId(page, 'board-table')).toBeVisible();
    expect(await axe(page)).toEqual([]);
  });
});
