import { formatDate } from '../../shared/dates';
import { AutoMore } from '../../shared/auto-more';
import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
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
import {
  Filters,
  ariaSort,
  fieldErrors,
  nextSort,
  parseLabels,
  queryFor,
  readQuery,
} from './projects.logic';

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
  imports: [AutoMore, ErrorState],
  template: `
    <h1 class="ix-text-h1" data-testid="page-title">Projects</h1>

    <div class="toolbar">
      <ix-input
        data-testid="search"
        label="Search by name"
        placeholder="Name contains"
        [value]="filters().q"
        (valueChange)="search($event.detail)"
      ></ix-input>
      @if (session.canWrite()) {
        <ix-button data-testid="create-project" icon="plus" (click)="openCreate()"
          >New project</ix-button
        >
      }
    </div>

    @if (labels().length > 0) {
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
        [header]="hasFilters() ? 'No project matches' : 'No projects yet'"
      ></ix-empty-state>
    } @else {
      <div
        class="table-scroll project-table-scroll"
        tabindex="0"
        role="region"
        aria-label="Projects table"
      >
        <table class="table" data-testid="project-table">
          <thead>
            <tr>
              <th scope="col" [attr.aria-sort]="sortOf('name')">
                <button type="button" class="sort" data-testid="sort-name" (click)="sortBy('name')">
                  Name {{ arrow('name') }}
                </button>
              </th>
              <th scope="col">Labels</th>
              <th scope="col" [attr.aria-sort]="sortOf('createdAt')">
                <button
                  type="button"
                  class="sort"
                  data-testid="sort-created"
                  (click)="sortBy('createdAt')"
                >
                  Created {{ arrow('createdAt') }}
                </button>
              </th>
              <th scope="col" class="end">Actions</th>
            </tr>
          </thead>
          <tbody>
            @for (p of items(); track p.id) {
              <tr data-testid="project-row" (dblclick)="open(p)">
                <td>
                  <strong data-testid="project-name-text">{{ p.name }}</strong>
                  @if (p.description) {
                    <div class="soft">{{ p.description }}</div>
                  }
                </td>
                <td>
                  <div class="labels">
                    @for (l of p.labels; track l) {
                      <span class="label">{{ l }}</span>
                    }
                  </div>
                </td>
                <td>{{ formatDate(p.audit.createdAt) }}</td>
                <td class="end" (dblclick)="$event.stopPropagation()">
                  <div class="actions">
                    <ix-icon-button
                      variant="secondary"
                      size="16"
                      icon="arrow-right"
                      [id]="'project-open-' + p.id"
                      [attr.aria-label]="'Open ' + p.name + ' dashboard'"
                      data-testid="open-project"
                      (click)="open(p)"
                    ></ix-icon-button>
                    <ix-tooltip
                      [attr.for]="'#project-open-' + p.id"
                      [attr.aria-label]="'Open ' + p.name + ' dashboard'"
                      >Open {{ p.name }} dashboard</ix-tooltip
                    >
                    <ix-icon-button
                      variant="secondary"
                      size="16"
                      icon="cogwheel"
                      [id]="'project-settings-' + p.id"
                      [attr.aria-label]="'Stages and services for ' + p.name"
                      data-testid="project-settings"
                      (click)="settings(p)"
                    ></ix-icon-button>
                    <ix-tooltip
                      [attr.for]="'#project-settings-' + p.id"
                      [attr.aria-label]="'Stages and services for ' + p.name"
                      >Stages and services for {{ p.name }}</ix-tooltip
                    >
                    @if (session.canWrite()) {
                      <ix-icon-button
                        variant="secondary"
                        size="16"
                        icon="pen"
                        [id]="'project-edit-' + p.id"
                        [attr.aria-label]="'Edit ' + p.name"
                        data-testid="edit-project"
                        (click)="openEdit(p, $event)"
                      ></ix-icon-button>
                      <ix-tooltip
                        [attr.for]="'#project-edit-' + p.id"
                        [attr.aria-label]="'Edit ' + p.name"
                        >Edit {{ p.name }}</ix-tooltip
                      >
                    }
                  </div>
                </td>
              </tr>
            }
          </tbody>
        </table>
      </div>
      @if (next()) {
        <ix-button variant="secondary" data-testid="more" [appAutoMore]="next()" (click)="more()"
          >Show more</ix-button
        >
      }
    }

    <ix-modal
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
          <ix-input
            data-testid="project-name"
            label="Name"
            [value]="name"
            (valueChange)="name = $event.detail"
            [invalidText]="errors()['name']"
            [class.ix-invalid]="!!errors()['name']"
          ></ix-input>
          @if (errors()['name']; as message) {
            <p data-testid="error-name">{{ message }}</p>
          }
          <ix-textarea
            [textareaRows]="5"
            [textareaWidth]="'100%'"
            data-testid="project-description"
            label="Description"
            textarea-width="100%"
            [value]="description"
            (valueChange)="description = $event.detail"
          ></ix-textarea>
          <ix-input
            data-testid="project-labels"
            label="Labels"
            helper-text="Separate with commas: lowercase letters, digits, dots, dashes"
            [value]="labelText"
            (valueChange)="labelText = $event.detail"
            [class.ix-invalid]="!!errors()['labels']"
          ></ix-input>
          @if (errors()['labels']; as message) {
            <p data-testid="error-labels">{{ message }}</p>
          }
          @if (editing()) {
            <ix-checkbox
              data-testid="project-archived"
              label="Archived"
              [checked]="archived"
              (checkedChange)="archived = $event.detail"
            ></ix-checkbox>
          }
        </div>
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" (click)="dialog.dismissModal()">Cancel</ix-button>
        <ix-button data-testid="save-project" [disabled]="saving()" (click)="save()"
          >Save</ix-button
        >
      </ix-modal-footer>
    </ix-modal>
  `,
  styles: `
    .toolbar {
      display: flex;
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
    this.host.nativeElement.querySelector('ix-modal') as unknown as Modal;

  protected readonly filters = signal<Filters>({ q: '', labels: [], sort: 'name' });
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

  protected sortOf(column: 'name' | 'createdAt'): string {
    return ariaSort(this.filters().sort, column);
  }

  protected arrow(column: 'name' | 'createdAt'): string {
    const state = this.sortOf(column);
    return state === 'ascending' ? '▲' : state === 'descending' ? '▼' : '';
  }

  protected sortBy(column: 'name' | 'createdAt'): void {
    void this.apply({ ...this.filters(), sort: nextSort(this.filters().sort, column) });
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

  protected async openEdit(project: ProjectInfo, event: MouseEvent): Promise<void> {
    if (event.detail > 1 || this.openingEdit) return;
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
      await Promise.all([this.reload(), this.loadLabels(), this.shared.load()]);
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
