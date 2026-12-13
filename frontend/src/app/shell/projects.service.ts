import { Injectable, inject, signal } from '@angular/core';
import { API, ProjectInfo } from '../api/api';

/** Projects for the switcher. The selected project is in the URL (`?project=`), not here. */
@Injectable({ providedIn: 'root' })
export class ProjectsService {
  private readonly api = inject(API);
  readonly projects = signal<ProjectInfo[]>([]);
  readonly failed = signal(false);

  async load(): Promise<void> {
    try {
      this.projects.set(await this.api.projects());
      this.failed.set(false);
    } catch {
      this.projects.set([]);
      this.failed.set(true);
    }
  }
}
