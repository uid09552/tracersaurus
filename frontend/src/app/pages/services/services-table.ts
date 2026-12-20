import { formatDate } from '../../shared/dates';
import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  ElementRef,
  OnInit,
  computed,
  inject,
  signal,
  viewChild,
} from '@angular/core';
import { SessionService } from '../../auth/session.service';
import { AutoMore } from '../../shared/auto-more';
import { ConfirmDialog } from '../../shared/confirm-dialog';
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

/** Rows added to the table at a time. */
const RENDER_STEP = 100;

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
  imports: [AutoMore, ConfirmDialog, ErrorState],
  template: `
    <div class="title-row">
      <h1 class="ix-text-h1" data-testid="page-title">Services</h1>
      @if (session.canWrite() && projects().length > 0) {
        <ix-button icon="plus" data-testid="new-service" (click)="openCreate()"
          >New service</ix-button
        >
      }
    </div>
    @if (failure(); as message) {
      <p role="alert" data-testid="service-failure">{{ message }}</p>
    }
    @if (deleted(); as d) {
      <p class="deleted" role="status">
        Service {{ d.name }} was deleted.
        <ix-button variant="secondary" outline data-testid="undo-delete" (click)="undo(d)"
          >Undo</ix-button
        >
      </p>
    }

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
        @if (rows().length > shown()) {
          , {{ shown() }} shown
        }
      </p>
      @if (cut()) {
        <p role="status" class="soft" data-testid="cut">
          Not every project or service was read. Narrow the filter by project.
        </p>
      }
      <div class="table-scroll" tabindex="0" role="region" aria-label="Services table">
        <table class="table" data-testid="services-table">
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
              @if (session.canWrite()) {
                <th scope="col">Actions</th>
              }
            </tr>
          </thead>
          <tbody>
            @for (r of shownRows(); track r.id) {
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
                <td>{{ formatDate(r.createdAt) }}</td>
                <td>{{ r.tags }}</td>
                <td>{{ r.description }}</td>
                @if (session.canWrite()) {
                  <td class="row-actions">
                    <ix-button
                      variant="secondary"
                      outline
                      data-testid="edit-service"
                      (click)="edit(r)"
                      >Edit</ix-button
                    >
                    @if (!r.archived) {
                      <ix-button
                        variant="secondary"
                        outline
                        data-testid="delete-service"
                        (click)="remove(r)"
                        >Delete</ix-button
                      >
                    }
                  </td>
                }
              </tr>
            }
          </tbody>
        </table>
        <!-- Inside the scroll box: the next rows load when the user reaches the end of the table,
             not whenever the page has room below it. -->
        @if (rows().length > shown()) {
          <div class="more-row">
            <ix-button
              variant="secondary"
              data-testid="more"
              [appAutoMore]="'' + shown()"
              (click)="showMore()"
              >Show more</ix-button
            >
          </div>
        }
      </div>
    }

    <ix-modal size="720" #dialog data-testid="new-service-dialog">
      <ix-modal-header>New service</ix-modal-header>
      <ix-modal-content>
        @if (createError(); as message) {
          <p role="alert" data-testid="new-service-error">{{ message }}</p>
        }
        <div class="fields">
          <ix-select
            label="Project"
            [value]="newProject"
            (valueChange)="newProject = one($event.detail)"
          >
            @for (p of projects(); track p.id) {
              <ix-select-item [label]="p.name" [value]="p.id" />
            }
          </ix-select>
          <ix-input
            data-testid="new-service-name"
            label="Name"
            [value]="newName"
            (valueChange)="newName = $event.detail"
          ></ix-input>
          <ix-textarea
            [textareaRows]="5"
            [textareaWidth]="'100%'"
            label="Description"
            [value]="newDescription"
            (valueChange)="newDescription = $event.detail"
          ></ix-textarea>
        </div>
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" (click)="dialog.dismissModal()">Cancel</ix-button>
        <ix-button data-testid="save-new-service" [disabled]="saving()" (click)="create()"
          >Create</ix-button
        >
      </ix-modal-footer>
    </ix-modal>
    <app-confirm-dialog />
  `,
  styles: `
    .title-row {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      justify-content: space-between;
      gap: var(--theme-space-3, 0.75rem);
    }
    .row-actions {
      display: flex;
      gap: var(--theme-space-2, 0.5rem);
    }
    .deleted {
      display: flex;
      align-items: center;
      gap: var(--theme-space-3, 0.75rem);
    }
    .more-row {
      display: flex;
      justify-content: center;
      padding: var(--theme-space-3, 0.75rem);
    }
    .fields {
      display: flex;
      flex-direction: column;
      gap: var(--theme-space-3, 0.75rem);
    }
    .filters {
      display: flex;
      flex-wrap: wrap;
      align-items: flex-end;
      gap: var(--theme-space-3, 0.75rem);
      margin-block: var(--theme-space-4, 1rem);
    }
    tr.archived td {
      color: var(--si-sys-color-text-weak);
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
  protected readonly formatDate = formatDate;
  private readonly api = inject(SERVICES_TABLE_API);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);
  protected readonly session = inject(SessionService);
  private readonly confirm = viewChild.required(ConfirmDialog);
  private readonly dialog =
    viewChild.required<
      ElementRef<HTMLElement & { showModal(): void; dismissModal(): Promise<void> }>
    >('dialog');
  protected readonly failure = signal('');
  protected readonly createError = signal('');
  protected readonly saving = signal(false);
  protected readonly deleted = signal<ServiceRow | null>(null);
  protected newProject = '';
  protected newName = '';
  protected newDescription = '';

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
  /** Rows in the DOM: the table fills up as the reader scrolls, so 1000s of rows stay fast. */
  protected readonly shown = signal(RENDER_STEP);
  protected readonly shownRows = computed(() => this.rows().slice(0, this.shown()));
  private timer: ReturnType<typeof setTimeout> | undefined;

  async ngOnInit(): Promise<void> {
    this.filters.set(readQuery(this.route.snapshot.queryParamMap));
    await this.load();
  }

  private async load(): Promise<void> {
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

  protected showMore(): void {
    this.shown.update((n) => n + RENDER_STEP);
  }

  protected one(value: string | string[]): string {
    return Array.isArray(value) ? (value[0] ?? '') : value;
  }

  private reason(e: unknown): string {
    if (!(e instanceof ApiError)) return 'Request failed';
    return e.errors[0]?.message ?? e.detail ?? e.title;
  }

  protected openCreate(): void {
    this.newProject = this.filters().project || (this.projects()[0]?.id ?? '');
    this.newName = '';
    this.newDescription = '';
    this.createError.set('');
    this.dialog().nativeElement.showModal();
  }

  protected async create(): Promise<void> {
    this.saving.set(true);
    this.createError.set('');
    try {
      await this.api.create(this.newProject, {
        name: this.newName,
        ...(this.newDescription ? { description: this.newDescription } : {}),
      });
      await this.dialog().nativeElement.dismissModal();
      await this.load();
    } catch (e) {
      this.createError.set(this.reason(e));
    } finally {
      this.saving.set(false);
    }
  }

  protected edit(row: ServiceRow): void {
    void this.router.navigate(['/projects', row.projectId, 'services', row.id]);
  }

  protected async remove(row: ServiceRow): Promise<void> {
    const yes = await this.confirm().ask(
      'Delete service',
      `Delete the service ${row.name}? It is archived: its versions and history are kept.`,
    );
    if (yes) await this.setArchived(row, true);
  }

  protected undo(row: ServiceRow): Promise<void> {
    return this.setArchived(row, false);
  }

  private async setArchived(row: ServiceRow, archived: boolean): Promise<void> {
    this.failure.set('');
    try {
      await this.api.setArchived(row.id, archived);
      this.deleted.set(archived ? row : null);
      await this.load();
    } catch (e) {
      this.failure.set(this.reason(e));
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
    this.shown.set(RENDER_STEP);
    await this.router.navigate([], {
      queryParams: queryFor(filters),
      queryParamsHandling: 'merge',
      replaceUrl: true,
    });
  }
}
