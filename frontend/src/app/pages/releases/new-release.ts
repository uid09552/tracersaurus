import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  inject,
  output,
  signal,
  viewChild,
} from '@angular/core';
import { TRAINS_API } from '../../api/trains-api';
import { VERSIONS_API } from '../../api/versions-api';
import { AppSelect } from '../../shared/fields';
import { AppModal } from '../../shared/modal';
import { ProjectSelection } from '../../shell/project-selection';
import { ProjectsService } from '../../shell/projects.service';
import { fieldErrors } from '../projects/projects.logic';
import { Latest } from './latest';
import { asApiError } from './release-detail';
import { ReleaseFields } from './release-fields';
import {
  EMPTY_RELEASE,
  type ReleaseDraft,
  releaseProblems,
  saveRelease,
} from './release-form.logic';

type Choice = { id: string; name: string };

/** "New release": the calendar's release form in its own dialog. Only shown to role `user`. */
@Component({
  selector: 'app-new-release',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  imports: [AppModal, AppSelect, ReleaseFields],
  template: `
    <p role="status" class="sr-only" data-testid="release-saved">{{ done() }}</p>
    <app-modal #dialog data-testid="new-release-dialog">
      <ix-modal-header>New release</ix-modal-header>
      <ix-modal-content>
        <div class="form">
          @if (errors()['form']; as message) {
            <p role="alert" data-testid="edit-error">{{ message }}</p>
          }
          <app-select
            data-testid="edit-project"
            label="Project"
            i18nPlaceholder="Choose a project"
            [value]="draft().projectId"
            (valueChange)="pickProject($event.detail)"
          >
            @for (p of projects.projects(); track p.id) {
              <ix-select-item [label]="p.name" [value]="p.id" />
            }
          </app-select>
          @if (errors()['projectId']; as message) {
            <p role="alert">{{ message }}</p>
          }
          <app-release-fields
            [draft]="draft()"
            [services]="services()"
            [stages]="stages()"
            [trains]="trains()"
            [errors]="errors()"
            (changed)="set($event.field, $event.value)"
          />
        </div>
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" data-testid="edit-cancel" (click)="dialog.dismissModal()"
          >Cancel</ix-button
        >
        <ix-button data-testid="edit-save" [disabled]="busy()" (click)="save()">Save</ix-button>
      </ix-modal-footer>
    </app-modal>
  `,
  styles: `
    .form {
      display: grid;
      gap: 0.75rem;
    }
    .form p {
      margin: 0;
      color: var(--cs-err-text);
    }
  `,
})
export class NewRelease {
  readonly saved = output<void>();

  private readonly versionsApi = inject(VERSIONS_API);
  private readonly trainsApi = inject(TRAINS_API);
  private readonly selection = inject(ProjectSelection);
  protected readonly projects = inject(ProjectsService);
  private readonly dialog = viewChild.required<AppModal>('dialog');

  protected readonly draft = signal<ReleaseDraft>(EMPTY_RELEASE);
  protected readonly errors = signal<Record<string, string>>({});
  protected readonly services = signal<Choice[]>([]);
  protected readonly stages = signal<Choice[]>([]);
  protected readonly trains = signal<Choice[]>([]);
  protected readonly busy = signal(false);
  protected readonly done = signal('');
  private readonly latest = new Latest();
  private key = '';

  async open(preset?: { projectId: string; serviceId: string }): Promise<void> {
    await this.projects.ensure();
    const all = this.projects.projects();
    const projectId = this.selection.selected() ?? (all.length === 1 ? all[0].id : '');
    this.draft.set({ ...EMPTY_RELEASE, projectId, ...preset });
    this.errors.set({});
    this.done.set('');
    this.busy.set(false);
    this.key = crypto.randomUUID();
    void this.dialog().showModal();
    await this.loadProject(this.draft().projectId);
  }

  protected set(field: keyof ReleaseDraft, value: string): void {
    this.draft.update((d) => ({ ...d, [field]: value }));
  }

  protected pickProject(value: string | string[]): void {
    const projectId = Array.isArray(value) ? (value[0] ?? '') : value;
    if (projectId === this.draft().projectId) return;
    this.draft.update((d) => ({ ...d, projectId, serviceId: '', stageId: '', trainId: '' }));
    void this.loadProject(projectId);
  }

  private async loadProject(projectId: string): Promise<void> {
    const current = this.latest.take();
    this.services.set([]);
    this.stages.set([]);
    this.trains.set([]);
    if (!projectId) return;
    try {
      const [services, stages, trains] = await Promise.all([
        this.trainsApi.services(projectId),
        this.versionsApi.stages(projectId),
        this.trainsApi.trains(projectId, { includeArchived: false }),
      ]);
      if (!current()) return;
      this.services.set(services);
      this.stages.set(stages);
      this.trains.set(trains.items);
    } catch (e) {
      if (current()) this.errors.set({ form: asApiError(e).title });
    }
  }

  protected async save(): Promise<void> {
    if (this.busy()) return;
    const problems = releaseProblems(this.draft(), true);
    this.errors.set(problems);
    if (Object.keys(problems).length > 0) return;
    this.busy.set(true);
    try {
      const apis = { versions: this.versionsApi, trains: this.trainsApi };
      const text = await saveRelease(apis, this.draft(), this.key);
      await this.dialog().dismissModal();
      this.done.set(text);
      this.saved.emit();
    } catch (e) {
      const error = asApiError(e);
      const fields = fieldErrors(error.errors);
      const known = ['version', 'stageId', 'plannedDate', 'actualAt'];
      const shown: Record<string, string> = {};
      for (const [field, message] of Object.entries(fields)) {
        shown[known.includes(field) ? field : 'form'] ??= message;
      }
      this.errors.set(
        Object.keys(shown).length > 0 ? shown : { form: error.detail ?? error.title },
      );
    } finally {
      this.busy.set(false);
    }
  }
}
