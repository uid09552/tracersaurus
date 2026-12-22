import { signal } from '@angular/core';
import { ApiError } from '../../api/api';

type Load<T> =
  { status: 'loading' } | { status: 'ready'; data: T } | { status: 'error'; error: ApiError };
type Stage = { name: string };
type Milestone = { name: string; plannedDate: string };

export class TrainStageData {
  readonly stages = signal<Load<Stage[]>>({ status: 'loading' });
  readonly milestones = signal<ReadonlyMap<string, Load<Milestone[]>>>(new Map());
  private project?: string;
  private stagesRequest?: AbortController;
  private readonly active = new Map<string, AbortController>();
  private destroyed = false;

  constructor(
    private readonly api: {
      stages(project: string, signal: AbortSignal): Promise<Stage[]>;
      milestones(train: string, signal: AbortSignal): Promise<Milestone[]>;
    },
  ) {}

  sync(project: string | undefined, trains: string[]): void {
    if (this.destroyed) return;
    if (project !== this.project) {
      this.stagesRequest?.abort();
      for (const controller of this.active.values()) controller.abort();
      this.active.clear();
      this.milestones.set(new Map());
      this.project = project;
      this.stages.set({ status: 'loading' });
      if (project) this.retryStages();
    }
    const ids = new Set(project ? trains : []);
    const next = new Map(this.milestones());
    for (const id of next.keys()) {
      if (!ids.has(id)) {
        next.delete(id);
        this.active.get(id)?.abort();
        this.active.delete(id);
      }
    }
    for (const id of ids) if (!next.has(id)) next.set(id, { status: 'loading' });
    this.milestones.set(next);
    this.pump();
  }

  retryStages(): void {
    const project = this.project;
    if (!project || this.destroyed) return;
    this.stagesRequest?.abort();
    const controller = new AbortController();
    this.stagesRequest = controller;
    this.stages.set({ status: 'loading' });
    void this.api.stages(project, controller.signal).then(
      (data) => {
        if (!controller.signal.aborted && this.project === project)
          this.stages.set({ status: 'ready', data });
      },
      (error: unknown) => {
        if (!controller.signal.aborted && this.project === project)
          this.stages.set({ status: 'error', error: toApiError(error) });
      },
    );
  }

  retryMilestone(id: string): void {
    if (!this.milestones().has(id) || this.destroyed) return;
    this.active.get(id)?.abort();
    this.active.delete(id);
    this.set(id, { status: 'loading' });
    this.pump();
  }

  refresh(): void {
    this.retryStages();
    for (const id of this.milestones().keys()) this.retryMilestone(id);
  }

  destroy(): void {
    this.destroyed = true;
    this.stagesRequest?.abort();
    for (const controller of this.active.values()) controller.abort();
    this.active.clear();
    this.milestones.set(new Map());
  }

  private set(id: string, state: Load<Milestone[]>): void {
    this.milestones.update((current) => new Map(current).set(id, state));
  }

  private pump(): void {
    if (this.destroyed || !this.project) return;
    for (const [id, state] of this.milestones()) {
      if (this.active.size >= 6) break;
      if (state.status !== 'loading' || this.active.has(id)) continue;
      const controller = new AbortController();
      const project = this.project;
      this.active.set(id, controller);
      void this.api
        .milestones(id, controller.signal)
        .then(
          (data) => {
            if (!controller.signal.aborted && this.project === project && this.milestones().has(id))
              this.set(id, { status: 'ready', data });
          },
          (error: unknown) => {
            if (!controller.signal.aborted && this.project === project && this.milestones().has(id))
              this.set(id, { status: 'error', error: toApiError(error) });
          },
        )
        .finally(() => {
          if (this.active.get(id) === controller) this.active.delete(id);
          this.pump();
        });
    }
  }
}

function toApiError(error: unknown): ApiError {
  return error instanceof ApiError ? error : new ApiError(0, 'Request failed');
}
