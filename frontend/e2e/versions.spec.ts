import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { choose } from './select';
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
import { mockSettings } from './mock-settings';
import { RELEASES, mockReleases } from './mock-releases';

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
  await expect(page.locator('[role="dialog"]:visible')).toHaveCount(0);
}

/** WCAG contrast ratio of two computed `rgb(...)` colors. */
function contrast(a: string, b: string): number {
  const luminance = (color: string) => {
    const [r, g, bl] = (color.match(/[\d.]+/g) ?? []).slice(0, 3).map((part) => {
      const c = Number(part) / (color.startsWith('color(') ? 1 : 255);
      return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * r + 0.7152 * g + 0.0722 * bl;
  };
  const [light, dark] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (light + 0.05) / (dark + 0.05);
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

async function addTagRow(page: Page) {
  const keys = byId(page, 'tag-key-input').locator('input');
  const add = page.getByRole('button', { name: 'Add tag' });
  await expect(add).toBeVisible();
  const before = await keys.count();
  await add.click();
  await expect(keys).toHaveCount(before + 1);
}

const verRows = (page: Page) => byId(page, 'versions-table').locator('tbody tr');

test.describe('version list', () => {
  test('shows versions with their stage status and hides withdrawn ones', async ({ page }) => {
    await open(page, user, list);
    await expect(byId(page, 'versions-title')).toHaveText('payments versions');
    await expect(byId(page, 'version-link')).toHaveText(['2.4.0', '2.3.0']);
    const first = verRows(page).first();
    await expect(first.locator('[data-stage="dev"]')).toHaveAttribute('title', /^dev: published/);
    await expect(first.locator('[data-stage="qa"]')).toHaveAttribute('title', /^qa: planned/);
    await byId(page, 'include-archived').click();
    await expect(byId(page, 'version-link')).toHaveText(['2.4.0', '2.3.0', '2.2.0']);
    await expect(byId(page, 'version-status').last()).toHaveText('Withdrawn');
  });

  test('REQ-SCH-015: a rolled back stage is muted and named', async ({ page }) => {
    await mockBackend(page, user);
    const state = await mockVersions(page);
    state.events.push({
      ...state.events[0],
      id: '00000000-0000-4000-8000-000000910003',
      kind: 'rolledBack',
      actualAt: '2027-01-11T11:00:00Z',
      recordedAt: '2027-01-11T11:00:00Z',
    });
    await page.goto(list);
    const step = verRows(page).first().locator('[data-stage="dev"]');
    await expect(step).toHaveAttribute('data-state', 'rolledBack');
    await expect(step).toHaveAttribute('title', 'dev: rolled back 11-01-2027');
    await expect(byId(page, 'version-link')).toHaveText(['2.4.0', '2.3.0']);
  });

  test('REQ-VER-015: each stage is a column', async ({ page }) => {
    await open(page, user, list);
    const table = byId(page, 'versions-table');
    await expect(table.locator('th')).toContainText(['Version', 'dev', 'qa', 'prod']);
    const row = verRows(page).first();
    await expect(row.locator('[data-stage="dev"]')).toHaveAttribute('data-state', 'published');
    await expect(row.locator('[data-stage="qa"]')).toHaveAttribute('data-state', 'planned');
    await expect(row.locator('[data-stage="qa"]')).toContainText('15-01-2027');
  });

  test('REQ-VER-015: on a phone every stage and action is visible without scrolling sideways', async ({
    page,
  }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, user, list);
    const row = verRows(page).first();
    await expect(row.locator('[data-stage="prod"]')).toBeInViewport({ ratio: 1 });
    await expect(row.getByTestId('release-next')).toBeInViewport({ ratio: 1 });
    await expect(row.getByTestId('delete-version')).toBeInViewport({ ratio: 1 });
    // Only the table: the shell's header menu at this width is not part of this view.
    const scan = await new AxeBuilder({ page }).include('[data-testid="versions-table"]').analyze();
    expect(scan.violations.map((v) => v.id)).toEqual([]);
  });

  test('REQ-VER-016: the next release starts from the table', async ({ page }) => {
    const state = await open(page, user, list);
    await page.clock.setFixedTime(new Date('2027-01-20T12:00:00Z'));
    const row = verRows(page).first();
    await row.getByRole('button', { name: 'Release to qa: version 2.4.0' }).click();
    expect(state.writes).toEqual([]);
    await byId(page, 'row-save').click();
    await expect(row.locator('[data-stage="qa"]')).toHaveAttribute('data-state', 'published');
    expect(state.writes).toHaveLength(1);
    expect(state.writes[0]?.body).toMatchObject({ kind: 'released', stageId: STAGES[1].id });
  });

  test('REQ-VER-016: a viewer gets no release action', async ({ page }) => {
    await open(page, { roles: ['viewer'] }, list);
    await expect(byId(page, 'version-link').first()).toBeVisible();
    await expect(byId(page, 'release-next')).toHaveCount(0);
  });

  test('REQ-VER-017: a version opens in place', async ({ page }) => {
    await open(page, user, list);
    await page.getByRole('button', { name: 'Show details of 2.3.0' }).click();
    const details = byId(page, 'version-expanded');
    await expect(details).toContainText('Fixes.');
    for (const tab of ['Components', 'SBOMs', 'Used by']) {
      await expect(details.getByRole('button', { name: tab })).toBeVisible();
    }
    await expect(details.getByRole('link', { name: 'Open full page' })).toBeVisible();
    await expect(page).toHaveURL(/\/versions$/);
  });

  test('REQ-NAV-009: a version links to its page', async ({ page }) => {
    await open(page, user, list);
    await byId(page, 'version-link').first().click();
    await expect(byId(page, 'version-title')).toHaveText('payments 2.4.0');
  });
});

test.describe('version detail', () => {
  for (const viewport of [
    { width: 1280, height: 720 },
    { width: 390, height: 844 },
  ]) {
    test(`version details fit the page at ${viewport.width}px`, async ({ page }) => {
      await page.setViewportSize(viewport);
      await mockBackend(page, user);
      const state = await mockVersions(page);
      state.versions[0].releaseNotes = `Long notes: ${'unbroken'.repeat(30)}`;
      await page.goto(detail(V240));
      await expect(byId(page, 'notes')).toContainText('unbroken');
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
        viewport.width,
      );
    });
  }

  const crumbs = (page: Page) =>
    page.getByRole('navigation', { name: 'Breadcrumbs' }).locator('ol').first();

  test('REQ-NAV-008: opened from a link, the breadcrumb leads through Services', async ({
    page,
  }) => {
    await open(page, user, detail(V240));
    const service = `/projects/${PROJECT}/services/${SERVICE}`;
    await expect(crumbs(page).getByRole('link', { name: 'payments' })).toHaveAttribute(
      'href',
      service,
    );
    await expect(crumbs(page)).toContainText('Services');
    await expect(page.locator('.back-link')).toHaveCount(0);
  });

  test('REQ-NAV-008: opened from Releases, the breadcrumb keeps the filters', async ({ page }) => {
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
    await mockReleases(page, {
      releases: [
        {
          ...RELEASES[0]!,
          serviceVersionId: V240,
          serviceId: SERVICE,
          projectId: PROJECT,
          serviceName: 'payments',
          version: '2.4.0',
        },
      ],
      edges: [],
    });
    await page.goto('/releases?status=open');
    await page.getByTestId('releases-table').getByRole('link', { name: '2.4.0' }).click();
    await crumbs(page).getByRole('link', { name: 'payments' }).click();
    await expect(byId(page, 'service-title')).toHaveText('payments');
    await expect(crumbs(page)).not.toContainText('Workspace');
    await crumbs(page).getByRole('link', { name: 'Releases', exact: true }).click();
    await expect(page).toHaveURL(/status=open/);
  });

  test('the buttons in the card headers can be seen', async ({ page }) => {
    await open(page, user, detail(V240));
    for (const id of ['edit-notes', 'add-component', 'upload-sbom']) {
      const colors = await byId(page, id).evaluate((host) => {
        const button = host.shadowRoot!.querySelector('button')!;
        const clear = (color: string) => color === 'rgba(0, 0, 0, 0)' || /\/\s*0\)$/.test(color);
        // What is behind the label: the first element upwards that paints a background.
        let node: Element | null = button;
        let behind = 'rgba(0, 0, 0, 0)';
        while (node && clear(behind)) {
          behind = getComputedStyle(node).backgroundColor;
          node = node.parentElement ?? ((node.getRootNode() as ShadowRoot).host || null);
        }
        return { text: getComputedStyle(button).color, behind };
      });
      expect(contrast(colors.text, colors.behind), id).toBeGreaterThanOrEqual(4.5);
    }
  });

  test('a tag can be edited', async ({ page }) => {
    const state = await open(page, user, detail(V240));
    await expect(byId(page, 'tag-key-input').locator('input')).toHaveValue('commit');
    await expect(byId(page, 'tag-value-input').locator('input')).toHaveValue('4f2a9c1');
    await byId(page, 'tag-value-input').locator('input').fill('beef123');
    await byId(page, 'save-tags').click();
    await expect
      .poll(() => state.versions.find((v) => v.id === V240)?.tags)
      .toEqual({ commit: 'beef123' });
  });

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
    await addTagRow(page);
    const keys = byId(page, 'tag-key-input').locator('input');
    await keys.last().fill('Bad Key');
    await expect(page.getByText('lowercase letters')).toBeVisible();
    await expect(byId(page, 'save-tags')).toHaveAttribute('disabled', '');
    await keys.last().fill('pipeline');
    await byId(page, 'tag-value-input').locator('input').last().fill('run-12');
    await byId(page, 'save-tags').click();
    await expect
      .poll(() => v.writes.at(-1)?.body)
      .toEqual({
        tags: { commit: '4f2a9c1', pipeline: 'run-12' },
      });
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

  test('the release date is picked, not typed freely (REQ-EVT-002)', async ({ page }) => {
    const v = await open(page, user, detail(V240));
    await card(page, 'qa').locator('[data-testid="record-event"]').click();
    const date = byId(page, 'event-actual');
    await expect(date.getByRole('button', { name: /Choose date/ })).toBeVisible();
    await date.locator('input').fill('2020/01/18');
    await byId(page, 'save-event').click();
    await closed(page, 'event-dialog');
    expect(v.writes.at(-1)?.body).toMatchObject({ actualAt: '2020-01-18T00:00:00Z' });
  });

  test('a skip needs a reason', async ({ page }) => {
    const v = await open(page, user, detail(V240));
    await card(page, 'prod').locator('[data-testid="record-event"]').click();
    await choose(page, 'event-kind', 'skipped');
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
    await qa.locator('[data-testid="history-toggle"]').click();
    await qa.locator('[data-testid="amend-event"]').click();
    await expect(page.getByRole('dialog')).toContainText('Amend event');
    await input(page, 'event-date').fill('2027/01/20');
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
    for (const id of ['edit-notes', 'withdraw', 'record-event', 'amend-event', 'save-tags']) {
      await expect(byId(page, id)).toHaveCount(0);
    }
  });

  test('a withdrawn version is marked', async ({ page }) => {
    await open(page, user, detail(V220));
    await expect(byId(page, 'archived-note')).toBeVisible();
    await expect(byId(page, 'no-notes')).toBeVisible();
  });
});

test.describe('rolled back releases', () => {
  const PROD = STAGES[2].id;
  const released = (actualAt: string, kind: 'released' | 'rolledBack' = 'released') => ({
    id: `00000000-0000-4000-8000-0000009100${kind === 'released' ? '01' : '02'}`,
    serviceVersionId: V240,
    stageId: PROD,
    kind,
    actualAt,
    source: 'ci' as const,
    recordedAt: actualAt,
    recordedBy: { kind: 'user' as const, id: 'user-1', displayName: 'Release Manager' },
  });

  async function openReleased(page: Page, scenario: Scenario, rolledBack = false) {
    await page.clock.setFixedTime(new Date('2027-01-20T12:00:00Z'));
    await mockBackend(page, scenario);
    const state = await mockVersions(page);
    // The other panels of the page have nothing to show.
    await page.route(/\/(sboms|dependents|dependencies|changes)(\?.*)?$/, (route) =>
      route.fulfill({ json: { items: [] } }),
    );
    state.events.push(released('2027-01-16T09:30:00Z'));
    if (rolledBack) state.events.push(released('2027-01-16T11:00:00Z', 'rolledBack'));
    await page.goto(detail(V240));
    return state;
  }
  const prod = (page: Page) => card(page, 'prod');
  const stateOf = (page: Page) => prod(page).locator('[data-testid="stage-state"]');
  const step = (page: Page) => page.locator('.head .stage-steps li').filter({ hasText: 'prod' });

  test('REQ-VER-014: a user rolls back and releases again', async ({ page }) => {
    const v = await openReleased(page, user);
    await expect(step(page)).toHaveClass(/step-published/);
    await prod(page).locator('[data-testid="roll-back"]').click();
    await expect(page.getByRole('dialog')).toContainText('Roll back');
    await expect(byId(page, 'event-kind')).toHaveCount(0);
    await byId(page, 'save-event').click();
    await expect(byId(page, 'error-reason')).toHaveText('Say why the version is rolled back.');
    expect(v.writes).toHaveLength(0);
    await textarea(page, 'event-reason-input').fill('Checkout errors');
    await byId(page, 'save-event').click();
    await closed(page, 'event-dialog');
    expect(v.writes.at(-1)?.body).toEqual({
      stageId: PROD,
      kind: 'rolledBack',
      reason: 'Checkout errors',
    });
    await expect(stateOf(page)).toHaveText('Rolled back');
    await expect(prod(page).locator('.stage-date')).toHaveText('01-02-2027 08:00');
    await expect(prod(page).locator('[data-testid="roll-back"]')).toHaveCount(0);
    await expect(step(page)).not.toHaveClass(/step-published/);
    await prod(page).locator('[data-testid="release-again"]').click();
    await expect(page.getByRole('dialog')).toContainText('Release again');
    await byId(page, 'save-event').click();
    await closed(page, 'event-dialog');
    expect(v.writes.at(-1)?.body).toEqual({ stageId: PROD, kind: 'released' });
    await expect(stateOf(page)).toHaveText('Released');
    await expect(step(page)).toHaveClass(/step-published/);
  });

  test('REQ-VER-014: the rollback takes a time that is not in the future', async ({ page }) => {
    const v = await openReleased(page, user);
    await prod(page).locator('[data-testid="roll-back"]').click();
    await textarea(page, 'event-reason-input').fill('Checkout errors');
    await input(page, 'rollback-time').fill('13:00');
    await byId(page, 'save-event').click();
    await expect(byId(page, 'error-actual')).toHaveText('The time must not be in the future.');
    expect(v.writes).toHaveLength(0);
    await input(page, 'rollback-time').fill('11:15');
    await byId(page, 'save-event').click();
    await closed(page, 'event-dialog');
    expect(v.writes.at(-1)?.body).toMatchObject({ actualAt: '2027-01-20T11:15:00Z' });
  });

  test('REQ-VER-014: a refused rollback shows the server message and trace', async ({ page }) => {
    await openReleased(page, user);
    await page.route(/\/stage-events$/, (route) =>
      route.fulfill({
        status: 409,
        contentType: 'application/problem+json',
        json: {
          type: 'about:blank',
          title: 'Conflict',
          status: 409,
          detail: 'the version is not published to the stage',
          traceId: 'trace-409',
        },
      }),
    );
    await prod(page).locator('[data-testid="roll-back"]').click();
    await textarea(page, 'event-reason-input').fill('Checkout errors');
    await byId(page, 'save-event').click();
    await expect(byId(page, 'error-event')).toHaveText(
      'the version is not published to the stage (trace trace-409)',
    );
  });

  test('REQ-VER-014: a wrong rollback time is amended, not moved to now', async ({ page }) => {
    const v = await openReleased(page, user, true);
    await prod(page).locator('[data-testid="history-toggle"]').click();
    const rollback = prod(page)
      .locator('[data-testid="event-row"]')
      .filter({ hasText: 'Rolled back' });
    await rollback.locator('[data-testid="amend-event"]').click();
    await expect(input(page, 'rollback-time')).toHaveValue('11:00');
    await textarea(page, 'event-reason-input').fill('Wrong reason before');
    await byId(page, 'save-event').click();
    await closed(page, 'event-dialog');
    expect(v.writes.at(-1)?.body).toMatchObject({
      kind: 'rolledBack',
      actualAt: '2027-01-16T11:00:00Z',
      supersedes: '00000000-0000-4000-8000-000000910002',
    });
  });

  test('REQ-VER-014: a viewer sees the state only', async ({ page }) => {
    await openReleased(page, viewer, true);
    await expect(stateOf(page)).toHaveText('Rolled back');
    await expect(prod(page).locator('.stage-date')).toHaveText('16-01-2027 11:00');
    await expect(byId(page, 'roll-back')).toHaveCount(0);
    await expect(byId(page, 'release-again')).toHaveCount(0);
    expect(await axe(page)).toEqual([]);
  });
});

test.describe('staging board', () => {
  test('shows the newest released version per service and stage', async ({ page }) => {
    await open(page, user, `/projects/${PROJECT}/staging`);
    await expect(
      byId(page, 'board-table')
        .locator('th')
        .filter({ hasText: /^(dev|qa|prod)$/ }),
    ).toContainText(['dev', 'qa', 'prod']);
    const cells = byId(page, 'board-table').locator('tbody tr td:not(:first-child)');
    await expect(cells.nth(0)).toContainText('2.4.0');
    await expect(cells.nth(1)).toContainText('2.3.0');
    await expect(cells.nth(1)).toContainText('Next: 2.4.0 on 15-01-2027');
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

  test('1000 versions of one service load page by page while scrolling', async ({ page }) => {
    test.setTimeout(90000);
    await mockBackend(page, viewer);
    const versions = await mockVersions(page);
    versions.versions.push(
      ...Array.from({ length: 1000 }, (_, i) => ({
        id: `00000000-0000-4000-8000-00000004${String(i).padStart(4, '0')}`,
        version: `1.${i}.0`,
        tags: {},
        archived: false,
        etag: 1,
      })),
    );
    await page.goto(list);
    await expect(verRows(page).first()).toBeVisible();
    await expect(async () => {
      await byId(page, 'more')
        .scrollIntoViewIfNeeded({ timeout: 500 })
        .catch(() => undefined);
      await expect(verRows(page)).toHaveCount(1002, { timeout: 500 });
    }).toPass({ timeout: 80000 });
    await expect(byId(page, 'more')).toHaveCount(0);
  });
});
