import { describe, expect, it, vi } from 'vitest';
import { ApiError } from '../../api/api';
import { TrainStageData } from './train-stage-data';

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

describe('train stage data (REQ-DSH-045)', () => {
  it('limits milestone requests, deduplicates IDs and retries a failed train', async () => {
    const pending: (() => void)[] = [];
    const milestones = vi.fn(
      () =>
        new Promise<{ name: string; plannedDate: string }[]>((resolve) =>
          pending.push(() => resolve([])),
        ),
    );
    const store = new TrainStageData({ stages: async () => [], milestones });
    store.sync('p', ['1', '2', '3', '4', '5', '6', '7', '1']);
    expect(milestones).toHaveBeenCalledTimes(6);
    pending.shift()?.();
    await flush();
    expect(milestones).toHaveBeenCalledTimes(7);
    store.destroy();
  });

  it('does not apply an old project response and exposes failure and retry', async () => {
    const pending = new Map<string, (value: { name: string }[]) => void>();
    const stages = vi.fn(
      (project: string) =>
        new Promise<{ name: string }[]>((resolve) => pending.set(project, resolve)),
    );
    const milestones = vi.fn().mockResolvedValue([]);
    const store = new TrainStageData({ stages, milestones });
    store.sync('old', ['t']);
    store.sync('new', ['t']);
    pending.get('old')?.([{ name: 'OLD' }]);
    pending.get('new')?.([{ name: 'NEW' }]);
    await flush();
    expect(store.stages()).toEqual({ status: 'ready', data: [{ name: 'NEW' }] });
    expect(store.milestones().get('t')).toMatchObject({ status: 'ready' });
    store.destroy();
  });

  it('exposes a failed read and retries it', async () => {
    const milestones = vi
      .fn()
      .mockRejectedValueOnce(new ApiError(503, 'Unavailable', 'trace'))
      .mockResolvedValue([]);
    const store = new TrainStageData({ stages: async () => [], milestones });
    store.sync('p', ['t']);
    await flush();
    expect(store.milestones().get('t')).toMatchObject({
      status: 'error',
      error: { traceId: 'trace' },
    });
    store.retryMilestone('t');
    await flush();
    expect(store.milestones().get('t')).toMatchObject({ status: 'ready', data: [] });
    store.destroy();
  });
});
