import { CUSTOM_ELEMENTS_SCHEMA, Component, inject } from '@angular/core';
import { ActivatedRoute, Router } from '@angular/router';
import { SessionService } from '../auth/session.service';
import { ProjectsService } from './projects.service';

/**
 * Project switcher and the write control next to it, loaded on demand. It uses
 * the iX web components (`ix-select`, `ix-button`) directly, not their Angular
 * wrappers: the wrappers add about 120 kB to the first bundle, which is over
 * its size budget (angular.json). The web components load lazily by themselves.
 * The selected project is in the URL (`?project=`) so links can be shared.
 */
@Component({
  selector: 'app-project-switcher',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  template: `
    <ix-select
      data-testid="project-switcher"
      placeholder="Project"
      aria-label="Project"
      [value]="selected()"
      (valueChange)="select($event.detail)"
    >
      @for (p of projects.projects(); track p.id) {
        <ix-select-item [label]="p.name" [value]="p.id" />
      }
    </ix-select>
    @if (session.canWrite()) {
      <ix-button variant="secondary" icon="plus" data-testid="new-project" (click)="create()"
        >New project</ix-button
      >
    }
  `,
  styles: `
    :host {
      display: flex;
      align-items: center;
      gap: var(--theme-space-2, 0.5rem);
    }
  `,
})
export class ProjectSwitcher {
  private readonly router = inject(Router);
  private readonly route = inject(ActivatedRoute);
  protected readonly session = inject(SessionService);
  protected readonly projects = inject(ProjectsService);

  protected selected(): string | undefined {
    return this.route.snapshot.queryParamMap.get('project') ?? undefined;
  }

  protected select(id: string | string[] | undefined): void {
    if (typeof id !== 'string') return;
    void this.router.navigate([], { queryParams: { project: id }, queryParamsHandling: 'merge' });
  }

  protected create(): void {
    void this.router.navigate(['/projects'], { queryParams: { new: 1 } });
  }
}
