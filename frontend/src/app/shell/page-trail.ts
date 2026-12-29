import { Injectable, inject, signal } from '@angular/core';
import { Router } from '@angular/router';
import { type Crumb, breadcrumbsFor, detailCrumbs, trailOrigin } from './nav-model';

/** The breadcrumbs of pages that name what they show; the address alone cannot (REQ-NAV-008). */
@Injectable({ providedIn: 'root' })
export class PageTrail {
  private readonly router = inject(Router);
  private origin: string | null = null;
  private readonly shown = signal<{ path: string; crumbs: Crumb[] } | null>(null);

  /** Call while the page is being opened: it reads where the reader came from. */
  enter(): void {
    const previous = this.router.getCurrentNavigation()?.previousNavigation?.finalUrl?.toString();
    this.origin = trailOrigin(this.origin, previous ?? null);
  }

  /** The names are read: show the trail of the page at the last crumb. */
  show(service: Crumb, version?: Crumb): void {
    this.shown.set({
      path: (version ?? service).href,
      crumbs: detailCrumbs(this.origin, service, version),
    });
  }

  crumbsFor(url: string): Crumb[] {
    const shown = this.shown();
    return shown?.path === url.split(/[?#]/)[0] ? shown.crumbs : breadcrumbsFor(url);
  }
}
