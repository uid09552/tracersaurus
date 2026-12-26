import { afterEach, describe, expect, it, vi } from 'vitest';
import { createVersionsApi } from './versions-api';

function stubFetch() {
  const urls: URL[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL) => {
      urls.push(new URL(input instanceof Request ? input.url : String(input)));
      return new Response('{"projectId":"p","stages":[],"rows":[]}', {
        headers: { 'Content-Type': 'application/json' },
      });
    }),
  );
  return urls;
}

describe('the staging board call (REQ-BOARD-007)', () => {
  afterEach(() => vi.unstubAllGlobals());
  const api = () => createVersionsApi({ apiBasePath: 'http://localhost/api' });

  it('sends no time for the current board', async () => {
    const urls = stubFetch();
    await api().board('p', { includeArchived: false });
    expect(urls[0].searchParams.has('asOf')).toBe(false);
  });

  it('sends the time and the cursor that belongs to it', async () => {
    const urls = stubFetch();
    const asOf = '2027-01-16T23:59:59.999999Z';
    await api().board('p', { includeArchived: false, asOf, cursor: 'next' });
    expect(urls[0].searchParams.get('asOf')).toBe(asOf);
    expect(urls[0].searchParams.get('cursor')).toBe('next');
  });
});
