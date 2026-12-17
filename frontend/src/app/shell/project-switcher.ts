import { CUSTOM_ELEMENTS_SCHEMA, Component, inject } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { ActivatedRoute, NavigationEnd, Router } from '@angular/router';
import { filter, startWith } from 'rxjs';
import { SessionService } from '../auth/session.service';
import { ProjectsService } from './projects.service';

const STORAGE_KEY = 'tracersaurus.project';

function stored(): string | null {
  try {
    return localStorage.getItem(STORAGE_KEY);
  } catch {
    return null; // Storage can be blocked; the switcher then works without memory.
  }
}

function remember(id: string): void {
  try {
    localStorage.setItem(STORAGE_KEY, id);
  } catch {
    // See stored().
  }
}

/**
 * Project switcher and the write control next to it, loaded on demand. It uses
 * the iX web components (`ix-select`, `ix-button`) directly, not their Angular
 * wrappers: the wrappers add about 120 kB to the first bundle, which is over
 * its size budget (angular.json). The web components load lazily by themselves.
 * The selected project is in the URL (`?project=`) so links can be shared, and
 * in local storage, so it comes back when the dashboard is opened without one.
 */
@Component({
  selector: 'app-project-switcher',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  template: `
    <ix-select
      data-testid="project-switcher"
      [i18nPlaceholder]="'Select project'"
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

  constructor() {
    this.router.events
      .pipe(
        filter((e) => e instanceof NavigationEnd),
        startWith(null),
        takeUntilDestroyed(),
      )
      .subscribe(() => this.sync());
  }

  private known(id: string | null): id is string {
    return this.projects.projects().some((p) => p.id === id);
  }

  /** A project in the URL is remembered; a dashboard URL without one gets the remembered project. */
  private sync(): void {
    // Before the first navigation the router's URL is still `/`, whatever the address bar says.
    if (!this.router.navigated) return;
    const url = this.router.parseUrl(this.router.url);
    const id = url.queryParamMap.get('project');
    if (this.known(id)) return remember(id);
    const last = stored();
    const onDashboard = !url.root.children['primary']?.segments.length;
    if (id === null && onDashboard && this.known(last)) {
      url.queryParams = { ...url.queryParams, project: last };
      void this.router.navigateByUrl(url, { replaceUrl: true });
    }
  }

  protected selected(): string | undefined {
    const id = this.route.snapshot.queryParamMap.get('project') ?? stored();
    return this.known(id) ? id : undefined;
  }

  protected select(id: string | string[] | undefined): void {
    if (typeof id !== 'string' || !id) return;
    remember(id);
    void this.router.navigate([], { queryParams: { project: id }, queryParamsHandling: 'merge' });
  }

  protected create(): void {
    void this.router.navigate(['/projects'], { queryParams: { new: 1 } });
  }
}
