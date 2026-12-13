import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  ElementRef,
  OnInit,
  inject,
  signal,
} from '@angular/core';
import { ActivatedRoute, Router } from '@angular/router';
import { provideSettingsApi } from '../../api/settings-api';
import { ApiError, FieldProblem, SETTINGS_API, ServiceInfo, StageInfo } from '../../api/api';
import { SessionService } from '../../auth/session.service';
import { ErrorState } from '../../states/error-state';
import { fieldErrors } from '../projects/projects.logic';
import { move } from './settings.logic';

interface Modal {
  showModal(): Promise<void>;
  dismissModal(): Promise<void>;
}

/**
 * Project settings (T3.4): the stages of a project (reorder by dragging or with
 * the buttons, release-of-record, rename, archive) and its services. It uses
 * the iX web components directly, like the other pages (DESIGN.md). The server
 * decides what is allowed; the UI only hides write controls from a viewer.
 */
@Component({
  selector: 'app-project-settings',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideSettingsApi()],
  imports: [ErrorState],
  template: `
    <a href="/projects" class="back" (click)="back($event)">All projects</a>
    <h1 class="ix-text-h1" data-testid="settings-title">{{ title() }}</h1>

    @if (error(); as e) {
      <app-error-state [title]="e.title" [traceId]="e.traceId" />
    } @else {
      <section aria-labelledby="stages-heading">
        <div class="head">
          <h2 id="stages-heading" class="ix-text-h2">Stages</h2>
          @if (session.canWrite()) {
            <ix-button data-testid="add-stage" icon="plus" (click)="openStage(null)"
              >Add stage</ix-button
            >
          }
        </div>
        @if (session.canWrite()) {
          <p class="hint">Drag a stage to reorder it, or use the Up and Down buttons.</p>
        }
        <ul class="list" data-testid="stage-list">
          @for (s of stages(); track s.id; let i = $index; let last = $last) {
            <li
              class="row"
              data-testid="stage-row"
              [attr.draggable]="session.canWrite() ? 'true' : null"
              (dragstart)="dragFrom = i"
              (dragover)="$event.preventDefault()"
              (drop)="drop($event, i)"
            >
              <div>
                <strong data-testid="stage-name">{{ s.name }}</strong>
                @if (s.releaseOfRecord) {
                  <span class="badge" data-testid="release-badge">Release of record</span>
                }
              </div>
              @if (session.canWrite()) {
                <div class="actions">
                  <ix-button
                    variant="secondary"
                    data-testid="move-up"
                    [disabled]="i === 0"
                    (click)="shift(i, -1)"
                    >Up</ix-button
                  >
                  <ix-button
                    variant="secondary"
                    data-testid="move-down"
                    [disabled]="last"
                    (click)="shift(i, 1)"
                    >Down</ix-button
                  >
                  <ix-button variant="secondary" data-testid="rename-stage" (click)="openStage(s)"
                    >Rename</ix-button
                  >
                  <ix-button
                    variant="secondary"
                    data-testid="set-release"
                    [disabled]="s.releaseOfRecord"
                    (click)="setRelease(s)"
                    >Release of record</ix-button
                  >
                  <ix-button
                    variant="secondary"
                    data-testid="archive-stage"
                    [disabled]="s.releaseOfRecord"
                    (click)="archive(s)"
                    >Archive</ix-button
                  >
                </div>
              }
            </li>
          }
        </ul>
        @if (stageError(); as message) {
          <p role="alert" data-testid="stage-error">{{ message }}</p>
        }
      </section>

      <section aria-labelledby="services-heading">
        <div class="head">
          <h2 id="services-heading" class="ix-text-h2">Services</h2>
          @if (session.canWrite()) {
            <ix-button data-testid="create-service" icon="plus" (click)="openService()"
              >New service</ix-button
            >
          }
        </div>
        @if (services().length === 0) {
          <ix-empty-state data-testid="services-empty" header="No services yet"></ix-empty-state>
        } @else {
          <ul class="list" data-testid="service-list">
            @for (s of services(); track s.id) {
              <li class="row" data-testid="service-row">
                <div>
                  <strong>{{ s.name }}</strong>
                  @if (s.description) {
                    <div>{{ s.description }}</div>
                  }
                </div>
                <ix-button variant="secondary" data-testid="open-service" (click)="openDetail(s)"
                  >Open</ix-button
                >
              </li>
            }
          </ul>
        }
      </section>
    }

    <ix-modal
      #stageDialog
      data-testid="stage-dialog"
      (dialogClose)="clear()"
      (dialogDismiss)="clear()"
    >
      <ix-modal-header>{{ renaming() ? 'Rename stage' : 'Add stage' }}</ix-modal-header>
      <ix-modal-content>
        @if (open() === 'stage' && errors()['form']; as message) {
          <p role="alert" data-testid="error-form">{{ message }}</p>
        }
        <ix-input
          data-testid="stage-name-input"
          label="Name"
          [value]="stageName"
          (valueChange)="stageName = $event.detail"
          [class.ix-invalid]="!!errors()['name']"
        ></ix-input>
        @if (open() === 'stage' && errors()['name']; as message) {
          <p data-testid="error-name">{{ message }}</p>
        }
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" (click)="stageDialog.dismissModal()">Cancel</ix-button>
        <ix-button data-testid="save-stage" [disabled]="saving()" (click)="saveStage()"
          >Save</ix-button
        >
      </ix-modal-footer>
    </ix-modal>

    <ix-modal
      #serviceDialog
      data-testid="service-dialog"
      (dialogClose)="clear()"
      (dialogDismiss)="clear()"
    >
      <ix-modal-header>New service</ix-modal-header>
      <ix-modal-content>
        @if (open() === 'service' && errors()['form']; as message) {
          <p role="alert" data-testid="error-form">{{ message }}</p>
        }
        <ix-input
          data-testid="service-name"
          label="Name"
          [value]="serviceName"
          (valueChange)="serviceName = $event.detail"
          [class.ix-invalid]="!!errors()['name']"
        ></ix-input>
        @if (open() === 'service' && errors()['name']; as message) {
          <p data-testid="error-name">{{ message }}</p>
        }
        <ix-input
          data-testid="service-purl"
          label="Package URL (optional)"
          helperText="Without a version, for example pkg:generic/acme/orders"
          [value]="servicePurl"
          (valueChange)="servicePurl = $event.detail"
          [class.ix-invalid]="!!errors()['purl']"
        ></ix-input>
        @if (open() === 'service' && errors()['purl']; as message) {
          <p data-testid="error-purl">{{ message }}</p>
        }
        <ix-textarea
          data-testid="service-description"
          label="Description"
          [value]="serviceDescription"
          (valueChange)="serviceDescription = $event.detail"
        ></ix-textarea>
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" (click)="serviceDialog.dismissModal()">Cancel</ix-button>
        <ix-button data-testid="save-service" [disabled]="saving()" (click)="saveService()"
          >Save</ix-button
        >
      </ix-modal-footer>
    </ix-modal>
  `,
  styles: `
    .back {
      display: inline-block;
      margin-block: var(--theme-space-2, 0.5rem);
    }
    .head {
      display: flex;
      justify-content: space-between;
      align-items: center;
      margin-block: var(--theme-space-4, 1rem);
    }
    .hint {
      color: var(--theme-color-soft-text);
    }
    .list {
      list-style: none;
      padding: 0;
    }
    .row {
      display: flex;
      justify-content: space-between;
      align-items: center;
      gap: var(--theme-space-4, 1rem);
      padding-block: var(--theme-space-3, 0.75rem);
      border-bottom: 1px solid var(--theme-color-soft-bdr);
    }
    .row[draggable='true'] {
      cursor: grab;
    }
    .actions {
      display: flex;
      flex-wrap: wrap;
      gap: var(--theme-space-2, 0.5rem);
    }
    .badge {
      margin-inline-start: var(--theme-space-2, 0.5rem);
      color: var(--theme-color-soft-text);
    }
  `,
})
export class ProjectSettings implements OnInit {
  private readonly api = inject(SETTINGS_API);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  protected readonly session = inject(SessionService);

  private projectId = '';
  protected readonly title = signal('Project');
  protected readonly stages = signal<StageInfo[]>([]);
  protected readonly services = signal<ServiceInfo[]>([]);
  protected readonly error = signal<ApiError | null>(null);
  protected readonly stageError = signal('');
  protected readonly errors = signal<Record<string, string>>({});
  protected readonly renaming = signal<StageInfo | null>(null);
  protected readonly saving = signal(false);
  /** Which dialog is open, so only its errors show. */
  protected readonly open = signal<'stage' | 'service' | ''>('');

  protected stageName = '';
  protected serviceName = '';
  protected servicePurl = '';
  protected serviceDescription = '';
  protected dragFrom = -1;

  private modal(testId: string): Modal {
    return this.host.nativeElement.querySelector(`[data-testid="${testId}"]`) as unknown as Modal;
  }

  async ngOnInit(): Promise<void> {
    this.projectId = this.route.snapshot.paramMap.get('projectId') ?? '';
    try {
      const [project, stages, services] = await Promise.all([
        this.api.project(this.projectId),
        this.api.stages(this.projectId),
        this.api.services(this.projectId),
      ]);
      this.title.set(project.name);
      this.stages.set(stages);
      this.services.set(services);
    } catch (e) {
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    }
  }

  /** A plain link that routes inside the app (`RouterLink` would land in the first bundle). */
  protected back(event: Event): void {
    event.preventDefault();
    void this.router.navigate(['/projects']);
  }

  protected clear(): void {
    this.errors.set({});
    this.open.set('');
  }

  private async reloadStages(): Promise<void> {
    this.stages.set(await this.api.stages(this.projectId));
  }

  private fail(e: unknown): void {
    const problem = e instanceof ApiError ? e : new ApiError(0, 'Request failed');
    this.stageError.set(problem.detail ?? problem.title);
  }

  /** Saves a new order; the list on screen changes first and goes back if the server refuses. */
  private async reorder(order: StageInfo[]): Promise<void> {
    const before = this.stages();
    this.stages.set(order);
    this.stageError.set('');
    try {
      await this.api.reorderStages(
        this.projectId,
        order.map((s) => s.id),
      );
    } catch (e) {
      this.stages.set(before);
      this.fail(e);
    }
  }

  protected shift(index: number, by: number): Promise<void> {
    return this.reorder(move(this.stages(), index, index + by));
  }

  protected drop(event: Event, to: number): Promise<void> {
    event.preventDefault();
    const from = this.dragFrom;
    this.dragFrom = -1;
    return this.reorder(move(this.stages(), from, to));
  }

  protected async setRelease(stage: StageInfo): Promise<void> {
    this.stageError.set('');
    try {
      await this.api.updateStage(this.projectId, stage.id, { releaseOfRecord: true });
      await this.reloadStages();
    } catch (e) {
      this.fail(e);
    }
  }

  protected async archive(stage: StageInfo): Promise<void> {
    this.stageError.set('');
    try {
      await this.api.updateStage(this.projectId, stage.id, { archived: true });
      await this.reloadStages();
    } catch (e) {
      this.fail(e);
    }
  }

  protected openStage(stage: StageInfo | null): void {
    this.renaming.set(stage);
    this.stageName = stage?.name ?? '';
    this.errors.set({});
    this.open.set('stage');
    void this.modal('stage-dialog').showModal();
  }

  private problems(e: unknown): Record<string, string> {
    const problem = e instanceof ApiError ? e : new ApiError(0, 'Request failed');
    const fields: FieldProblem[] = problem.errors.length
      ? problem.errors
      : [{ pointer: '', message: problem.detail ?? problem.title }];
    const out = fieldErrors(fields);
    // A conflict on a name is about the name field.
    if (problem.status === 409 && out['form']) {
      out['name'] = out['form'];
      delete out['form'];
    }
    return out;
  }

  protected async saveStage(): Promise<void> {
    this.saving.set(true);
    this.errors.set({});
    try {
      const current = this.renaming();
      if (current) {
        await this.api.updateStage(this.projectId, current.id, { name: this.stageName });
      } else {
        await this.api.createStage(this.projectId, this.stageName);
      }
      await this.modal('stage-dialog').dismissModal();
      await this.reloadStages();
    } catch (e) {
      this.errors.set(this.problems(e));
    } finally {
      this.saving.set(false);
    }
  }

  protected openService(): void {
    this.serviceName = '';
    this.servicePurl = '';
    this.serviceDescription = '';
    this.errors.set({});
    this.open.set('service');
    void this.modal('service-dialog').showModal();
  }

  protected async saveService(): Promise<void> {
    this.saving.set(true);
    this.errors.set({});
    try {
      await this.api.createService(this.projectId, {
        name: this.serviceName,
        ...(this.servicePurl ? { purl: this.servicePurl } : {}),
        ...(this.serviceDescription ? { description: this.serviceDescription } : {}),
      });
      await this.modal('service-dialog').dismissModal();
      this.services.set(await this.api.services(this.projectId));
    } catch (e) {
      this.errors.set(this.problems(e));
    } finally {
      this.saving.set(false);
    }
  }

  protected openDetail(service: ServiceInfo): void {
    void this.router.navigate(['/projects', this.projectId, 'services', service.id]);
  }
}
