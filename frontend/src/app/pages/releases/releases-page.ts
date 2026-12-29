import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  ElementRef,
  inject,
  signal,
  viewChild,
} from '@angular/core';
import { takeUntilDestroyed, toSignal } from '@angular/core/rxjs-interop';
import { ActivatedRoute, Router } from '@angular/router';
import { map } from 'rxjs';
import { provideReleasesApi } from '../../api/releases-api';
import { provideTrainsApi } from '../../api/trains-api';
import { provideVersionsApi } from '../../api/versions-api';
import { SessionService } from '../../auth/session.service';
import { NewRelease } from './new-release';
import { ReleaseGraph } from './release-graph';
import { type Kept, type ReleasesTab as Tab, TABS, switchTab, tabOf } from './releases-page.logic';
import { ReleasesTab } from './releases-tab';
import { ScheduleTable } from './schedule-table';

/**
 * The Releases page: three tabs, kept in the URL (REQ-REL-005). The page writes `tab` into the
 * address on arrival and follows the address while it is open.
 */
@Component({
  selector: 'app-releases-page',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideReleasesApi(), provideTrainsApi(), provideVersionsApi()],
  imports: [NewRelease, ReleaseGraph, ReleasesTab, ScheduleTable],
  template: `
    <div class="head">
      <h1 class="ix-text-h1" data-testid="page-title">Releases</h1>
      @if (session.canWrite()) {
        <ix-button data-testid="new-release" (click)="form()?.open()">New release</ix-button>
      }
    </div>
    @if (session.canWrite()) {
      <app-new-release (saved)="version.set(version() + 1)" />
    }
    <div #list class="tabs" role="tablist" aria-label="Release views">
      @for (t of tabs; track t.id) {
        <button
          type="button"
          role="tab"
          [id]="'tab-' + t.id"
          [attr.data-testid]="'tab-' + t.id"
          [attr.aria-selected]="tab() === t.id"
          aria-controls="release-view"
          [tabindex]="tab() === t.id ? 0 : -1"
          (click)="select(t.id)"
          (keydown)="move($event)"
        >
          {{ t.label }}
        </button>
      }
    </div>
    <div id="release-view" role="tabpanel" [attr.aria-labelledby]="'tab-' + tab()">
      @switch (tab()) {
        @case ('releases') {
          <app-releases-tab [version]="version()" (newRelease)="form()?.open($event)" />
        }
        @case ('graph') {
          <app-release-graph [version]="version()" />
        }
        @case ('dates') {
          <app-schedule-table />
        }
      }
    </div>
  `,
  styles: `
    .head {
      display: flex;
      flex-wrap: wrap;
      justify-content: space-between;
      align-items: center;
      gap: 12px;
    }
    .tabs {
      display: flex;
      flex-wrap: wrap;
      margin-block: 10px 18px;
      border-bottom: 1px solid var(--cs-border);
    }
    [role='tab'] {
      padding: 8px 18px;
      border: 0;
      border-bottom: 3px solid transparent;
      background: none;
      color: var(--cs-secondary);
      font: inherit;
      font-weight: 700;
      cursor: pointer;
    }
    [role='tab'][aria-selected='true'] {
      border-color: var(--cs-accent);
      color: var(--cs-accent);
    }
    @media (max-width: 30rem) {
      [role='tab'] {
        padding-inline: 8px;
      }
    }
  `,
})
export class ReleasesPage {
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);
  protected readonly session = inject(SessionService);
  protected readonly tabs = TABS;
  protected readonly form = viewChild(NewRelease);
  private readonly list = viewChild.required<ElementRef<HTMLElement>>('list');
  protected readonly version = signal(0);
  protected readonly tab = toSignal(this.route.queryParamMap.pipe(map(tabOf)), {
    requireSync: true,
  });
  private kept: Kept = {};

  constructor() {
    this.route.queryParamMap.pipe(takeUntilDestroyed()).subscribe((params) => {
      const tab = tabOf(params);
      if (params.get('tab') === tab) return;
      void this.router.navigate([], {
        queryParams: { tab },
        queryParamsHandling: 'merge',
        replaceUrl: true,
      });
    });
  }

  /** A history entry per tab, so Back returns. */
  protected select(to: Tab): void {
    if (to === this.tab()) return;
    const current = this.router.parseUrl(this.router.url).queryParams as Record<string, string>;
    const next = switchTab(current, to, this.kept);
    this.kept = next.kept;
    void this.router.navigate([], { queryParams: next.params });
  }

  /** Arrows, Home and End move between the tabs and choose the one they reach. */
  protected move(event: KeyboardEvent): void {
    const at = TABS.findIndex((t) => t.id === this.tab());
    const to = {
      ArrowRight: (at + 1) % TABS.length,
      ArrowLeft: (at + TABS.length - 1) % TABS.length,
      Home: 0,
      End: TABS.length - 1,
    }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    this.list().nativeElement.querySelectorAll<HTMLElement>('[role="tab"]')[to].focus();
    this.select(TABS[to].id);
  }
}
