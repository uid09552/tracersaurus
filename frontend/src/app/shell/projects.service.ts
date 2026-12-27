import { Injectable, inject, signal } from '@angular/core';
import { API, ProjectInfo } from '../api/api';

/** Projects for the switcher. The selected project is in the URL (`?project=`), not here. */
@Injectable({ providedIn: 'root' })
export class ProjectsService {
  private readonly api = inject(API);
  readonly projects = signal<ProjectInfo[]>([]);
  readonly failed = signal(false);

  private pending?: Promise<void>;

  /**
   * [`load`], or the one already on its way: the shell and the first page ask at
   * the same time and need one request between them.
   */
  ensure(): Promise<void> {
    return this.pending ?? this.load();
  }

  load(): Promise<void> {
    const request = this.fetch().finally(() => {
      if (this.pending === request) this.pending = undefined;
    });
    this.pending = request;
    return request;
  }

  private async fetch(): Promise<void> {
    try {
      this.projects.set(await this.api.projects());
      this.failed.set(false);
    } catch {
      this.projects.set([]);
      this.failed.set(true);
    }
  }
}
