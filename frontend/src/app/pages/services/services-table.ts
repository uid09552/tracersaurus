import { CUSTOM_ELEMENTS_SCHEMA, Component, OnInit, computed, inject, signal } from '@angular/core';
import { ActivatedRoute, Router } from '@angular/router';
import { ApiError } from '../../api/api';
import { SERVICES_TABLE_API, provideServicesTableApi } from '../../api/services-table-api';
import { ErrorState } from '../../states/error-state';
import {
  Column,
  Filters,
  ServiceRow,
  ariaSort,
  nextSort,
  queryFor,
  readQuery,
  tagText,
  visibleRows,
} from './services.logic';

/**
 * Every service of the tenant as one dense, spreadsheet-like table: sticky
 * header, sortable columns, a text filter over all columns, a project filter.
 * The dashboard is the central screen; this page is the plain list behind
 * the "Services" menu item. The filters live in the URL.
 */
@Component({
  selector: 'app-services-table',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideServicesTableApi()],
  imports: [ErrorState],
  template: `
    <h1 class="ix-text-h1" data-testid="page-title">Services</h1>

    <form
      class="filters"
      role="search"
      aria-label="Filter the services"
      (submit)="$event.preventDefault()"
    >
      <ix-input
        data-testid="filter-q"
        label="Filter"
        placeholder="Any column"
        [value]="filters().q"
        (valueChange)="search($event.detail)"
      ></ix-input>
      <ix-select
        data-testid="filter-project"
        label="Project"
        [value]="filters().project || 'all'"
        (valueChange)="pickProject($event.detail)"
      >
        <ix-select-item label="All projects" value="all" />
        @for (p of projects(); track p.id) {
          <ix-select-item [label]="p.name" [value]="p.id" />
        }
      </ix-select>
      <ix-checkbox
        data-testid="filter-archived"
        label="Include archived"
        [checked]="filters().includeArchived"
        (checkedChange)="apply({ ...filters(), includeArchived: $event.detail })"
      ></ix-checkbox>
    </form>

    @if (error(); as e) {
      <app-error-state [title]="e.title" [traceId]="e.traceId" />
    } @else if (!loading() && rows().length === 0) {
      <ix-empty-state
        data-testid="empty-state"
        header="No services"
        subHeader="No service matches these filters."
      ></ix-empty-state>
    } @else {
      <p class="soft" role="status" data-testid="row-count">
        {{ rows().length }} of {{ total() }} services
      </p>
      @if (cut()) {
        <p role="status" class="soft" data-testid="cut">
          Not every project or service was read. Narrow the filter by project.
        </p>
      }
      <div class="sheet" tabindex="0" role="region" aria-label="Services table">
        <table data-testid="services-table">
          <caption class="visually-hidden">
            Services of all projects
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
              <th scope="col">Tags</th>
              <th scope="col">Description</th>
            </tr>
          </thead>
          <tbody>
            @for (r of rows(); track r.id) {
              <tr data-testid="service-row" [class.archived]="r.archived">
                <td>
                  <a
                    data-testid="service-name"
                    [href]="'/projects/' + r.projectId + '/services/' + r.id"
                    (click)="go($event, ['/projects', r.projectId, 'services', r.id])"
                    >{{ r.name }}</a
                  >
                  @if (r.archived) {
                    <span class="flag">archived</span>
                  }
                </td>
                <td>
                  <a
                    data-testid="project-link"
                    [href]="'/projects/' + r.projectId"
                    (click)="go($event, ['/projects', r.projectId])"
                    >{{ r.projectName }}</a
                  >
                </td>
                <td>{{ r.latestVersion }}</td>
                <td class="mono">{{ r.purl }}</td>
                <td>{{ r.createdAt }}</td>
                <td>{{ r.tags }}</td>
                <td>{{ r.description }}</td>
              </tr>
            }
          </tbody>
        </table>
      </div>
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
    .sheet {
      max-height: 75vh;
      overflow: auto;
      border: 1px solid var(--si-sys-color-border-3);
    }
    table {
      width: 100%;
      border-collapse: collapse;
      font-size: var(--theme-font-size-small, 0.875rem);
    }
    th,
    td {
      padding: var(--theme-space-1, 0.25rem) var(--theme-space-3, 0.75rem);
      text-align: start;
      white-space: nowrap;
      border: 1px solid var(--si-sys-color-border-3);
    }
    td:nth-child(n + 6) {
      white-space: normal;
      min-width: 12rem;
    }
    thead th {
      position: sticky;
      top: 0;
      background: var(--tr-raised, var(--si-sys-color-background-1));
    }
    tbody tr:nth-child(even) {
      background: var(--si-sys-color-background-2, transparent);
    }
    tbody tr:hover {
      background: var(--si-sys-color-background-hover, var(--si-sys-color-background-2));
    }
    tr.archived td {
      color: var(--si-sys-color-text-weak);
    }
    .sort {
      all: unset;
      cursor: pointer;
      font-weight: 600;
    }
    .sort:focus-visible {
      outline: 2px solid var(--si-sys-color-focus-border, currentColor);
    }
    .mono {
      font-family: var(--theme-font-family-mono, monospace);
    }
    .flag,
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
export class ServicesTable implements OnInit {
  private readonly api = inject(SERVICES_TABLE_API);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);

  protected readonly columns: { key: Column; label: string }[] = [
    { key: 'name', label: 'Service' },
    { key: 'project', label: 'Project' },
    { key: 'latestVersion', label: 'Latest version' },
    { key: 'purl', label: 'Purl' },
    { key: 'createdAt', label: 'Created' },
  ];
  protected readonly filters = signal<Filters>(readQuery(new URLSearchParams()));
  protected readonly all = signal<ServiceRow[]>([]);
  protected readonly projects = signal<{ id: string; name: string }[]>([]);
  protected readonly cut = signal(false);
  protected readonly loading = signal(true);
  protected readonly error = signal<ApiError | null>(null);
  /** Services that count at all: archived ones only when asked for. */
  protected readonly total = computed(
    () => this.all().filter((r) => this.filters().includeArchived || !r.archived).length,
  );
  protected readonly rows = computed(() => visibleRows(this.all(), this.filters()));
  private timer: ReturnType<typeof setTimeout> | undefined;

  async ngOnInit(): Promise<void> {
    this.filters.set(readQuery(this.route.snapshot.queryParamMap));
    try {
      const result = await this.api.load();
      this.all.set(
        result.items.map((s) => ({
          id: s.id,
          projectId: s.projectId,
          projectName: s.projectName,
          name: s.name,
          description: s.description ?? '',
          purl: s.purl ?? '',
          tags: tagText(s.tags),
          latestVersion: s.latestVersion ?? '',
          archived: s.archived,
          createdAt: s.audit.createdAt.slice(0, 10),
        })),
      );
      this.projects.set(result.projects);
      this.cut.set(result.cut);
    } catch (e) {
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    } finally {
      this.loading.set(false);
    }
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

  protected search(text: string): void {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.apply({ ...this.filters(), q: text }), 200);
  }

  protected pickProject(value: string | string[]): void {
    const v = Array.isArray(value) ? value[0] : value;
    const project = v === 'all' ? '' : v;
    if (project !== this.filters().project) void this.apply({ ...this.filters(), project });
  }

  protected go(event: Event, commands: string[]): void {
    event.preventDefault();
    void this.router.navigate(commands);
  }

  protected async apply(filters: Filters): Promise<void> {
    this.filters.set(filters);
    await this.router.navigate([], {
      queryParams: queryFor(filters),
      queryParamsHandling: 'merge',
      replaceUrl: true,
    });
  }
}
