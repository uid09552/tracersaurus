import { AppCheckbox, AppInput, AppSelect, AppTextarea } from '../../shared/fields';
import { AppModal } from '../../shared/modal';
import { tagViews } from '../../shared/tags';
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
import { DataTable, TableAction, TableColumn } from '../../shared/data-table';
import { ConfirmDialog } from '../../shared/confirm-dialog';
import { ActivatedRoute, Router } from '@angular/router';
import { ApiError } from '../../api/api';
import { SERVICES_TABLE_API, provideServicesTableApi } from '../../api/services-table-api';
import { ErrorState } from '../../states/error-state';
import {
  Column,
  Filters,
  ServiceRow,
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
  imports: [
    AppCheckbox,
    AppInput,
    AppSelect,
    AppTextarea,
    AppModal,
    AutoMore,
    ConfirmDialog,
    DataTable,
    ErrorState,
  ],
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
      <app-input
        data-testid="filter-q"
        label="Filter"
        placeholder="Any column"
        [value]="filters().q"
        (valueChange)="search($event.detail)"
      ></app-input>
      <app-select
        data-testid="filter-project"
        label="Project"
        [value]="filters().project || 'all'"
        (valueChange)="pickProject($event.detail)"
      >
        <ix-select-item label="All projects" value="all" />
        @for (p of projects(); track p.id) {
          <ix-select-item [label]="p.name" [value]="p.id" />
        }
      </app-select>
      <app-checkbox
        data-testid="filter-archived"
        label="Include archived"
        [checked]="filters().includeArchived"
        (checkedChange)="apply({ ...filters(), includeArchived: $event.detail })"
      ></app-checkbox>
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
      <app-data-table
        testid="services-table"
        ariaLabel="Services of all projects"
        empty="No services"
        [rows]="shownRows()"
        [columns]="columns"
        [actions]="session.canWrite() ? actions : []"
        [sortColumn]="sortColumn()"
        [sortDescending]="sortDescending()"
        (sorted)="sortBy(asColumn($event))"
        (linked)="follow($event.row, $event.column)"
        (acted)="act($event.row, $event.action)"
        (tagged)="search($event)"
      >
        <!-- At the end of the table: the next rows load when the reader reaches it, not
             whenever the page has room below it. -->
        <div data-table-footer>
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
      </app-data-table>
    }

    <app-modal size="720" #dialog data-testid="new-service-dialog">
      <ix-modal-header>New service</ix-modal-header>
      <ix-modal-content>
        @if (createError(); as message) {
          <p role="alert" data-testid="new-service-error">{{ message }}</p>
        }
        <div class="fields">
          <app-select
            label="Project"
            [value]="newProject"
            (valueChange)="newProject = one($event.detail)"
          >
            @for (p of projects(); track p.id) {
              <ix-select-item [label]="p.name" [value]="p.id" />
            }
          </app-select>
          <app-input
            data-testid="new-service-name"
            label="Name"
            [value]="newName"
            (valueChange)="newName = $event.detail"
          ></app-input>
          <app-textarea
            label="Description"
            [value]="newDescription"
            (valueChange)="newDescription = $event.detail"
          ></app-textarea>
        </div>
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" (click)="dialog.dismissModal()">Cancel</ix-button>
        <ix-button data-testid="save-new-service" [disabled]="saving()" (click)="create()"
          >Create</ix-button
        >
      </ix-modal-footer>
    </app-modal>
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
    .flag,
    .soft {
      color: var(--si-sys-color-text-weak);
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

  protected readonly columns: TableColumn<ServiceRow>[] = [
    {
      id: 'name',
      header: 'Service',
      sortable: true,
      testid: 'service-name',
      value: (r) => r.name,
      href: (r) => `/projects/${r.projectId}/services/${r.id}`,
      note: (r) => (r.archived ? 'archived' : ''),
      detail: (r) => r.description,
    },
    {
      id: 'project',
      header: 'Project',
      sortable: true,
      testid: 'project-link',
      value: (r) => r.projectName,
      href: (r) => `/projects/${r.projectId}`,
    },
    {
      id: 'latestVersion',
      header: 'Latest version',
      sortable: true,
      value: (r) => r.latestVersion,
    },
    {
      id: 'stages',
      header: 'In stages',
      testid: 'service-stages',
      // Empty until the board of the project is read, so nothing is claimed early.
      value: (r) => this.inStages()[r.id] ?? (this.unread().has(r.projectId) ? 'unavailable' : ''),
    },
    {
      id: 'tags',
      header: 'Tags',
      testid: 'service-tags',
      value: (r) => r.tags,
      tags: (r) =>
        tagViews(r.tagMap).map((t) => ({
          label: t.label,
          href: t.href,
          choose: `${t.key}=${t.value}`,
        })),
    },
  ];
  protected readonly actions: TableAction<ServiceRow>[] = [
    { id: 'edit', label: 'Edit', icon: 'edit' },
    { id: 'delete', label: 'Delete', icon: 'remove', visible: (r) => !r.archived },
  ];
  private readonly inStages = signal<Record<string, string>>({});
  private readonly unread = signal<Set<string>>(new Set());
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
  protected readonly shownRows = computed(() => {
    this.inStages();
    this.unread();
    return this.rows().slice(0, this.shown());
  });
  private timer: ReturnType<typeof setTimeout> | undefined;

  async ngOnInit(): Promise<void> {
    this.filters.set(readQuery(this.route.snapshot.queryParamMap));
    await this.load();
    // `?new=1` (the global search) opens the form. The parameter is removed
    // again, so the same command opens it once more.
    this.route.queryParamMap.subscribe((params) => {
      if (!params.get('new')) return;
      if (this.session.canWrite()) this.openCreate();
      void this.router.navigate([], {
        queryParams: { new: null },
        queryParamsHandling: 'merge',
        replaceUrl: true,
      });
    });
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
          tagMap: s.tags ?? {},
          latestVersion: s.latestVersion ?? '',
          archived: s.archived,
          createdAt: s.audit.createdAt.slice(0, 10),
        })),
      );
      this.projects.set(result.projects);
      this.cut.set(result.cut);
      void this.loadStages(result.projects);
    } catch (e) {
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    } finally {
      this.loading.set(false);
    }
  }

  /** One staging board per project, a few at a time; a failed one is said, not left empty. */
  private async loadStages(projects: readonly { id: string }[]): Promise<void> {
    for (let at = 0; at < projects.length; at += 5) {
      await Promise.all(
        projects.slice(at, at + 5).map(async ({ id }) => {
          try {
            const found = await this.api.stages(id);
            this.inStages.update((all) => ({ ...all, ...found }));
          } catch {
            this.unread.update((all) => new Set(all).add(id));
          }
        }),
      );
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

  protected readonly sortColumn = computed(() => this.filters().sort.replace(/^-/, ''));
  protected readonly sortDescending = computed(() => this.filters().sort.startsWith('-'));

  protected asColumn(id: string): Column {
    return (this.columns.find((c) => c.id === id)?.id ?? 'name') as Column;
  }

  protected sortBy(column: Column): void {
    void this.apply({ ...this.filters(), sort: nextSort(this.filters().sort, column) });
  }

  protected follow(row: ServiceRow, column: string): void {
    void this.router.navigate(
      column === 'project'
        ? ['/projects', row.projectId]
        : ['/projects', row.projectId, 'services', row.id],
    );
  }

  protected act(row: ServiceRow, action: string): void {
    if (action === 'edit') this.edit(row);
    else void this.remove(row);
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
