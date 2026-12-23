import { AppCheckbox, AppInput, AppTextarea } from '../../shared/fields';
import { AppModal } from '../../shared/modal';
import { formatDate } from '../../shared/dates';
import { AutoMore } from '../../shared/auto-more';
import { DataTable, TableAction, TableColumn } from '../../shared/data-table';
import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  computed,
  ElementRef,
  OnInit,
  inject,
  signal,
} from '@angular/core';
import { ActivatedRoute, Router } from '@angular/router';
import { ApiError, FieldProblem, LabelInfo, PROJECTS_API, ProjectInfo } from '../../api/api';
import { SessionService } from '../../auth/session.service';
import { ErrorState } from '../../states/error-state';
import { ProjectsService } from '../../shell/projects.service';
import { Filters, fieldErrors, nextSort, parseLabels, queryFor, readQuery } from './projects.logic';

/** The two `ix-modal` methods the page calls. */
interface Modal {
  showModal(): Promise<void>;
  dismissModal(): Promise<void>;
}

/**
 * The project list (T2.3): search by name, label chips, create and edit
 * dialogs. It uses the iX web components directly, like the shell: the Angular
 * wrappers would land in the first bundle (DESIGN.md). The filters are in the URL so a link can be shared. The server
 * decides what is allowed; the UI only hides write controls from a viewer.
 */
@Component({
  selector: 'app-projects',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  imports: [AppCheckbox, AppInput, AppTextarea, AppModal, AutoMore, DataTable, ErrorState],
  template: `
    <h1 class="ix-text-h1" data-testid="page-title">Projects</h1>

    <div class="toolbar">
      <app-input
        data-testid="search"
        label="Search by name"
        placeholder="Name contains"
        [value]="filters().q"
        (valueChange)="search($event.detail)"
      ></app-input>
      <app-checkbox
        data-testid="show-archived"
        label="Show archived"
        [checked]="filters().archived"
        (checkedChange)="showArchived($event.detail)"
      ></app-checkbox>
      @if (session.canWrite()) {
        <ix-button data-testid="create-project" icon="plus" (click)="openCreate()"
          >New project</ix-button
        >
      }
    </div>

    @if (labels().length > 0 && !filters().archived) {
      <div class="chips" role="group" aria-label="Filter by label">
        @for (l of labels(); track l.label) {
          <ix-toggle-button
            [attr.data-testid]="'label-chip-' + l.label"
            [pressed]="filters().labels.includes(l.label)"
            (pressedChange)="toggle(l.label)"
            >{{ l.label }} ({{ l.count }})</ix-toggle-button
          >
        }
      </div>
    }

    @if (error(); as e) {
      <app-error-state [title]="e.title" [traceId]="e.traceId" />
    } @else if (!loading() && items().length === 0) {
      <ix-empty-state
        data-testid="empty-state"
        [header]="
          hasFilters()
            ? 'No project matches'
            : filters().archived
              ? 'No archived projects'
              : 'No projects yet'
        "
      ></ix-empty-state>
    } @else {
      <app-data-table
        testid="project-table"
        ariaLabel="Projects"
        [rows]="items()"
        [columns]="columns"
        [actions]="actions()"
        [sortColumn]="sortColumn()"
        [sortDescending]="sortDescending()"
        (sorted)="sortBy(asColumn($event))"
        (opened)="open($event)"
        (acted)="act($event.row, $event.action)"
      />
      @if (next()) {
        <ix-button variant="secondary" data-testid="more" [appAutoMore]="next()" (click)="more()"
          >Show more</ix-button
        >
      }
    }

    <app-modal
      size="720"
      #dialog
      data-testid="project-dialog"
      (dialogClose)="closed()"
      (dialogDismiss)="closed()"
    >
      <ix-modal-header>{{ editing() ? 'Edit project' : 'New project' }}</ix-modal-header>
      <ix-modal-content>
        <div class="project-fields">
          @if (errors()['form']; as message) {
            <p role="alert" data-testid="error-form">{{ message }}</p>
          }
          <app-input
            data-testid="project-name"
            label="Name"
            [value]="name"
            (valueChange)="name = $event.detail"
            [invalidText]="errors()['name']"
            [invalid]="!!errors()['name']"
          ></app-input>
          @if (errors()['name']; as message) {
            <p data-testid="error-name">{{ message }}</p>
          }
          <app-textarea
            data-testid="project-description"
            label="Description"
            [value]="description"
            (valueChange)="description = $event.detail"
          ></app-textarea>
          <app-input
            data-testid="project-labels"
            label="Labels"
            helperText="Separate with commas: lowercase letters, digits, dots, dashes"
            [value]="labelText"
            (valueChange)="labelText = $event.detail"
            [invalid]="!!errors()['labels']"
          ></app-input>
          @if (errors()['labels']; as message) {
            <p data-testid="error-labels">{{ message }}</p>
          }
          @if (editing()) {
            <app-checkbox
              data-testid="project-archived"
              label="Archived"
              [checked]="archived"
              (checkedChange)="archived = $event.detail"
            ></app-checkbox>
          }
        </div>
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" (click)="dialog.dismissModal()">Cancel</ix-button>
        <ix-button data-testid="save-project" [disabled]="saving()" (click)="save()"
          >Save</ix-button
        >
      </ix-modal-footer>
    </app-modal>

    <app-modal
      size="720"
      #remover
      data-testid="delete-dialog"
      (dialogClose)="removing.set(null)"
      (dialogDismiss)="removing.set(null)"
    >
      <ix-modal-header>Delete {{ removing()?.name }}</ix-modal-header>
      <ix-modal-content>
        <div class="project-fields">
          <p>
            Deleting removes the project with its services, versions, release history, release
            trains and SBOMs. This cannot be undone.
            @if (removing() && !removing()!.archived) {
              Archiving only hides it and can be restored.
            }
          </p>
          <app-input
            data-testid="delete-name"
            label="Type the project name to confirm"
            [value]="typed()"
            (valueChange)="typed.set($event.detail)"
          ></app-input>
          @if (removeError(); as message) {
            <p role="alert" data-testid="delete-error">{{ message }}</p>
          }
        </div>
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" data-testid="delete-cancel" (click)="closeRemover()"
          >Cancel</ix-button
        >
        @if (removing() && !removing()!.archived) {
          <ix-button
            variant="secondary"
            data-testid="archive-instead"
            [disabled]="saving()"
            (click)="archiveInstead()"
            >Archive instead</ix-button
          >
        }
        <ix-button
          variant="danger-primary"
          data-testid="confirm-delete"
          [disabled]="saving() || typed() !== removing()?.name"
          (click)="remove()"
          >Delete permanently</ix-button
        >
      </ix-modal-footer>
    </app-modal>
  `,
  styles: `
    .toolbar {
      display: flex;
      flex-wrap: wrap;
      align-items: flex-end;
      gap: var(--theme-space-4, 1rem);
      margin-block: var(--theme-space-4, 1rem);
    }
    .chips {
      display: flex;
      flex-wrap: wrap;
      gap: var(--theme-space-2, 0.5rem);
      margin-bottom: var(--theme-space-4, 1rem);
    }
    .soft {
      color: var(--si-sys-color-text-weak);
    }
    .actions,
    .labels {
      display: flex;
      flex-wrap: wrap;
      gap: var(--theme-space-2, 0.5rem);
    }
    .end .actions {
      justify-content: flex-end;
      flex-wrap: nowrap;
    }
    .project-table-scroll {
      max-height: none;
    }
    .project-fields {
      display: grid;
      gap: var(--si-sys-sizing-spacing-y-40);
    }
    .project-fields ix-input,
    .project-fields ix-textarea {
      display: block;
      width: 100%;
      min-width: 0;
    }
    .project-fields p {
      margin: 0;
    }
    .label {
      color: var(--si-sys-color-text-weak);
    }
  `,
})
export class Projects implements OnInit {
  protected readonly formatDate = formatDate;
  private readonly api = inject(PROJECTS_API);
  private readonly router = inject(Router);
  private readonly route = inject(ActivatedRoute);
  private readonly shared = inject(ProjectsService);
  protected readonly session = inject(SessionService);

  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  private readonly dialogRef = () =>
    this.host.nativeElement.querySelector('[data-modal-id="project-dialog"]') as unknown as Modal;
  private readonly removerRef = () =>
    this.host.nativeElement.querySelector('[data-modal-id="delete-dialog"]') as unknown as Modal;

  protected readonly removing = signal<ProjectInfo | null>(null);
  protected readonly typed = signal('');
  protected readonly removeError = signal('');

  protected readonly filters = signal<Filters>({
    q: '',
    labels: [],
    sort: 'name',
    archived: false,
  });
  protected readonly items = signal<ProjectInfo[]>([]);
  protected readonly labels = signal<LabelInfo[]>([]);
  protected readonly next = signal<string | undefined>(undefined);
  protected readonly loading = signal(true);
  protected readonly error = signal<ApiError | null>(null);
  protected readonly editing = signal<ProjectInfo | null>(null);
  protected readonly errors = signal<Record<string, string>>({});
  protected readonly saving = signal(false);

  protected name = '';
  protected description = '';
  protected labelText = '';
  protected archived = false;
  private openingEdit = false;
  private etag = '';
  private timer: ReturnType<typeof setTimeout> | undefined;

  protected hasFilters(): boolean {
    const f = this.filters();
    return f.q !== '' || f.labels.length > 0;
  }

  async ngOnInit(): Promise<void> {
    this.filters.set(readQuery(this.route.snapshot.queryParamMap));
    await Promise.all([this.reload(), this.loadLabels()]);
    // `?new=1` (the shell's button) opens the form. The parameter is removed
    // again, so the next click changes the URL and opens it once more.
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

  protected readonly columns: TableColumn<ProjectInfo>[] = [
    {
      id: 'name',
      header: 'Name',
      sortable: true,
      bold: true,
      opens: true,
      textTestid: 'project-name-text',
      value: (p) => p.name,
      sub: (p) => p.description ?? '',
    },
    { id: 'labels', header: 'Labels', value: () => '', badges: (p) => p.labels },
    {
      id: 'createdAt',
      header: 'Created',
      sortable: true,
      value: (p) => formatDate(p.audit.createdAt),
    },
  ];
  protected readonly actions = computed<TableAction<ProjectInfo>[]>(() => {
    if (this.filters().archived) return this.archiveActions();
    return [
      {
        id: 'open-project',
        label: 'Open dashboard',
        icon: 'angle-right',
        name: (p) => `Open ${p.name} dashboard`,
      },
      {
        id: 'project-settings',
        label: 'Stages and services',
        icon: 'settings',
        name: (p) => `Stages and services for ${p.name}`,
      },
      ...(this.session.canWrite()
        ? [
            {
              id: 'edit-project',
              label: 'Edit',
              icon: 'edit',
              name: (p: ProjectInfo) => `Edit ${p.name}`,
            },
            this.deleteAction(),
          ]
        : []),
    ];
  });

  private deleteAction(): TableAction<ProjectInfo> {
    return {
      id: 'delete-project',
      label: 'Delete',
      icon: 'remove',
      name: (p) => `Delete ${p.name}`,
    };
  }

  private archiveActions(): TableAction<ProjectInfo>[] {
    if (!this.session.canWrite()) return [];
    const restore: TableAction<ProjectInfo> = {
      id: 'restore-project',
      label: 'Restore',
      icon: 'undo',
      name: (p) => `Restore ${p.name}`,
    };
    return [restore, this.deleteAction()];
  }
  protected readonly sortColumn = computed(() => this.filters().sort.replace(/^-/, ''));
  protected readonly sortDescending = computed(() => this.filters().sort.startsWith('-'));

  protected asColumn(id: string): 'name' | 'createdAt' {
    return id === 'createdAt' ? 'createdAt' : 'name';
  }

  protected sortBy(column: 'name' | 'createdAt'): void {
    void this.apply({ ...this.filters(), sort: nextSort(this.filters().sort, column) });
  }

  protected act(project: ProjectInfo, action: string): void {
    if (action === 'open-project') this.open(project);
    else if (action === 'project-settings') this.settings(project);
    else if (action === 'delete-project') this.openRemover(project);
    else if (action === 'restore-project') void this.setArchived(project, false);
    else void this.openEdit(project);
  }

  protected showArchived(archived: boolean): void {
    if (archived !== this.filters().archived) void this.apply({ ...this.filters(), archived });
  }

  private async setArchived(project: ProjectInfo, archived: boolean): Promise<boolean> {
    try {
      const { etag } = await this.api.get(project.id);
      await this.api.update(project.id, etag, { archived });
      await this.refresh();
      return true;
    } catch (e) {
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
      return false;
    }
  }

  private async refresh(): Promise<void> {
    await Promise.all([this.reload(), this.loadLabels(), this.shared.load()]);
  }

  private openRemover(project: ProjectInfo): void {
    this.removing.set(project);
    this.typed.set('');
    this.removeError.set('');
    void this.removerRef().showModal();
  }

  protected closeRemover(): void {
    void this.removerRef().dismissModal();
    this.removing.set(null);
  }

  protected async archiveInstead(): Promise<void> {
    const project = this.removing();
    if (!project) return;
    this.saving.set(true);
    this.closeRemover();
    await this.setArchived(project, true);
    this.saving.set(false);
  }

  /** The API only deletes archived projects, so an active one is archived first. */
  protected async remove(): Promise<void> {
    const project = this.removing();
    if (!project || this.typed() !== project.name) return;
    this.saving.set(true);
    this.removeError.set('');
    try {
      let { etag, project: fresh } = await this.api.get(project.id);
      if (!fresh.archived) {
        await this.api.update(project.id, etag, { archived: true });
        ({ etag, project: fresh } = await this.api.get(project.id));
        this.removing.set(fresh);
      }
      await this.api.delete(project.id, etag);
      this.closeRemover();
    } catch (e) {
      const problem = e instanceof ApiError ? e : new ApiError(0, 'Request failed');
      this.removeError.set(
        `${problem.detail ?? problem.title}${this.removing()?.archived ? '. The project is archived.' : ''}`,
      );
    } finally {
      await this.refresh();
      this.saving.set(false);
    }
  }

  private async loadLabels(): Promise<void> {
    try {
      this.labels.set(await this.api.labels());
    } catch {
      this.labels.set([]);
    }
  }

  private async reload(): Promise<void> {
    this.loading.set(true);
    try {
      const page = await this.api.search(this.filters());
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
      const page = await this.api.search({ ...this.filters(), cursor: this.next() });
      this.items.update((all) => [...all, ...page.items]);
      this.next.set(page.nextCursor);
    } catch (e) {
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    }
  }

  private async apply(filters: Filters): Promise<void> {
    this.filters.set(filters);
    await this.router.navigate([], {
      queryParams: queryFor(filters),
      queryParamsHandling: 'merge',
      replaceUrl: true,
    });
    await this.reload();
  }

  protected search(text: string): void {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.apply({ ...this.filters(), q: text }), 200);
  }

  protected toggle(label: string): void {
    const current = this.filters().labels;
    const labels = current.includes(label)
      ? current.filter((l) => l !== label)
      : [...current, label];
    void this.apply({ ...this.filters(), labels });
  }

  protected open(project: ProjectInfo): void {
    if (project.archived) return;
    void this.router.navigate(['/'], {
      queryParams: { project: project.id },
    });
  }

  protected settings(project: ProjectInfo): void {
    void this.router.navigate(['/projects', project.id]);
  }

  protected openCreate(): void {
    this.editing.set(null);
    this.name = '';
    this.description = '';
    this.labelText = '';
    this.archived = false;
    this.errors.set({});
    void this.dialogRef().showModal();
  }

  protected async openEdit(project: ProjectInfo): Promise<void> {
    if (this.openingEdit) return;
    this.openingEdit = true;
    try {
      const { project: fresh, etag } = await this.api.get(project.id);
      this.etag = etag;
      this.editing.set(fresh);
      this.name = fresh.name;
      this.description = fresh.description ?? '';
      this.labelText = fresh.labels.join(', ');
      this.archived = fresh.archived;
      this.errors.set({});
      void this.dialogRef().showModal();
    } catch (e) {
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    } finally {
      this.openingEdit = false;
    }
  }

  protected closed(): void {
    this.errors.set({});
  }

  protected async save(): Promise<void> {
    this.saving.set(true);
    this.errors.set({});
    const body = {
      name: this.name,
      description: this.description,
      labels: parseLabels(this.labelText),
    };
    try {
      const current = this.editing();
      if (current) {
        await this.api.update(current.id, this.etag, { ...body, archived: this.archived });
      } else {
        await this.api.create(body);
      }
      await this.dialogRef().dismissModal();
      await this.refresh();
    } catch (e) {
      const problem = e instanceof ApiError ? e : new ApiError(0, 'Request failed');
      const fields: FieldProblem[] = problem.errors.length
        ? problem.errors
        : [{ pointer: '', message: problem.detail ?? problem.title }];
      this.errors.set(fieldErrors(fields));
    } finally {
      this.saving.set(false);
    }
  }
}
