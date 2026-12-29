import { AppCheckbox, AppInput, AppSelect } from '../../shared/fields';
import { formatDate } from '../../shared/dates';
import { DataTable, TableColumn } from '../../shared/data-table';
import { AutoMore } from '../../shared/auto-more';
import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  OnDestroy,
  OnInit,
  computed,
  effect,
  inject,
  signal,
  untracked,
} from '@angular/core';
import { ActivatedRoute, ParamMap, Router } from '@angular/router';
import type { Subscription } from 'rxjs';
import { tabOf } from './releases-page.logic';
import { ApiError } from '../../api/api';
import { SCHEDULE_API, ScheduleEntryInfo, provideScheduleApi } from '../../api/schedule-api';
import { ErrorState } from '../../states/error-state';
import { rolledBackNote, statusLabel } from '../versions/versions.logic';
import { SPRINT_API, provideSprintApi } from '../../api/sprints-api';
import { SprintSchedules } from '../../api/sprint-schedules';
import { SprintStatus } from '../../shared/sprint-status';
import { sprintAt } from '../../shared/sprints';
import {
  Column,
  Filters,
  LateFilter,
  StateFilter,
  checkRange,
  nextSort,
  queryFor,
  readQuery,
} from './schedule.logic';

type Row = ScheduleEntryInfo & { id: string; sprint?: number };

function dateOf(e: ScheduleEntryInfo): string {
  return (e.state === 'released' ? e.actualAt?.slice(0, 10) : e.plannedDate) ?? '';
}

const asParams = (query: Record<string, string | null>) => ({
  get: (name: string) => query[name] ?? null,
});

/**
 * The release schedule as a table (T5.3): planned and actual stage dates in a
 * date range, sortable by column and filterable. Every control maps to one API
 * parameter and lives in the URL, so a view can be shared. Plain table markup
 * with iX controls (DESIGN.md): no other component library.
 */
@Component({
  selector: 'app-schedule-table',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideScheduleApi(), provideSprintApi()],
  imports: [AppCheckbox, AppInput, AppSelect, DataTable, AutoMore, ErrorState, SprintStatus],
  template: `
    <form
      class="filters"
      role="search"
      aria-label="Filter the schedule"
      (submit)="$event.preventDefault()"
    >
      <app-input
        data-testid="filter-from"
        label="From"
        type="date"
        [value]="filters().from"
        (valueChange)="setRange($event.detail, filters().to)"
      ></app-input>
      <app-input
        data-testid="filter-to"
        label="To"
        type="date"
        [value]="filters().to"
        (valueChange)="setRange(filters().from, $event.detail)"
      ></app-input>
      <app-input
        data-testid="filter-q"
        label="Search"
        placeholder="Service, project, version or stage"
        [value]="filters().q"
        (valueChange)="search($event.detail)"
      ></app-input>
      <app-select
        data-testid="filter-state"
        label="State"
        [value]="filters().state || 'any'"
        (valueChange)="pickState($event.detail)"
      >
        <ix-select-item label="Any" value="any" />
        <ix-select-item label="Not planned" value="notPlanned" />
        <ix-select-item label="Planned" value="planned" />
        <ix-select-item label="Released" value="released" />
        <ix-select-item label="Skipped" value="skipped" />
      </app-select>
      <app-select
        data-testid="filter-late"
        label="Late"
        [value]="filters().late || 'any'"
        (valueChange)="pickLate($event.detail)"
      >
        <ix-select-item label="Any" value="any" />
        <ix-select-item label="Late only" value="true" />
        <ix-select-item label="Not late" value="false" />
      </app-select>
      <app-checkbox
        data-testid="filter-archived"
        label="Include withdrawn versions"
        [checked]="filters().includeArchived"
        (checkedChange)="apply({ ...filters(), includeArchived: $event.detail })"
      ></app-checkbox>
    </form>
    @if (rangeError(); as message) {
      <p role="alert" data-testid="error-range">{{ message }}</p>
    }

    @if (error(); as e) {
      <app-error-state [title]="e.title" [traceId]="e.traceId" />
    } @else if (!loading() && !rangeError() && items().length === 0) {
      <ix-empty-state
        data-testid="empty-state"
        header="Nothing scheduled"
        subHeader="No stage has a planned date or a release in this range with these filters."
      ></ix-empty-state>
    } @else if (!rangeError()) {
      <p class="soft" role="status" data-testid="row-count">
        {{ items().length }} {{ items().length === 1 ? 'entry' : 'entries'
        }}{{ next() ? ' so far' : '' }}
      </p>
      <app-sprint-status [states]="sprints.states()" (retry)="sprints.retry($event)" />
      <app-data-table
        testid="schedule-table"
        ariaLabel="Planned and actual stage dates"
        [rows]="rows()"
        [columns]="columns"
        [sortColumn]="sortColumn()"
        [sortDescending]="sortDescending()"
        (sorted)="sortBy(asColumn($event))"
        (linked)="open($event.row)"
      />
      @if (next()) {
        <ix-button variant="secondary" data-testid="more" [appAutoMore]="next()" (click)="more()"
          >Show more</ix-button
        >
      }
    }
  `,
  styles: `
    .filters {
      display: flex;
      flex-wrap: wrap;
      align-items: flex-end;
      gap: var(--theme-space-3, 0.75rem);
      margin-block: var(--theme-space-4, 1rem);
    }
    .soft {
      color: var(--si-sys-color-text-weak);
    }
    .visually-hidden {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip-path: inset(50%);
    }
  `,
})
export class ScheduleTable implements OnInit, OnDestroy {
  protected readonly sprints = new SprintSchedules(inject(SPRINT_API));
  private readonly refreshSprints = () => this.sprints.refresh();
  protected readonly formatDate = formatDate;
  private readonly api = inject(SCHEDULE_API);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);

  protected readonly columns: TableColumn<Row>[] = (
    [
      {
        id: 'date',
        header: 'Date',
        sortable: true,
        testid: 'row-date',
        value: (e) => formatDate(dateOf(e)),
        sub: (e) => (e.sprint === undefined ? '' : `Sprint ${e.sprint}`),
      },
      {
        id: 'serviceName',
        header: 'Service',
        sortable: true,
        testid: 'row-service',
        value: (e) => e.serviceName,
      },
      {
        id: 'projectName',
        header: 'Project',
        sortable: true,
        testid: 'row-project',
        value: (e) => e.projectName,
      },
      {
        id: 'version',
        header: 'Version',
        sortable: true,
        testid: 'row-version',
        value: (e) => e.version,
        href: (e) => `/projects/${e.projectId}/versions/${e.serviceVersionId}`,
      },
      {
        id: 'stage',
        header: 'Stage',
        sortable: true,
        testid: 'row-stage',
        value: (e) => e.stageName,
      },
      { id: 'state', header: 'State', testid: 'row-state', value: statusLabel },
      { id: 'late', header: 'Late', testid: 'row-late', value: (e) => (e.late ? 'Late' : '') },
    ] satisfies TableColumn<Row>[]
  ).map((column) => ({ ...column, muted: rolledBackNote }));

  protected readonly filters = signal<Filters>(readQuery(new URLSearchParams(), new Date()));
  protected readonly items = signal<ScheduleEntryInfo[]>([]);
  protected readonly rows = computed<Row[]>(() => {
    const states = this.sprints.states();
    return this.items().map((e) => {
      const state = states.get(e.projectId);
      const date = dateOf(e);
      return {
        ...e,
        id: e.serviceVersionId + e.stageId,
        sprint: state?.status === 'ready' && date ? sprintAt(state.schedule, date) : undefined,
      };
    });
  });
  protected readonly next = signal<string | undefined>(undefined);
  protected readonly loading = signal(true);
  protected readonly error = signal<ApiError | null>(null);
  protected readonly rangeError = signal<string | null>(null);
  private timer: ReturnType<typeof setTimeout> | undefined;
  private followed: Subscription | undefined;

  constructor() {
    effect(() => {
      const projects = this.items().map((entry) => entry.projectId);
      untracked(() => this.sprints.sync(projects));
    });
  }

  async ngOnInit(): Promise<void> {
    window.addEventListener('focus', this.refreshSprints);
    window.addEventListener('tracersaurus:sprint-changed', this.refreshSprints);
    this.filters.set(readQuery(this.route.snapshot.queryParamMap, new Date()));
    // A link or Back can change the address while the page is open.
    this.followed = this.route.queryParamMap.subscribe((params) => this.follow(params));
    await this.reload();
  }

  private follow(params: ParamMap): void {
    if (tabOf(params) !== 'dates') return;
    const filters = readQuery(params, new Date());
    // Compared as the address means them: our own changes are already there.
    const shown = readQuery(asParams(queryFor(this.filters(), new Date())), new Date());
    if (JSON.stringify(filters) === JSON.stringify(shown)) return;
    this.filters.set(filters);
    void this.reload();
  }

  ngOnDestroy(): void {
    clearTimeout(this.timer);
    this.followed?.unsubscribe();
    window.removeEventListener('focus', this.refreshSprints);
    window.removeEventListener('tracersaurus:sprint-changed', this.refreshSprints);
    this.sprints.destroy();
  }

  protected readonly sortColumn = computed(() => this.filters().sort.replace(/^-/, ''));
  protected readonly sortDescending = computed(() => this.filters().sort.startsWith('-'));

  protected asColumn(id: string): Column {
    return (this.columns.find((c) => c.id === id)?.id ?? 'date') as Column;
  }

  protected sortBy(column: Column): void {
    void this.apply({ ...this.filters(), sort: nextSort(this.filters().sort, column) });
  }

  protected open(e: ScheduleEntryInfo): void {
    void this.router.navigate(['/projects', e.projectId, 'versions', e.serviceVersionId]);
  }

  protected setRange(from: string, to: string): void {
    void this.apply({ ...this.filters(), from, to });
  }

  protected search(text: string): void {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.apply({ ...this.filters(), q: text }), 200);
  }

  protected pickState(value: string | string[]): void {
    const v = Array.isArray(value) ? value[0] : value;
    const state = (v === 'any' ? '' : v) as StateFilter;
    if (state !== this.filters().state) void this.apply({ ...this.filters(), state });
  }

  protected pickLate(value: string | string[]): void {
    const v = Array.isArray(value) ? value[0] : value;
    const late = (v === 'any' ? '' : v) as LateFilter;
    if (late !== this.filters().late) void this.apply({ ...this.filters(), late });
  }

  protected async apply(filters: Filters): Promise<void> {
    this.filters.set(filters);
    await this.router.navigate([], {
      queryParams: queryFor(filters, new Date()),
      queryParamsHandling: 'merge',
      replaceUrl: true,
    });
    await this.reload();
  }

  private query(cursor?: string) {
    const f = this.filters();
    return {
      from: f.from,
      to: f.to,
      q: f.q.length >= 2 ? f.q : undefined,
      state: f.state,
      late: f.late === '' ? undefined : f.late === 'true',
      includeArchived: f.includeArchived,
      sort: f.sort,
      cursor,
    };
  }

  private async reload(): Promise<void> {
    const problem = checkRange(this.filters().from, this.filters().to);
    this.rangeError.set(problem);
    if (problem) return;
    this.loading.set(true);
    try {
      const page = await this.api.search(this.query());
      this.items.set(page.items);
      this.next.set(page.nextCursor);
      this.error.set(null);
    } catch (e) {
      this.items.set([]);
      this.next.set(undefined);
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    } finally {
      this.loading.set(false);
    }
  }

  protected async more(): Promise<void> {
    try {
      const page = await this.api.search(this.query(this.next()));
      this.items.update((all) => [...all, ...page.items]);
      this.next.set(page.nextCursor);
    } catch (e) {
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    }
  }
}
