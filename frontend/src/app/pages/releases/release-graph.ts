import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  Injector,
  afterNextRender,
  computed,
  effect,
  inject,
  input,
  signal,
  untracked,
  viewChild,
} from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { ActivatedRoute, ParamMap, Router } from '@angular/router';
import { ApiError } from '../../api/api';
import { RELEASES_API } from '../../api/releases-api';
import { ErrorState } from '../../states/error-state';
import { GraphCanvas } from './graph-canvas';
import { Latest } from './latest';
import { ReleaseDetailState, asApiError } from './release-detail';
import { type DirectedLink, ReleaseLinks } from './release-links';
import { ReleasePicker } from './release-picker';
import { riskSentence } from './release.logic';
import { tabOf } from './releases-page.logic';
import { readFilters } from './releases-tab.logic';
import { checkRange } from './schedule.logic';
import { TruncatedNote } from './truncated-note';

/** The Dependency graph tab (REQ-REL-009). The chosen release is `release` in the address. */
@Component({
  selector: 'app-release-graph',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  imports: [ErrorState, GraphCanvas, ReleaseLinks, ReleasePicker, TruncatedNote],
  template: `
    <p role="status" class="sr-only" data-testid="graph-announce">{{ announce() }}</p>
    <app-release-picker [range]="range()" (picked)="choose($event)" />
    @if (listProblem(); as message) {
      <p role="alert" data-testid="error-range">{{ message }}</p>
    }
    @if (listError() ?? state.error(); as e) {
      <app-error-state [title]="e.title" [traceId]="e.traceId" />
    } @else if (state.notFound()) {
      <ix-empty-state data-testid="not-found" header="Release not found" />
    } @else if (empty()) {
      <ix-empty-state data-testid="empty-state" header="No releases in this time range" />
    } @else if (state.detail(); as d) {
      @if (risks()) {
        <p class="banner" role="note" data-testid="risk-banner">
          <span aria-hidden="true">⚠ </span>{{ risks() }}
        </p>
      }
      <app-truncated-note [detail]="d" />
      <app-graph-canvas [detail]="d" [today]="today" (chosen)="choose($event)" />
      @if (links().length === 0) {
        <p data-testid="no-links">No linked releases</p>
      } @else {
        <h2>Links as table</h2>
        <app-release-links
          layout="table"
          [links]="links()"
          [today]="today"
          [openRelease]="d.release.serviceName + ' ' + d.release.version"
        />
      }
    } @else if (!listProblem()) {
      <p role="status">Loading</p>
    }
  `,
  styles: `
    :host {
      display: block;
    }
    h2 {
      margin-block: 20px 0;
    }
    .banner {
      padding: 9px 14px;
      border: 2px solid var(--cs-warn-text);
      border-radius: 12px;
      background: var(--cs-warn-bg);
    }
  `,
})
export class ReleaseGraph {
  /** Raised by the page when something was saved. */
  readonly version = input(0);

  private readonly api = inject(RELEASES_API);
  private readonly router = inject(Router);
  private readonly injector = inject(Injector);
  protected readonly state = new ReleaseDetailState(this.api);
  protected readonly today = new Date().toISOString().slice(0, 10);
  protected readonly range = signal({ from: '', to: '' });
  protected readonly empty = signal(false);
  protected readonly listError = signal<ApiError | null>(null);
  protected readonly listProblem = signal<string | null>(null);
  protected readonly announce = signal('');
  private readonly canvas = viewChild(GraphCanvas);
  private readonly latest = new Latest();
  private params: ParamMap | null = null;
  private shownId = '';
  /** The first release of a range, kept so that the list is not read again for it. */
  private first: { range: string; id: string } | null = null;

  protected readonly risks = computed(() =>
    riskSentence(this.state.detail()?.upstream ?? [], this.today),
  );
  protected readonly links = computed<DirectedLink[]>(() => {
    const d = this.state.detail();
    return [
      ...(d?.upstream ?? []).map((link) => ({ direction: 'Upstream' as const, link })),
      ...(d?.downstream ?? []).map((link) => ({ direction: 'Downstream' as const, link })),
    ];
  });

  constructor() {
    inject(ActivatedRoute)
      .queryParamMap.pipe(takeUntilDestroyed())
      .subscribe((params) => {
        if (tabOf(params) !== 'graph') return;
        this.params = params;
        void this.load();
      });
    let initial = true;
    effect(() => {
      this.version();
      untracked(() => {
        this.first = null;
        if (!initial) void this.load();
        initial = false;
      });
    });
  }

  private async load(): Promise<void> {
    const current = this.latest.take();
    const { from, to } = readFilters(this.params!, new Date());
    this.range.set({ from, to });
    this.empty.set(false);
    this.listError.set(null);
    this.listProblem.set(checkRange(from, to));
    let id = this.params!.get('release') ?? '';
    if (!id) {
      if (this.listProblem()) return void this.state.load('');
      const range = `${from}/${to}`;
      if (this.first?.range !== range) {
        try {
          const page = await this.api.list({ from, to, sort: 'date' });
          if (!current()) return;
          this.first = { range, id: page.items[0]?.serviceVersionId ?? '' };
        } catch (e) {
          if (!current()) return;
          const error = asApiError(e);
          if (error.status === 422) {
            this.listProblem.set(
              'Too many releases to show. Choose a shorter range on the Releases tab.',
            );
          } else this.listError.set(error);
          return void this.state.load('');
        }
      }
      id = this.first.id;
      if (!id) {
        this.empty.set(true);
        return void this.state.load('');
      }
    }
    if (!(await this.state.load(id)) || !current()) return;
    this.show(id);
  }

  /** Another release than before: say so and go to it. */
  private show(id: string): void {
    const before = this.shownId;
    this.shownId = id;
    if (!before || before === id) return;
    const release = this.state.detail()!.release;
    this.announce.set(`Showing ${release.serviceName} ${release.version}`);
    afterNextRender(() => this.canvas()?.focus(), { injector: this.injector });
  }

  /** A new history entry, so Back returns. */
  protected choose(release: string): void {
    void this.router.navigate([], { queryParams: { release }, queryParamsHandling: 'merge' });
  }
}
