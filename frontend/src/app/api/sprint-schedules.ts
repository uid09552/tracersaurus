import { signal } from '@angular/core';
import { ApiError } from './api';
import type { SprintSchedule } from './generated/types.gen';
import type { SprintApi } from './sprints-api';

export type SprintLoad =
  | { status: 'loading' }
  | { status: 'ready'; schedule: SprintSchedule }
  | { status: 'error'; error: ApiError };

/** Per-view schedule cache; only visible projects are retained. */
export class SprintSchedules {
  readonly states = signal<ReadonlyMap<string, SprintLoad>>(new Map());
  private readonly active = new Map<string, AbortController>();
  private destroyed = false;

  constructor(private readonly api: Pick<SprintApi, 'get'>) {}

  sync(projects: string[]): void {
    const ids = new Set(projects);
    const next = new Map(this.states());
    for (const id of next.keys()) {
      if (!ids.has(id)) {
        next.delete(id);
        this.active.get(id)?.abort();
      }
    }
    for (const id of ids) if (!next.has(id)) next.set(id, { status: 'loading' });
    this.states.set(next);
    this.pump();
  }

  retry(id: string): void {
    if (!this.states().has(id)) return;
    this.active.get(id)?.abort();
    this.set(id, { status: 'loading' });
    this.pump();
  }

  refresh(): void {
    for (const id of this.states().keys()) this.retry(id);
  }

  destroy(): void {
    this.destroyed = true;
    for (const controller of this.active.values()) controller.abort();
    this.states.set(new Map());
  }

  private set(id: string, state: SprintLoad): void {
    this.states.update((current) => new Map(current).set(id, state));
  }

  private pump(): void {
    if (this.destroyed) return;
    for (const [id, state] of this.states()) {
      if (this.active.size >= 6) break;
      if (state.status !== 'loading' || this.active.has(id)) continue;
      const controller = new AbortController();
      this.active.set(id, controller);
      void this.api
        .get(id, controller.signal)
        .then(
          ({ schedule }) => {
            if (!controller.signal.aborted && this.states().has(id)) {
              this.set(id, { status: 'ready', schedule });
            }
          },
          (error: unknown) => {
            if (!controller.signal.aborted && this.states().has(id)) {
              this.set(id, {
                status: 'error',
                error: error instanceof ApiError ? error : new ApiError(0, 'Request failed'),
              });
            }
          },
        )
        .finally(() => {
          this.active.delete(id);
          this.pump();
        });
    }
  }
}
