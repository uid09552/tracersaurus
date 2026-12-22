import { describe, expect, it, vi } from 'vitest';
import { ApiError } from './api';
import { SprintSchedules } from './sprint-schedules';
import type { SprintApi } from './sprints-api';

const empty = { schedule: { segments: [] }, etag: '"empty"' };
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

describe('visible project sprint schedules (REQ-SPR-006)', () => {
  it('deduplicates requests, limits concurrency and fetches later projects', async () => {
    const pending: (() => void)[] = [];
    const get = vi.fn<SprintApi['get']>(
      () => new Promise<typeof empty>((resolve) => pending.push(() => resolve(empty))),
    );
    const store = new SprintSchedules({ get });
    store.sync(['a', 'b', 'c', 'd', 'e', 'f', 'g', 'a']);
    expect(get).toHaveBeenCalledTimes(6);
    pending.shift()?.();
    await flush();
    expect(get).toHaveBeenCalledTimes(7);
    expect(get.mock.calls.map((call) => call[0])).toEqual(['a', 'b', 'c', 'd', 'e', 'f', 'g']);
    store.destroy();
  });

  it('evicts abandoned projects, exposes failures and retries without fabricating a schedule', async () => {
    const get = vi
      .fn()
      .mockRejectedValueOnce(new ApiError(503, 'Unavailable', 'trace'))
      .mockResolvedValue(empty);
    const store = new SprintSchedules({ get });
    store.sync(['a']);
    await flush();
    expect(store.states().get('a')).toMatchObject({ status: 'error', error: { traceId: 'trace' } });
    store.retry('a');
    await flush();
    expect(store.states().get('a')).toMatchObject({ status: 'ready', schedule: empty.schedule });
    store.sync(['b']);
    expect(store.states().has('a')).toBe(false);
    store.destroy();
  });

  it('discards an abandoned response even when its request ignores cancellation', async () => {
    const pending = new Map<string, (value: typeof empty) => void>();
    const get = vi.fn<SprintApi['get']>(
      (project) => new Promise<typeof empty>((resolve) => pending.set(project, resolve)),
    );
    const store = new SprintSchedules({ get });
    store.sync(['a']);
    store.sync(['b']);
    pending.get('a')?.(empty);
    await flush();
    expect(store.states().has('a')).toBe(false);
    expect(store.states().get('b')).toEqual({ status: 'loading' });
    pending.get('b')?.(empty);
    await flush();
    expect(store.states().get('b')).toMatchObject({ status: 'ready' });
    store.destroy();
  });
});
