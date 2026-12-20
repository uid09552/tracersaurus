import { Injectable, inject } from '@angular/core';
import { Router, NavigationEnd } from '@angular/router';
import { filter } from 'rxjs';
import { ProjectsService } from './projects.service';

const STORAGE_KEY = 'tracersaurus.project';

function stored(): string | null {
  try {
    return localStorage.getItem(STORAGE_KEY);
  } catch {
    return null; // Storage can be blocked; the selection then works without memory.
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
 * The selected project is in the URL (`?project=`) so links can be shared, and in local
 * storage, so it comes back when the dashboard is opened without one.
 */
@Injectable({ providedIn: 'root' })
export class ProjectSelection {
  private readonly router = inject(Router);
  private readonly projects = inject(ProjectsService);

  /** Starts remembering the project of the URL. Call once. */
  start(): void {
    this.router.events.pipe(filter((e) => e instanceof NavigationEnd)).subscribe(() => this.sync());
    this.sync();
  }

  private known(id: string | null): id is string {
    return this.projects.projects().some((p) => p.id === id);
  }

  /** A project in the URL is remembered; a dashboard URL without one gets the remembered project. */
  sync(): void {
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

  /** The project in the URL, else the remembered one, when it exists. */
  selected(): string | undefined {
    const id = this.router.parseUrl(this.router.url).queryParamMap.get('project') ?? stored();
    return this.known(id) ? id : undefined;
  }

  select(id: string): void {
    if (!id) return;
    remember(id);
    void this.router.navigate([], { queryParams: { project: id }, queryParamsHandling: 'merge' });
  }

  create(): void {
    void this.router.navigate(['/projects'], { queryParams: { new: 1 } });
  }
}
