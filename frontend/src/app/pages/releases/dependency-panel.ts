import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  computed,
  effect,
  inject,
  input,
  output,
  signal,
  untracked,
} from '@angular/core';
import { RouterLink } from '@angular/router';
import { RELEASES_API } from '../../api/releases-api';
import { AppInput } from '../../shared/fields';
import { TagList } from '../../shared/tag-list';
import { ErrorState } from '../../states/error-state';
import { ReleaseDetailState } from './release-detail';
import { type DirectedLink, ReleaseLinks } from './release-links';
import { TruncatedNote } from './truncated-note';

/**
 * The releases before and after the open one (REQ-REL-008). Not a dialog: the table beside it
 * stays usable.
 */
@Component({
  selector: 'app-dependency-panel',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  imports: [AppInput, ErrorState, ReleaseLinks, RouterLink, TagList, TruncatedNote],
  host: { '(keydown.escape)': 'closed.emit()' },
  template: `
    <aside aria-labelledby="panel-title" data-testid="dependency-panel">
      <div class="head">
        <h2 id="panel-title">Dependencies</h2>
        <button
          type="button"
          data-testid="panel-close"
          aria-label="Close dependencies"
          (click)="closed.emit()"
        >
          <span aria-hidden="true">×</span>
        </button>
      </div>
      @if (state.error(); as e) {
        <app-error-state [title]="e.title" [traceId]="e.traceId" />
      } @else if (state.notFound()) {
        <p role="status">Release not found</p>
      } @else if (shown(); as d) {
        <p class="name">{{ d.release.serviceName }} {{ d.release.version }}</p>
        @if (d.release.archived) {
          <p class="state-badge state-none"><span aria-hidden="true">⊘</span>Withdrawn</p>
        }
        <dl>
          <div>
            <dd data-testid="count-upstream">{{ d.upstream.length }}</dd>
            <dt>Upstream</dt>
          </div>
          <div>
            <dd data-testid="count-downstream">{{ d.downstream.length }}</dd>
            <dt>Downstream</dt>
          </div>
          <div>
            <dd data-testid="count-risk">{{ atRisk() }}</dd>
            <dt>At risk</dt>
          </div>
        </dl>
        <app-truncated-note [detail]="d" />
        <app-input
          data-testid="panel-filter"
          label="Filter by name"
          [value]="filter()"
          (valueChange)="filter.set($event.detail)"
        />
        <h3>Upstream: this release needs</h3>
        <app-release-links
          [links]="upstream()"
          [today]="today()"
          [openRelease]="d.release.serviceName + ' ' + d.release.version"
        />
        <h3>Downstream: these need it</h3>
        <app-release-links
          [links]="downstream()"
          [today]="today()"
          [openRelease]="d.release.serviceName + ' ' + d.release.version"
        />
        <h3>Tags</h3>
        <app-tag-list [tags]="d.release.tags" />
        <a
          class="pill-link primary"
          [routerLink]="[]"
          [queryParams]="{ tab: 'graph', release: d.release.serviceVersionId }"
          queryParamsHandling="merge"
          >View in dependency graph</a
        >
        @if (canWrite()) {
          <a
            class="pill-link"
            data-testid="manage-dependencies"
            [routerLink]="[
              '/projects',
              d.release.projectId,
              'versions',
              d.release.serviceVersionId,
            ]"
            >Manage dependencies</a
          >
        }
      } @else {
        <p role="status">Loading</p>
      }
    </aside>
  `,
  styles: `
    :host {
      display: block;
      min-width: 0;
    }
    aside {
      padding: 16px 18px;
      border: 1px solid var(--cs-border);
      border-radius: 16px;
      overflow-wrap: anywhere;
    }
    .head {
      display: flex;
      justify-content: space-between;
      align-items: center;
    }
    h2 {
      margin: 0;
    }
    h3 {
      margin: 16px 0 6px;
      font-size: 14px !important;
    }
    button {
      border: 0;
      background: none;
      color: inherit;
      font-size: 22px;
      cursor: pointer;
    }
    .name {
      margin: 0 0 8px;
      font-size: 16px;
    }
    dl {
      display: flex;
      margin: 0 0 12px;
      border: 1px solid var(--cs-border);
      border-radius: 10px;
      text-align: center;
    }
    dl > div {
      flex: 1;
      padding: 8px 4px;
    }
    dl > div + div {
      border-inline-start: 1px solid var(--cs-border-soft);
    }
    dd {
      margin: 0;
      font-size: 18px;
      font-weight: 700;
    }
  `,
})
export class DependencyPanel {
  readonly releaseId = input.required<string>();
  readonly today = input.required<string>();
  readonly canWrite = input(false);
  /** Raised to read the release again. */
  readonly version = input(0);
  readonly closed = output<void>();

  protected readonly state = new ReleaseDetailState(inject(RELEASES_API));
  protected readonly filter = signal('');
  /** Never the links of another release than the chosen one. */
  protected readonly shown = computed(() => {
    const d = this.state.detail();
    return d?.release.serviceVersionId === this.releaseId() ? d : null;
  });
  protected readonly atRisk = computed(
    () => this.shown()?.upstream.filter((l) => l.state === 'atRisk').length ?? 0,
  );
  protected readonly upstream = computed(() => this.side('Upstream'));
  protected readonly downstream = computed(() => this.side('Downstream'));

  constructor() {
    effect(() => {
      const id = this.releaseId();
      this.version();
      untracked(() => {
        this.filter.set('');
        void this.state.load(id);
      });
    });
  }

  private side(direction: DirectedLink['direction']): DirectedLink[] {
    const d = this.shown();
    const text = this.filter().trim().toLowerCase();
    return ((direction === 'Upstream' ? d?.upstream : d?.downstream) ?? [])
      .filter((l) =>
        `${l.serviceVersion.serviceName} ${l.serviceVersion.version}`.toLowerCase().includes(text),
      )
      .map((link) => ({ direction, link }));
  }
}
