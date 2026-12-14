import { CUSTOM_ELEMENTS_SCHEMA, Component, OnInit, inject, signal } from '@angular/core';
import { ActivatedRoute, Router } from '@angular/router';
import { ApiError } from '../../api/api';
import { SCHEDULE_API, ScheduleEntryInfo, provideScheduleApi } from '../../api/schedule-api';
import { ErrorState } from '../../states/error-state';
import { stateLabel } from '../versions/versions.logic';
import {
  Column,
  Filters,
  LateFilter,
  StateFilter,
  ariaSort,
  checkRange,
  nextSort,
  queryFor,
  readQuery,
} from './schedule.logic';

/**
 * The release schedule as a table (T5.3): planned and actual stage dates in a
 * date range, sortable by column and filterable. Every control maps to one API
 * parameter and lives in the URL, so a view can be shared. Plain table markup
 * with iX controls (DESIGN.md): no other component library.
 */
@Component({
  selector: 'app-schedule-table',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideScheduleApi()],
  imports: [ErrorState],
  template: `
    <h1 class="ix-text-h1" data-testid="page-title">Releases</h1>

    <form
      class="filters"
      role="search"
      aria-label="Filter the schedule"
      (submit)="$event.preventDefault()"
    >
      <ix-input
        data-testid="filter-from"
        label="From"
        type="date"
        [value]="filters().from"
        (valueChange)="setRange($event.detail, filters().to)"
      ></ix-input>
      <ix-input
        data-testid="filter-to"
        label="To"
        type="date"
        [value]="filters().to"
        (valueChange)="setRange(filters().from, $event.detail)"
      ></ix-input>
      <ix-input
        data-testid="filter-q"
        label="Search"
        placeholder="Service, project, version or stage"
        [value]="filters().q"
        (valueChange)="search($event.detail)"
      ></ix-input>
      <ix-select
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
      </ix-select>
      <ix-select
        data-testid="filter-late"
        label="Late"
        [value]="filters().late || 'any'"
        (valueChange)="pickLate($event.detail)"
      >
        <ix-select-item label="Any" value="any" />
        <ix-select-item label="Late only" value="true" />
        <ix-select-item label="Not late" value="false" />
      </ix-select>
      <ix-checkbox
        data-testid="filter-archived"
        label="Include withdrawn versions"
        [checked]="filters().includeArchived"
        (checkedChange)="apply({ ...filters(), includeArchived: $event.detail })"
      ></ix-checkbox>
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
      <div class="scroll">
        <table class="table" data-testid="schedule-table">
          <caption class="visually-hidden">
            Planned and actual stage dates
          </caption>
          <thead>
            <tr>
              @for (c of columns; track c.key) {
                <th scope="col" [attr.aria-sort]="sortOf(c.key)">
                  <button
                    type="button"
                    class="sort"
                    [attr.data-testid]="'sort-' + c.key"
                    (click)="sortBy(c.key)"
                  >
                    {{ c.label }} {{ arrow(c.key) }}
                  </button>
                </th>
              }
              <th scope="col">State</th>
              <th scope="col">Late</th>
            </tr>
          </thead>
          <tbody>
            @for (e of items(); track e.serviceVersionId + e.stageId) {
              <tr data-testid="schedule-row">
                <td data-testid="row-date">{{ dateOf(e) }}</td>
                <td data-testid="row-service">{{ e.serviceName }}</td>
                <td data-testid="row-project">{{ e.projectName }}</td>
                <td>
                  <a
                    data-testid="row-version"
                    [href]="'/projects/' + e.projectId + '/versions/' + e.serviceVersionId"
                    (click)="open($event, e)"
                    >{{ e.version }}</a
                  >
                </td>
                <td data-testid="row-stage">{{ e.stageName }}</td>
                <td data-testid="row-state">{{ label(e.state) }}</td>
                <td data-testid="row-late">{{ e.late ? 'Late' : '' }}</td>
              </tr>
            }
          </tbody>
        </table>
      </div>
      @if (next()) {
        <ix-button variant="secondary" data-testid="more" (click)="more()">Show more</ix-button>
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
    .scroll {
      max-height: 70vh;
      overflow: auto;
      border: 1px solid var(--si-sys-color-border-3);
    }
    .table {
      width: 100%;
      border-collapse: collapse;
    }
    th,
    td {
      padding: var(--theme-space-3, 0.75rem) var(--theme-space-4, 1rem);
      text-align: start;
      border-bottom: 1px solid var(--si-sys-color-border-3);
    }
    thead th {
      position: sticky;
      top: 0;
      background: var(--tr-raised, var(--si-sys-color-background-1));
    }
    .sort {
      all: unset;
      cursor: pointer;
      font-weight: 600;
    }
    .sort:focus-visible {
      outline: 2px solid var(--si-sys-color-focus-border, currentColor);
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
export class ScheduleTable implements OnInit {
  private readonly api = inject(SCHEDULE_API);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);

  protected readonly columns: { key: Column; label: string }[] = [
    { key: 'date', label: 'Date' },
    { key: 'serviceName', label: 'Service' },
    { key: 'projectName', label: 'Project' },
    { key: 'version', label: 'Version' },
    { key: 'stage', label: 'Stage' },
  ];
  protected readonly filters = signal<Filters>(readQuery(new URLSearchParams(), new Date()));
  protected readonly items = signal<ScheduleEntryInfo[]>([]);
  protected readonly next = signal<string | undefined>(undefined);
  protected readonly loading = signal(true);
  protected readonly error = signal<ApiError | null>(null);
  protected readonly rangeError = signal<string | null>(null);
  protected readonly label = stateLabel;
  private timer: ReturnType<typeof setTimeout> | undefined;

  async ngOnInit(): Promise<void> {
    this.filters.set(readQuery(this.route.snapshot.queryParamMap, new Date()));
    await this.reload();
  }

  protected dateOf(e: ScheduleEntryInfo): string {
    return (e.state === 'released' ? e.actualAt?.slice(0, 10) : e.plannedDate) ?? '';
  }

  protected sortOf(column: Column): string {
    return ariaSort(this.filters().sort, column);
  }

  protected arrow(column: Column): string {
    const state = this.sortOf(column);
    return state === 'ascending' ? '▲' : state === 'descending' ? '▼' : '';
  }

  protected sortBy(column: Column): void {
    void this.apply({ ...this.filters(), sort: nextSort(this.filters().sort, column) });
  }

  protected open(event: Event, e: ScheduleEntryInfo): void {
    event.preventDefault();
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
