import type { Page } from '@playwright/test';

/** The SBOM operations of one version (T7.1), in memory. */

const NEW_ID = '00000000-0000-4000-8000-0000000000c2';

export interface MockSbom {
  id: string;
  serviceVersionId: string;
  format: 'cyclonedx' | 'spdx';
  specVersion?: string;
  sha256: string;
  sizeBytes: number;
  status: 'pending' | 'parsed' | 'failed';
  componentCount?: number;
  licenses: string[];
  current: boolean;
  uploadedAt: string;
  uploadedBy: { kind: 'user'; id: string; displayName: string };
  error?: { title: string; detail: string };
}

export const EXISTING: MockSbom = {
  id: '00000000-0000-4000-8000-0000000000c1',
  serviceVersionId: '',
  format: 'cyclonedx',
  specVersion: '1.5',
  sha256: 'a'.repeat(64),
  sizeBytes: 1200,
  status: 'parsed',
  componentCount: 7,
  licenses: ['Apache-2.0', 'MIT'],
  current: true,
  uploadedAt: '2027-01-02T10:00:00Z',
  uploadedBy: { kind: 'user', id: 'u1', displayName: 'Release Manager' },
};

export interface Sboms {
  uploads: { contentType: string | undefined; bytes: number }[];
}

export async function mockSboms(
  page: Page,
  options: { existing?: boolean; rejectUpload?: boolean; failParse?: boolean } = {},
): Promise<Sboms> {
  const state: Sboms = { uploads: [] };
  const items: MockSbom[] = [];
  let polls = 0;
  await page.route(/\/api\/v1\/service-versions\/([^/]+)\/sboms(\?.*)?$/, async (route) => {
    const versionId = /service-versions\/([^/]+)\//.exec(route.request().url())?.[1] ?? '';
    if (options.existing && items.length === 0)
      items.push({ ...EXISTING, serviceVersionId: versionId });
    if (route.request().method() === 'POST') {
      const body = route.request().postData() ?? '';
      state.uploads.push({
        contentType: route.request().headers()['content-type'],
        bytes: body.length,
      });
      if (options.rejectUpload) {
        return route.fulfill({
          status: 422,
          contentType: 'application/problem+json',
          json: { title: 'Unprocessable', status: 422, detail: 'the file is empty', traceId: 't1' },
        });
      }
      const created: MockSbom = {
        ...EXISTING,
        id: NEW_ID,
        serviceVersionId: versionId,
        status: 'pending',
        componentCount: undefined,
        licenses: [],
        sha256: 'b'.repeat(64),
        current: true,
        uploadedAt: '2027-01-03T10:00:00Z',
      };
      items.unshift(created);
      return route.fulfill({ status: 202, json: created });
    }
    return route.fulfill({ json: { items } });
  });
  await page.route(/\/api\/v1\/sboms\/([^/]+)(\/content)?(\?.*)?$/, async (route) => {
    const url = route.request().url();
    if (url.includes('/content')) {
      return route.fulfill({
        contentType: 'application/vnd.cyclonedx+json',
        body: '{"bomFormat":"CycloneDX"}',
      });
    }
    const id = /sboms\/([^/?]+)/.exec(url)?.[1];
    const found = items.find((s) => s.id === id);
    if (!found) return route.fulfill({ status: 404, json: { title: 'Not found', status: 404 } });
    if (found.id === NEW_ID) {
      polls += 1;
      if (polls >= 2) {
        if (options.failParse) {
          found.status = 'failed';
          found.error = { title: 'Invalid SBOM', detail: 'component 3 has no name' };
        } else {
          found.status = 'parsed';
          found.componentCount = 3;
        }
      }
    }
    return route.fulfill({ json: found });
  });
  return state;
}
