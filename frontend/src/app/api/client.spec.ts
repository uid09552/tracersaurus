import { afterEach, describe, expect, it, vi } from 'vitest';
import { CSRF_HEADER, createApi } from './api';
import { createSbomsApi } from './sboms-api';
import type { RuntimeConfig } from '../runtime-config';

// Absolute here only because Node's Request needs one; the app uses '/api' on its own origin.
const config: RuntimeConfig = { apiBasePath: 'http://localhost/api' };
const me = {
  subject: 's',
  displayName: 'Release Manager',
  tenant: { id: 't', name: 'Acme' },
  roles: ['user'],
  authMethod: 'jwt',
  devMode: false,
};

function stubFetch(status: number, body: unknown) {
  const calls: Request[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      calls.push(input instanceof Request ? input : new Request(String(input), init));
      return new Response(JSON.stringify(body), {
        status,
        headers: { 'Content-Type': status < 400 ? 'application/json' : 'application/problem+json' },
      });
    }),
  );
  return calls;
}

/** REQ-AUTH-023 and REQ-AUTH-024: the UI holds no token; the gateway adds it. */
describe('API client', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('sends the CSRF header and no Authorization header', async () => {
    const calls = stubFetch(200, me);
    await createApi(config).me();
    expect(CSRF_HEADER).toEqual({ name: 'X-Tracersaurus-CSRF', value: '1' });
    expect(calls[0].headers.get('X-Tracersaurus-CSRF')).toBe('1');
    expect(calls[0].headers.get('Authorization')).toBeNull();
    expect(calls[0].credentials).toBe('same-origin');
  });

  it('reports a 401 so the page can sign in again', async () => {
    stubFetch(401, { type: 'about:blank', title: 'Unauthorized', status: 401, traceId: 't-1' });
    const onUnauthorized = vi.fn();
    await expect(createApi(config, onUnauthorized).me()).rejects.toMatchObject({ status: 401 });
    expect(onUnauthorized).toHaveBeenCalledOnce();
  });

  it('does not report other errors as a 401', async () => {
    stubFetch(403, { type: 'about:blank', title: 'Forbidden', status: 403, traceId: 't-2' });
    const onUnauthorized = vi.fn();
    await expect(createApi(config, onUnauthorized).me()).rejects.toMatchObject({ status: 403 });
    expect(onUnauthorized).not.toHaveBeenCalled();
  });

  it('downloads an SBOM with the CSRF header and no token', async () => {
    const calls = stubFetch(200, {});
    await createSbomsApi(config).download('sbom-1');
    expect(calls[0].headers.get('X-Tracersaurus-CSRF')).toBe('1');
    expect(calls[0].headers.get('Authorization')).toBeNull();
  });

  it('uploads an SBOM with the CSRF header and reports a 401', async () => {
    const headers: Record<string, string> = {};
    const onUnauthorized = vi.fn();
    class FakeXhr {
      status = 401;
      responseText = JSON.stringify({ title: 'Unauthorized', status: 401 });
      upload = { onprogress: null };
      onload: (() => void) | null = null;
      onerror: (() => void) | null = null;
      open = vi.fn();
      setRequestHeader(name: string, value: string) {
        headers[name] = value;
      }
      send() {
        this.onload?.();
      }
    }
    vi.stubGlobal('XMLHttpRequest', FakeXhr);
    const file = new File(['{"bomFormat":"CycloneDX"}'], 'bom.json');
    await expect(
      createSbomsApi(config, onUnauthorized).upload('v-1', file, () => undefined),
    ).rejects.toMatchObject({ status: 401 });
    expect(headers['X-Tracersaurus-CSRF']).toBe('1');
    expect(headers['Authorization']).toBeUndefined();
    expect(onUnauthorized).toHaveBeenCalledOnce();
  });
});
