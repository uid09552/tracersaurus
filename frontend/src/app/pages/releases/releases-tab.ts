import { DOCUMENT } from '@angular/common';
import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  DestroyRef,
  computed,
  effect,
  inject,
  input,
  output,
  signal,
  untracked,
} from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { ActivatedRoute, ParamMap, Router } from '@angular/router';
import { ApiError } from '../../api/api';
import type { ReleaseCounts, ReleaseSummary } from '../../api/generated/types.gen';
import { RELEASES_API } from '../../api/releases-api';
import { VERSIONS_API } from '../../api/versions-api';
import { SessionService } from '../../auth/session.service';
import { AppInput, AppSelect } from '../../shared/fields';
import { ProjectsService } from '../../shell/projects.service';
import { ErrorState } from '../../states/error-state';
import { DependencyPanel } from './dependency-panel';
import { ReleaseActions } from './release-actions';
import { Latest } from './latest';
import { asApiError } from './release-detail';
import { type ReleaseRow, rowOf } from './release-row';
import { tabOf } from './releases-page.logic';
import {
  type ReleaseFilters,
  apiQuery,
  filtersQuery,
  readFilters,
  totalOf,
} from './releases-tab.logic';
import { ReleasesTable } from './releases-table';
import { checkRange } from './schedule.logic';

const COUNTS = [
  { id: 'open', label: 'Open', note: 'not yet released', status: 'open', key: 'open' },
  {
    id: 'overdue',
    label: 'Overdue',
    note: 'a planned date has passed',
    status: 'overdue',
    key: 'overdue',
  },
  { id: 'due', label: 'Due in 7 days', note: 'next stage from today', status: '', key: 'dueSoon' },
  {
    id: 'released',
    label: 'Released',
    note: 'in this time range',
    status: 'released',
    key: 'released',
  },
] as const;

/** One row per release with four counts, filters and the side panel (REQ-REL-006). */
@Component({
  selector: 'app-releases-tab',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  imports: [AppInput, AppSelect, DependencyPanel, ErrorState, ReleaseActions, ReleasesTable],
  template: `
    @if (counts(); as c) {
      <div class="counts">
        @for (card of cards; track card.id) {
          @if (card.status) {
            <button
              type="button"
              class="count"
              [attr.data-testid]="'count-' + card.id"
              [attr.aria-pressed]="filters().status === card.status"
              (click)="toggleStatus(card.status)"
            >
              {{ card.label }} <strong>{{ c[card.key] }}</strong>
              <span class="weak">{{ card.note }}</span>
            </button>
          } @else {
            <div class="count" [attr.data-testid]="'count-' + card.id">
              {{ card.label }} <strong>{{ c[card.key] }}</strong>
              <span class="weak">{{ card.note }}</span>
            </div>
          }
        }
      </div>
    }

    <form
      class="filters"
      role="search"
      aria-label="Filter the releases"
      (submit)="$event.preventDefault()"
    >
      <app-input
        class="grow"
        data-testid="filter-q"
        label="Search"
        placeholder="Service, project or version"
        [value]="filters().q"
        (valueChange)="search($event.detail)"
      />
      <app-select
        data-testid="filter-project"
        label="Project"
        [value]="filters().project || 'all'"
        (valueChange)="pickProject($event.detail)"
      >
        <ix-select-item label="All" value="all" />
        @for (p of projects.projects(); track p.id) {
          <ix-select-item [label]="p.name" [value]="p.id" />
        }
      </app-select>
      <app-select
        data-testid="filter-stage"
        label="Stage"
        [disabled]="!filters().project"
        [value]="filters().stage || 'all'"
        (valueChange)="pickStage($event.detail)"
      >
        <ix-select-item [label]="filters().project ? 'All' : 'Choose a project'" value="all" />
        @for (s of stages(); track s.id) {
          <ix-select-item [label]="s.name" [value]="s.id" />
        }
      </app-select>
      <app-select
        data-testid="filter-status"
        label="Status"
        [value]="filters().status || 'any'"
        (valueChange)="pickStatus($event.detail)"
      >
        <ix-select-item label="Any" value="any" />
        <ix-select-item label="Open" value="open" />
        <ix-select-item label="Overdue" value="overdue" />
        <ix-select-item label="Released" value="released" />
      </app-select>
      <app-input
        data-testid="filter-from"
        label="From"
        type="date"
        [value]="filters().from"
        (valueChange)="setRange($event.detail, filters().to)"
      />
      <app-input
        data-testid="filter-to"
        label="To"
        type="date"
        [value]="filters().to"
        (valueChange)="setRange(filters().from, $event.detail)"
      />
    </form>

    @if (rangeError(); as message) {
      <p role="alert" data-testid="error-range">{{ message }}</p>
    }
    @if (restarted()) {
      <p role="status" data-testid="restarted">
        The list changed, so it starts again at the first page.
      </p>
    }

    <div class="cols" [class.with-panel]="!!releaseId()">
      <div class="list" [attr.aria-busy]="loading()">
        @if (error(); as e) {
          <app-error-state [title]="e.title" [traceId]="e.traceId" />
        } @else if (rangeError()) {
          <!-- Nothing: what was read is for another range. -->
        } @else if (!loading() && counts() && items().length === 0) {
          <ix-empty-state data-testid="empty-state" header="No releases in this time range" />
        } @else if (items().length > 0) {
          <p class="weak" role="status" data-testid="row-count">{{ countText() }}</p>
          <app-releases-table
            [rows]="rows()"
            [openId]="releaseId()"
            [sortColumn]="sortColumn()"
            [sortDescending]="sortDescending()"
            (sorted)="sortBy($event)"
            (service)="openService($event)"
            (version)="openVersion($event)"
            (dependencies)="openPanel($event.id)"
            (menu)="actions.open($event)"
          />
          @if (moreError(); as e) {
            <app-error-state [title]="e.title" [traceId]="e.traceId" />
          }
          @if (next()) {
            <ix-button variant="secondary" data-testid="more" (click)="more()">Show more</ix-button>
          }
        } @else {
          <p role="status">Loading</p>
        }
      </div>
      @if (releaseId(); as id) {
        <app-dependency-panel
          [releaseId]="id"
          [today]="today"
          [canWrite]="session.canWrite()"
          [version]="version() + saves()"
          (closed)="closePanel()"
        />
      }
    </div>
    <app-release-actions
      #actions
      [releases]="items()"
      (changed)="afterChange()"
      (dependencies)="openPanel($event)"
      (newRelease)="newRelease.emit($event)"
    />
  `,
  styleUrl: './releases-tab.scss',
})
export class ReleasesTab {
  /** Raised by the page when something was saved. */
  readonly version = input(0);
  /** A release of one service is to be added. */
  readonly newRelease = output<{ projectId: string; serviceId: string }>();
  /** Counts what was saved from a row menu, so an open panel reads again. */
  protected readonly saves = signal(0);

  private readonly api = inject(RELEASES_API);
  private readonly versionsApi = inject(VERSIONS_API);
  private readonly router = inject(Router);
  private readonly document = inject(DOCUMENT);
  protected readonly projects = inject(ProjectsService);
  protected readonly session = inject(SessionService);
  protected readonly cards = COUNTS;
  protected readonly today = new Date().toISOString().slice(0, 10);

  protected readonly filters = signal<ReleaseFilters>(
    readFilters(new URLSearchParams(), new Date()),
  );
  protected readonly releaseId = signal<string | null>(null);
  protected readonly items = signal<ReleaseSummary[]>([]);
  protected readonly rows = computed(() => this.items().map((r) => rowOf(r, this.today)));
  protected readonly counts = signal<ReleaseCounts | null>(null);
  protected readonly next = signal<string | undefined>(undefined);
  protected readonly loading = signal(true);
  protected readonly error = signal<ApiError | null>(null);
  protected readonly moreError = signal<ApiError | null>(null);
  protected readonly rangeError = signal<string | null>(null);
  protected readonly restarted = signal(false);
  protected readonly stages = signal<{ id: string; name: string }[]>([]);
  protected readonly sortColumn = computed(() => this.filters().order.replace(/^-/, ''));
  protected readonly sortDescending = computed(() => this.filters().order.startsWith('-'));
  protected readonly countText = computed(() => {
    const counts = this.counts();
    const shown = this.items().length;
    const total = counts ? totalOf(counts, this.filters().status) : shown;
    const noun = total === 1 ? 'release' : 'releases';
    return this.next() ? `${shown} of ${total} ${noun}` : `${shown} ${noun}`;
  });

  private readonly latest = new Latest();
  private readonly latestStages = new Latest();
  private loaded = '';
  private stagesOf = '';
  private loadingMore = false;
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor() {
    void this.projects.ensure();
    inject(ActivatedRoute)
      .queryParamMap.pipe(takeUntilDestroyed())
      .subscribe((params) => this.follow(params));
    let first = true;
    effect(() => {
      this.version();
      untracked(() => {
        if (!first) void this.reload();
        first = false;
      });
    });
    inject(DestroyRef).onDestroy(() => clearTimeout(this.timer));
  }

  /** The address is the truth: every filter and the open release come from it. */
  private follow(params: ParamMap): void {
    if (tabOf(params) !== 'releases') return;
    const filters = readFilters(params, new Date());
    this.filters.set(filters);
    this.releaseId.set(params.get('release'));
    void this.loadStages(filters.project);
    const problem = checkRange(filters.from, filters.to);
    this.rangeError.set(problem);
    const key = JSON.stringify(apiQuery(filters));
    if (problem || key === this.loaded) return;
    this.loaded = key;
    this.restarted.set(false);
    void this.reload();
  }

  private async loadStages(project: string): Promise<void> {
    if (project === this.stagesOf) return;
    this.stagesOf = project;
    const current = this.latestStages.take();
    this.stages.set([]);
    if (!project) return;
    try {
      const stages = await this.versionsApi.stages(project);
      if (current()) this.stages.set(stages);
    } catch {
      // The list still works without the stage filter; choosing the project again retries.
      if (current()) this.stagesOf = '';
    }
  }

  private async reload(): Promise<void> {
    const current = this.latest.take();
    this.loading.set(true);
    this.loadingMore = false;
    this.moreError.set(null);
    try {
      const page = await this.api.list(apiQuery(this.filters()));
      if (!current()) return;
      this.items.set(page.items);
      this.counts.set(page.counts);
      this.next.set(page.nextCursor);
      this.error.set(null);
    } catch (e) {
      if (!current()) return;
      const error = asApiError(e);
      this.items.set([]);
      this.counts.set(null);
      this.next.set(undefined);
      this.loaded = '';
      if (error.status === 422) {
        this.rangeError.set(
          'Too many releases or dates to show. Choose a shorter range or add a filter.',
        );
      } else this.error.set(error);
    } finally {
      if (current()) this.loading.set(false);
    }
  }

  protected async more(): Promise<void> {
    if (this.loading() || this.loadingMore) return;
    this.loadingMore = true;
    const current = this.latest.take();
    try {
      const page = await this.api.list(apiQuery(this.filters(), this.next()));
      if (!current()) return;
      this.items.update((all) => [...all, ...page.items]);
      this.counts.set(page.counts);
      this.next.set(page.nextCursor);
      this.moreError.set(null);
      this.loadingMore = false;
    } catch (e) {
      if (!current()) return;
      this.loadingMore = false;
      const error = asApiError(e);
      // A cursor expires with its filters and at midnight (UTC): start again.
      if (error.status === 400) {
        this.restarted.set(true);
        await this.reload();
      } else this.moreError.set(error);
    }
  }

  private navigate(queryParams: Record<string, string | null>): Promise<boolean> {
    return this.router.navigate([], {
      queryParams,
      queryParamsHandling: 'merge',
      replaceUrl: true,
    });
  }

  private apply(change: Partial<ReleaseFilters>): void {
    void this.navigate(filtersQuery({ ...this.filters(), ...change }, new Date()));
  }

  protected setRange(from: string, to: string): void {
    const problem = checkRange(from, to);
    this.rangeError.set(problem);
    if (problem) this.filters.update((f) => ({ ...f, from, to }));
    else this.apply({ from, to });
  }

  protected search(q: string): void {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.apply({ q }), 200);
  }

  protected pickProject(value: string | string[]): void {
    const project = one(value) === 'all' ? '' : one(value);
    if (project !== this.filters().project) this.apply({ project, stage: '' });
  }

  protected pickStage(value: string | string[]): void {
    const stage = one(value) === 'all' ? '' : one(value);
    if (stage !== this.filters().stage) this.apply({ stage });
  }

  protected pickStatus(value: string | string[]): void {
    const status = (one(value) === 'any' ? '' : one(value)) as ReleaseFilters['status'];
    if (status !== this.filters().status) this.apply({ status });
  }

  protected toggleStatus(status: ReleaseFilters['status']): void {
    this.apply({ status: this.filters().status === status ? '' : status });
  }

  protected sortBy(column: string): void {
    if (column !== 'date' && column !== 'serviceName') return;
    this.apply({ order: this.filters().order === column ? `-${column}` : column });
  }

  protected openService(row: ReleaseRow): void {
    void this.router.navigateByUrl(row.serviceHref);
  }

  protected openVersion(row: ReleaseRow): void {
    void this.router.navigate(['/projects', row.projectId, 'versions', row.id]);
  }

  protected afterChange(): void {
    this.saves.update((n) => n + 1);
    void this.reload();
  }

  protected openPanel(release: string): void {
    void this.navigate({ release });
  }

  /** Back to the row the panel was opened from. */
  protected closePanel(): void {
    const id = this.releaseId();
    void this.navigate({ release: null }).then(() =>
      this.document
        .querySelector<HTMLElement>(
          `[data-testid="open-dependencies"][data-release="${CSS.escape(id ?? '')}"] button`,
        )
        ?.focus(),
    );
  }
}

function one(value: string | string[]): string {
  return Array.isArray(value) ? (value[0] ?? '') : value;
}
