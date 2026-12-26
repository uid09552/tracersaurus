import { AppInput, AppTextarea } from '../../shared/fields';
import { AppModal } from '../../shared/modal';
import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  ElementRef,
  Injector,
  OnInit,
  afterNextRender,
  inject,
  signal,
  viewChild,
} from '@angular/core';
import { ActivatedRoute, Router } from '@angular/router';
import { provideSettingsApi } from '../../api/settings-api';
import { ApiError, FieldProblem, SETTINGS_API, ServiceInfo, StageInfo } from '../../api/api';
import { SessionService } from '../../auth/session.service';
import { ErrorState } from '../../states/error-state';
import { fieldErrors } from '../projects/projects.logic';
import { move } from './settings.logic';
import { Icon } from '../dashboard/icon';
import { FormCard } from '../../shared/form-card';
import { PageHeader } from '../../shared/page-header';
import { ConfirmDialog } from '../../shared/confirm-dialog';
import { provideSprintApi } from '../../api/sprints-api';
import { SprintSettings } from './sprint-settings';
import { WebhookSettings } from './webhook-settings';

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
  providers: [provideSettingsApi(), provideSprintApi()],
  imports: [
    AppInput,
    AppTextarea,
    AppModal,
    ConfirmDialog,
    ErrorState,
    FormCard,
    Icon,
    PageHeader,
    SprintSettings,
    WebhookSettings,
  ],
  template: `
    <a href="/projects" class="back-link" (click)="back($event)"
      ><app-icon name="back" />All projects</a
    >

    @if (error(); as e) {
      <app-error-state [title]="e.title" [traceId]="e.traceId" />
    } @else {
      <app-page-header
        icon="rules"
        titleTestId="settings-title"
        heading="Stages and services"
        subtitle="Manage the release stages and services of this project"
      />
      <p>
        <a
          data-testid="staging-link"
          [href]="'/projects/' + projectId + '/staging'"
          (click)="openBoard($event)"
          >Staging board</a
        >
        ·
        <a
          data-testid="trains-link"
          [href]="'/projects/' + projectId + '/trains'"
          (click)="openTrains($event)"
          >Release trains</a
        >
      </p>
      <app-sprint-settings [project]="projectId" [canWrite]="session.canWrite()" />
      <app-form-card heading="Release stages" headingId="stages-heading" icon="rules">
        @if (session.canWrite()) {
          <ix-button
            cardActions
            variant="secondary"
            data-testid="add-stage"
            icon="plus"
            (click)="openStage(null)"
            >Add stage</ix-button
          >
        }
        @if (session.canWrite()) {
          <p class="sub">Drag a stage to reorder it, or use the Up and Down buttons.</p>
        }
        <div class="card">
          <div class="row header" aria-hidden="true">
            <span class="grip"></span>
            <span class="order">Order</span>
            <span class="stage">Stage</span>
            <span class="actions">Actions</span>
          </div>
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
                <span class="grip" aria-hidden="true">⋮⋮</span>
                <span class="order"
                  ><span class="num">{{ i + 1 }}</span></span
                >
                <span class="stage">
                  <ix-pill [variant]="tone(i)" data-testid="stage-name">{{ s.name }}</ix-pill>
                  @if (s.releaseOfRecord) {
                    <span class="badge" data-testid="release-badge">Release of record</span>
                  }
                </span>
                @if (session.canWrite()) {
                  <div class="actions">
                    <ix-button
                      variant="secondary"
                      outline
                      data-testid="move-up"
                      [disabled]="i === 0"
                      (click)="shift(i, -1)"
                      >Up</ix-button
                    >
                    <ix-button
                      variant="secondary"
                      outline
                      data-testid="move-down"
                      [disabled]="last"
                      (click)="shift(i, 1)"
                      >Down</ix-button
                    >
                    <ix-button
                      variant="secondary"
                      outline
                      data-testid="rename-stage"
                      (click)="openStage(s)"
                      >Rename</ix-button
                    >
                    <ix-button
                      variant="secondary"
                      outline
                      data-testid="set-release"
                      [disabled]="s.releaseOfRecord"
                      (click)="setRelease(s)"
                      >Release of record</ix-button
                    >
                    <ix-button
                      variant="secondary"
                      outline
                      data-testid="archive-stage"
                      [disabled]="s.releaseOfRecord"
                      (click)="archive(s)"
                      >Delete</ix-button
                    >
                  </div>
                }
              </li>
            }
          </ul>
        </div>
        @if (stageError(); as message) {
          <p role="alert" data-testid="stage-error">{{ message }}</p>
        }
      </app-form-card>

      <app-form-card heading="Services" headingId="services-heading" icon="cube">
        @if (session.canWrite()) {
          <ix-button
            cardActions
            variant="secondary"
            data-testid="create-service"
            icon="plus"
            (click)="openService()"
            >New service</ix-button
          >
        }
        @if (services().length === 0) {
          <div class="empty" data-testid="services-empty">
            <ix-icon name="project" size="48" class="accent" aria-hidden="true"></ix-icon>
            <strong>No services yet</strong>
            <span>Add services to define what should be deployed for this release.</span>
            @if (session.canWrite()) {
              <ix-button icon="plus" (click)="openService()">New service</ix-button>
            }
          </div>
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
                <div class="actions service-actions">
                  <ix-button
                    variant="secondary"
                    outline
                    data-testid="open-service"
                    (click)="openDetail(s)"
                    >{{ session.canWrite() ? 'Edit' : 'Open' }}</ix-button
                  >
                  @if (session.canWrite()) {
                    <ix-button
                      variant="secondary"
                      outline
                      data-testid="delete-service"
                      (click)="removeService(s)"
                      >Delete</ix-button
                    >
                  }
                </div>
              </li>
            }
          </ul>
        }
        @if (deletedService(); as d) {
          <p role="status">
            Service {{ d.name }} was deleted.
            <ix-button
              variant="secondary"
              outline
              data-testid="undo-delete"
              (click)="restoreService(d)"
              >Undo</ix-button
            >
          </p>
        }
        @if (serviceError(); as message) {
          <p role="alert" data-testid="service-error">{{ message }}</p>
        }
      </app-form-card>

      <app-webhook-settings [project]="projectId" [canWrite]="session.canWrite()" />
    }

    <app-confirm-dialog />

    <app-modal
      size="720"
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
        <app-input
          data-testid="stage-name-input"
          label="Name"
          [value]="stageName"
          (valueChange)="stageName = $event.detail"
          [invalid]="!!errors()['name']"
        ></app-input>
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
    </app-modal>

    <app-modal
      size="720"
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
        <app-input
          data-testid="service-name"
          label="Name"
          [value]="serviceName"
          (valueChange)="serviceName = $event.detail"
          [invalid]="!!errors()['name']"
        ></app-input>
        @if (open() === 'service' && errors()['name']; as message) {
          <p data-testid="error-name">{{ message }}</p>
        }
        <app-input
          data-testid="service-purl"
          label="Package URL (optional)"
          helperText="Without a version, for example pkg:generic/acme/orders"
          [value]="servicePurl"
          (valueChange)="servicePurl = $event.detail"
          [invalid]="!!errors()['purl']"
        ></app-input>
        @if (open() === 'service' && errors()['purl']; as message) {
          <p data-testid="error-purl">{{ message }}</p>
        }
        <app-textarea
          data-testid="service-description"
          label="Description"
          [value]="serviceDescription"
          (valueChange)="serviceDescription = $event.detail"
        ></app-textarea>
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" (click)="serviceDialog.dismissModal()">Cancel</ix-button>
        <ix-button data-testid="save-service" [disabled]="saving()" (click)="saveService()"
          >Save</ix-button
        >
      </ix-modal-footer>
    </app-modal>
  `,
  styles: `
    .sub {
      margin: 0;
      color: var(--si-sys-color-text-weak);
    }
    .card {
      border: 1px solid var(--si-sys-color-border-3);
      border-radius: var(--theme-default-border-radius, 4px);
      overflow: hidden;
    }
    .list {
      list-style: none;
      padding: 0;
      margin: 0;
    }
    .row {
      display: flex;
      align-items: center;
      gap: var(--theme-space-4, 1rem);
      padding: var(--theme-space-3, 0.75rem) var(--theme-space-4, 1rem);
      border-bottom: 1px solid var(--si-sys-color-border-3);
    }
    .list > .row:last-child {
      border-bottom: 0;
    }
    .row.header {
      font-weight: 600;
      background: var(--tr-raised, var(--si-sys-color-background-1));
    }
    .row[draggable='true'] {
      cursor: grab;
    }
    .grip {
      width: 1.5rem;
      color: var(--si-sys-color-text-weak);
    }
    .order {
      width: 3rem;
    }
    .num {
      display: inline-flex;
      justify-content: center;
      align-items: center;
      width: 2rem;
      height: 2rem;
      border-radius: 50%;
      background: var(--si-sys-color-background-3);
    }
    .stage {
      flex: 1;
    }
    .actions {
      display: flex;
      flex-wrap: wrap;
      justify-content: flex-end;
      gap: var(--theme-space-2, 0.5rem);
    }
    .service-actions {
      margin-inline-start: auto;
    }
    .badge {
      margin-inline-start: var(--theme-space-2, 0.5rem);
      color: var(--si-sys-color-text-weak);
    }
    .empty {
      display: flex;
      flex-direction: column;
      align-items: center;
      gap: var(--theme-space-2, 0.5rem);
      padding: var(--theme-space-8, 2rem);
      border: 1px dashed var(--si-sys-color-border-3);
      border-radius: var(--theme-default-border-radius, 4px);
    }
  `,
})
export class ProjectSettings implements OnInit {
  private readonly api = inject(SETTINGS_API);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  private readonly injector = inject(Injector);
  private readonly confirm = viewChild.required(ConfirmDialog);
  protected readonly serviceError = signal('');
  protected readonly deletedService = signal<ServiceInfo | null>(null);
  protected readonly session = inject(SessionService);

  protected projectId = '';
  protected readonly stages = signal<StageInfo[]>([]);
  protected readonly services = signal<ServiceInfo[]>([]);
  protected readonly error = signal<ApiError | null>(null);
  protected readonly stageError = signal('');
  protected readonly errors = signal<Record<string, string>>({});
  protected readonly renaming = signal<StageInfo | null>(null);
  protected readonly saving = signal(false);
  /** Which dialog is open, so only its errors show. */
  protected readonly open = signal<'stage' | 'service' | ''>('');

  /** Pill colour per position, from the iX status variants. */
  protected tone(index: number): string {
    return ['information', 'success', 'accent', 'neutral'][index % 4];
  }

  protected stageName = '';
  protected serviceName = '';
  protected servicePurl = '';
  protected serviceDescription = '';
  protected dragFrom = -1;

  private modal(testId: string): Modal {
    return this.host.nativeElement.querySelector(`[data-modal-id="${testId}"]`) as unknown as Modal;
  }

  /**
   * Save disables its button while the request runs, which drops the focus to the page, where
   * Escape and the focus trap no longer reach the dialog. After a rejected save, put the focus on
   * the first field the server rejected (else the first field), unless the user is already in a
   * field of the dialog. `fields` maps a problem key to the field's test id, in form order.
   */
  private focusProblem(dialog: string, fields: Record<string, string>): void {
    const problems = this.errors();
    const target = Object.keys(fields).find((key) => problems[key]) ?? Object.keys(fields)[0];
    afterNextRender(
      () => {
        // The browser moves the focus off a control that turned disabled at its next frame.
        requestAnimationFrame(() => {
          // The modal moves its content out of this component, into the dialog.
          const content = document.querySelector<HTMLElement>(
            `ix-modal-content[data-testid="${dialog}"]`,
          );
          const active = document.activeElement;
          const typing = active?.matches('input, textarea') && content?.contains(active);
          if (!content || typing) return;
          content.querySelector<HTMLElement>(`[data-testid="${fields[target]}"] input`)?.focus();
        });
      },
      { injector: this.injector },
    );
  }

  async ngOnInit(): Promise<void> {
    this.projectId = this.route.snapshot.paramMap.get('projectId') ?? '';
    try {
      // The project call makes an unknown or foreign project show the error state.
      const [, stages, services] = await Promise.all([
        this.api.project(this.projectId),
        this.api.stages(this.projectId),
        this.api.services(this.projectId),
      ]);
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

  protected openTrains(event: Event): void {
    event.preventDefault();
    void this.router.navigate(['/projects', this.projectId, 'trains']);
  }

  protected openBoard(event: Event): void {
    event.preventDefault();
    void this.router.navigate(['/projects', this.projectId, 'staging']);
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
    const yes = await this.confirm().ask(
      'Delete stage',
      `Delete the stage ${stage.name}? It disappears from the project. Its release history is kept.`,
    );
    if (!yes) return;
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
      this.focusProblem('stage-dialog', { name: 'stage-name-input' });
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
      this.focusProblem('service-dialog', { name: 'service-name', purl: 'service-purl' });
    } finally {
      this.saving.set(false);
    }
  }

  protected async removeService(service: ServiceInfo): Promise<void> {
    const yes = await this.confirm().ask(
      'Delete service',
      `Delete the service ${service.name}? It is archived: its versions and history are kept.`,
    );
    if (yes) await this.setServiceArchived(service, true);
  }

  protected restoreService(service: ServiceInfo): Promise<void> {
    return this.setServiceArchived(service, false);
  }

  private async setServiceArchived(service: ServiceInfo, archived: boolean): Promise<void> {
    this.serviceError.set('');
    try {
      const { etag } = await this.api.service(service.id);
      await this.api.updateService(service.id, etag, { archived });
      this.deletedService.set(archived ? service : null);
      this.services.set(await this.api.services(this.projectId));
    } catch (e) {
      const problem = e instanceof ApiError ? e : new ApiError(0, 'Request failed');
      this.serviceError.set(problem.detail ?? problem.title);
    }
  }

  protected openDetail(service: ServiceInfo): void {
    void this.router.navigate(['/projects', this.projectId, 'services', service.id]);
  }
}
