import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  computed,
  inject,
  input,
  output,
  signal,
  viewChild,
} from '@angular/core';
import { ApiError } from '../../api/api';
import type { CalendarTrain, ScheduleEntryInfo } from '../../api/schedule-api';
import { TRAINS_API, provideTrainsApi, type ServiceRef } from '../../api/trains-api';
import { VERSIONS_API, provideVersionsApi } from '../../api/versions-api';
import { ConfirmDialog } from '../../shared/confirm-dialog';
import { AppInput, AppSelect, AppTextarea } from '../../shared/fields';
import { AppModal } from '../../shared/modal';
import { ProjectsService } from '../../shell/projects.service';
import { fieldErrors } from '../projects/projects.logic';
import { checkMilestone, checkTrain } from '../trains/trains.logic';
import { type EventKind, checkEvent, liveEvent, releasedAt } from '../versions/versions.logic';
import type { DayMilestone } from './calendar.logic';
import type { MenuTarget } from './calendar-menu.logic';

export type CalendarTarget = MenuTarget<CalendarTrain, ScheduleEntryInfo, DayMilestone>;

type Form = 'train' | 'milestone' | 'event' | 'release' | 'member';

interface Draft {
  projectId: string;
  trainId: string;
  serviceId: string;
  stageId: string;
  version: string;
  name: string;
  /** The label of a milestone. */
  label: string;
  startDate: string;
  endDate: string;
  description: string;
  kind: EventKind;
  date: string;
  actualAt: string;
  reason: string;
}

const EMPTY: Draft = {
  projectId: '',
  trainId: '',
  serviceId: '',
  stageId: '',
  version: '',
  name: '',
  label: '',
  startDate: '',
  endDate: '',
  description: '',
  kind: 'planned',
  date: '',
  actualAt: '',
  reason: '',
};

const asError = (e: unknown) => (e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
const textOf = (e: unknown) => {
  const error = asError(e);
  if (error.status === 412) return 'Someone else changed this. Close the dialog and try again.';
  return error.errors[0]?.message ?? error.detail ?? error.title;
};

/**
 * The calendar's changes in place (REQ-SCH-013): one dialog for a release train, a milestone, a
 * release and its stage event, and a question before something is removed. It uses the same
 * operations and checks as the pages of these things.
 */
@Component({
  selector: 'app-calendar-editor',
  imports: [AppInput, AppModal, AppSelect, AppTextarea, ConfirmDialog],
  providers: [provideTrainsApi(), provideVersionsApi()],
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  template: `
    <p role="status" class="visually-hidden" data-testid="calendar-saved">{{ done() }}</p>
    @if (failure(); as message) {
      <p role="alert" class="failure" data-testid="calendar-change-error">{{ message }}</p>
    }
    <app-modal #dialog data-testid="calendar-edit-dialog">
      <ix-modal-header>{{ title() }}</ix-modal-header>
      <ix-modal-content>
        <div class="form">
          @if (errors()['form']; as message) {
            <p role="alert" data-testid="edit-error">{{ message }}</p>
          }
          @if (askProject()) {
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
          }
          @switch (form()) {
            @case ('train') {
              <app-input
                data-testid="edit-name"
                label="Name"
                [disabled]="editing()"
                [value]="draft().name"
                [invalid]="!!errors()['name']"
                (valueChange)="set('name', $event.detail)"
              />
              @if (errors()['name']; as message) {
                <p role="alert">{{ message }}</p>
              }
              <app-input
                data-testid="edit-start"
                label="Start date"
                type="date"
                [value]="draft().startDate"
                [invalid]="!!errors()['startDate']"
                (valueChange)="set('startDate', $event.detail)"
              />
              @if (errors()['startDate']; as message) {
                <p role="alert">{{ message }}</p>
              }
              <app-input
                data-testid="edit-end"
                label="End date"
                type="date"
                [value]="draft().endDate"
                [invalid]="!!errors()['endDate']"
                (valueChange)="set('endDate', $event.detail)"
              />
              @if (errors()['endDate']; as message) {
                <p role="alert">{{ message }}</p>
              }
              <app-textarea
                data-testid="edit-description"
                label="Description"
                [value]="draft().description"
                [invalid]="!!errors()['description']"
                (valueChange)="set('description', $event.detail)"
              />
              @if (errors()['description']; as message) {
                <p role="alert">{{ message }}</p>
              }
            }
            @case ('milestone') {
              @if (!editing() && trains().length > 1) {
                <app-select
                  data-testid="edit-train"
                  label="Release train"
                  [value]="draft().trainId"
                  (valueChange)="set('trainId', one($event.detail))"
                >
                  @for (t of trains(); track t.id) {
                    <ix-select-item [label]="t.name" [value]="t.id" />
                  }
                </app-select>
              }
              <app-input
                data-testid="edit-name"
                label="Name"
                [disabled]="editing()"
                [value]="draft().name"
                [invalid]="!!errors()['name']"
                (valueChange)="set('name', $event.detail)"
              />
              @if (errors()['name']; as message) {
                <p role="alert">{{ message }}</p>
              }
              <app-input
                data-testid="edit-label"
                label="Label (for example code-freeze)"
                [value]="draft().label"
                [invalid]="!!errors()['kind']"
                (valueChange)="set('label', $event.detail)"
              />
              @if (errors()['kind']; as message) {
                <p role="alert">{{ message }}</p>
              }
              <app-input
                data-testid="edit-date"
                label="Planned date"
                type="date"
                [value]="draft().date"
                [invalid]="!!errors()['plannedDate']"
                (valueChange)="set('date', $event.detail)"
              />
              @if (errors()['plannedDate']; as message) {
                <p role="alert">{{ message }}</p>
              }
            }
            @case ('member') {
              <app-select
                data-testid="edit-train"
                label="Release train"
                i18nPlaceholder="Choose a release train"
                [value]="draft().trainId"
                (valueChange)="set('trainId', one($event.detail))"
              >
                @for (t of trains(); track t.id) {
                  <ix-select-item [label]="t.name" [value]="t.id" />
                }
              </app-select>
              @if (errors()['trainId']; as message) {
                <p role="alert">{{ message }}</p>
              }
            }
            @default {
              @if (form() === 'release') {
                <app-select
                  data-testid="edit-service"
                  label="Service"
                  i18nPlaceholder="Choose a service"
                  [value]="draft().serviceId"
                  (valueChange)="set('serviceId', one($event.detail))"
                >
                  @for (s of services(); track s.id) {
                    <ix-select-item [label]="s.name" [value]="s.id" />
                  }
                </app-select>
                @if (errors()['serviceId']; as message) {
                  <p role="alert">{{ message }}</p>
                }
                <app-input
                  data-testid="edit-version"
                  label="Version (a new one is created)"
                  [value]="draft().version"
                  [invalid]="!!errors()['version']"
                  (valueChange)="set('version', $event.detail)"
                />
                @if (errors()['version']; as message) {
                  <p role="alert">{{ message }}</p>
                }
                <app-select
                  data-testid="edit-stage"
                  label="Stage"
                  i18nPlaceholder="Choose a stage"
                  [value]="draft().stageId"
                  (valueChange)="set('stageId', one($event.detail))"
                >
                  @for (s of stages(); track s.id) {
                    <ix-select-item [label]="s.name" [value]="s.id" />
                  }
                </app-select>
                @if (errors()['stageId']; as message) {
                  <p role="alert">{{ message }}</p>
                }
              }
              <app-select
                data-testid="edit-kind"
                label="State"
                [value]="draft().kind"
                (valueChange)="pickKind($event.detail)"
              >
                <ix-select-item label="Planned" value="planned" />
                <ix-select-item label="Released" value="released" />
                @if (form() === 'event') {
                  <ix-select-item label="Skipped" value="skipped" />
                }
              </app-select>
              @if (draft().kind === 'planned') {
                <app-input
                  data-testid="edit-date"
                  label="Planned date"
                  type="date"
                  [value]="draft().date"
                  [invalid]="!!errors()['plannedDate']"
                  (valueChange)="set('date', $event.detail)"
                />
                @if (errors()['plannedDate']; as message) {
                  <p role="alert">{{ message }}</p>
                }
              } @else if (draft().kind === 'released') {
                <app-input
                  data-testid="edit-actual"
                  label="Release date (blank: now)"
                  type="date"
                  [value]="draft().actualAt"
                  [invalid]="!!errors()['actualAt']"
                  (valueChange)="set('actualAt', $event.detail)"
                />
                @if (errors()['actualAt']; as message) {
                  <p role="alert">{{ message }}</p>
                }
              }
              @if (form() === 'release') {
                <app-select
                  data-testid="edit-train"
                  label="Release train"
                  [value]="draft().trainId || 'none'"
                  (valueChange)="pickTrain($event.detail)"
                >
                  <ix-select-item label="None" value="none" />
                  @for (t of trains(); track t.id) {
                    <ix-select-item [label]="t.name" [value]="t.id" />
                  }
                </app-select>
              } @else {
                <app-textarea
                  data-testid="edit-reason"
                  [label]="supersedes() ? 'Reason for the change' : 'Reason'"
                  [value]="draft().reason"
                  [invalid]="!!errors()['reason']"
                  (valueChange)="set('reason', $event.detail)"
                />
                @if (errors()['reason']; as message) {
                  <p role="alert">{{ message }}</p>
                }
              }
            }
          }
        </div>
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" data-testid="edit-cancel" (click)="dialog.dismissModal()"
          >Cancel</ix-button
        >
        <ix-button data-testid="edit-save" [disabled]="busy()" (click)="save()">Save</ix-button>
      </ix-modal-footer>
    </app-modal>
    <app-confirm-dialog />
  `,
  styles: `
    .form {
      display: grid;
      gap: 0.75rem;
    }
    .form p {
      margin: 0;
    }
    .form p,
    .failure {
      color: var(--cs-err-text);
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
export class CalendarEditor {
  /** The release trains the calendar knows. */
  readonly known = input.required<CalendarTrain[]>();
  /** Something was saved: the calendar reads its data again. */
  readonly changed = output<void>();

  private readonly trainsApi = inject(TRAINS_API);
  private readonly versionsApi = inject(VERSIONS_API);
  protected readonly projects = inject(ProjectsService);
  protected readonly dialog = viewChild.required<AppModal>('dialog');
  private readonly confirm = viewChild.required(ConfirmDialog);

  protected readonly form = signal<Form>('train');
  protected readonly title = signal('');
  protected readonly draft = signal<Draft>(EMPTY);
  protected readonly errors = signal<Record<string, string>>({});
  protected readonly editing = signal(false);
  protected readonly askProject = signal(false);
  protected readonly busy = signal(false);
  protected readonly failure = signal('');
  protected readonly done = signal('');
  protected readonly services = signal<ServiceRef[]>([]);
  protected readonly stages = signal<{ id: string; name: string }[]>([]);
  /** The stage event the change replaces. */
  protected readonly supersedes = signal('');
  /** The trains on the picked day; empty means all trains of the project. */
  private readonly onDay = signal<CalendarTrain[]>([]);
  protected readonly trains = computed(() => {
    const day = this.onDay();
    if (this.form() === 'milestone' && day.length > 0) return day;
    const { projectId } = this.draft();
    return this.known().filter((t) => t.projectId === projectId && !t.archived);
  });
  private etag = '';
  private versionId = '';
  private key = '';
  /** Counts the opened forms: a late answer for an older one is dropped. */
  private ticket = 0;

  /** Runs a menu item that changes something. The calendar itself handles the ones that open. */
  async run(id: string, target: CalendarTarget): Promise<void> {
    this.failure.set('');
    this.done.set('');
    try {
      if (id.startsWith('remove-from:') && target.kind === 'entry') {
        await this.removeMember(target.entry, id.slice('remove-from:'.length));
      } else if (id === 'new-release') await this.newRelease(target);
      else if (id === 'new-train' && target.kind === 'day') this.newTrain(target.day);
      else if (id === 'new-milestone') this.newMilestone(target);
      else if (target.kind === 'train') await this.changeTrain(id, target.train);
      else if (target.kind === 'milestone') await this.changeMilestone(id, target.milestone);
      else if (target.kind === 'entry') await this.changeEntry(id, target.entry);
    } catch (e) {
      this.failure.set(textOf(e));
    }
  }

  protected set(field: keyof Draft, value: string): void {
    this.draft.update((d) => ({ ...d, [field]: value }));
  }

  protected one(value: string | string[]): string {
    return Array.isArray(value) ? (value[0] ?? '') : value;
  }

  protected pickKind(value: string | string[]): void {
    this.set('kind', this.one(value));
  }

  protected pickTrain(value: string | string[]): void {
    const id = this.one(value);
    this.set('trainId', id === 'none' ? '' : id);
  }

  protected pickProject(value: string | string[]): void {
    const projectId = this.one(value);
    if (projectId === this.draft().projectId) return;
    this.draft.update((d) => ({ ...d, projectId, serviceId: '', stageId: '', trainId: '' }));
    if (this.form() === 'release') {
      this.loadProject(projectId).catch((e: unknown) => this.errors.set({ form: textOf(e) }));
    }
  }

  /** The services and stages to choose from. */
  private async loadProject(projectId: string): Promise<void> {
    this.services.set([]);
    this.stages.set([]);
    if (!projectId) return;
    const [services, stages] = await Promise.all([
      this.trainsApi.services(projectId),
      this.versionsApi.stages(projectId),
    ]);
    if (this.draft().projectId !== projectId) return;
    this.services.set(services);
    this.stages.set(stages);
  }

  private show(form: Form, title: string, draft: Partial<Draft>, editing = false): void {
    this.ticket += 1;
    this.form.set(form);
    this.title.set(title);
    this.draft.set({ ...EMPTY, ...draft });
    this.editing.set(editing);
    this.askProject.set(false);
    this.errors.set({});
    this.onDay.set([]);
    this.supersedes.set('');
    this.busy.set(false);
    this.key = crypto.randomUUID();
    void this.dialog().showModal();
  }

  /** The only project, or the one of the trains on that day when they are all in one. */
  private guessProject(trains: CalendarTrain[]): string {
    const ids = [...new Set(trains.map((t) => t.projectId))];
    if (ids.length === 1) return ids[0];
    const all = this.projects.projects();
    return all.length === 1 ? all[0].id : '';
  }

  private newTrain(day: string): void {
    this.show('train', 'New release train', { startDate: day, projectId: this.guessProject([]) });
    this.askProject.set(true);
  }

  private newMilestone(target: CalendarTarget): void {
    const trains =
      target.kind === 'day' ? target.trains : target.kind === 'train' ? [target.train] : [];
    if (trains.length === 0) return;
    const single = trains.length === 1 ? ` for ${trains[0].name}` : '';
    this.show('milestone', `New milestone${single}`, {
      trainId: trains[0].id,
      date: target.kind === 'day' ? target.day : '',
    });
    this.onDay.set(trains);
  }

  private async newRelease(target: CalendarTarget): Promise<void> {
    const train = target.kind === 'train' ? target.train : undefined;
    const trains = target.kind === 'day' ? target.trains : train ? [train] : [];
    const projectId = train?.projectId ?? this.guessProject(trains);
    this.show('release', train ? `Add release to ${train.name}` : 'Add release', {
      projectId,
      // One train on that day: most likely the release belongs to it.
      trainId: trains.length === 1 ? trains[0].id : '',
      date: target.kind === 'day' ? target.day : '',
    });
    this.askProject.set(!train);
    await this.loadProject(projectId).catch((e: unknown) => this.errors.set({ form: textOf(e) }));
  }

  private async changeTrain(id: string, train: CalendarTrain): Promise<void> {
    if (id === 'archive-train') {
      const yes = await this.confirm().ask(
        'Remove release train',
        `Remove ${train.name} from the calendar? It is archived with its history and can be restored on its page. Its releases stay.`,
        'Remove',
      );
      if (!yes) return;
    }
    const ticket = this.ticket;
    const { train: now, etag } = await this.trainsApi.train(train.id);
    if (id === 'edit-train') {
      if (ticket !== this.ticket) return;
      this.show(
        'train',
        `Edit release train ${now.name}`,
        {
          name: now.name,
          startDate: now.startDate,
          endDate: now.endDate,
          description: now.description ?? '',
          projectId: now.projectId,
          trainId: now.id,
        },
        true,
      );
      this.etag = etag;
      return;
    }
    const archived = id === 'archive-train';
    await this.trainsApi.update(train.id, etag, { archived });
    this.saved(archived ? `${train.name} removed` : `${train.name} restored`);
  }

  private async changeMilestone(id: string, m: DayMilestone): Promise<void> {
    if (id === 'edit-milestone') {
      const now = (await this.trainsApi.milestones(m.trainId)).find((x) => x.name === m.name);
      this.show(
        'milestone',
        `Edit milestone of ${m.trainName}`,
        {
          trainId: m.trainId,
          name: m.name,
          label: now?.kind ?? '',
          date: now?.plannedDate ?? m.plannedDate,
        },
        true,
      );
    } else if (id === 'reach-milestone') {
      await this.trainsApi.reached(m.trainId, m.name, {});
      this.saved(`${m.name} reached`);
    } else if (id === 'delete-milestone') {
      const yes = await this.confirm().ask(
        'Delete milestone',
        `Delete the milestone ${m.name} of ${m.trainName}? This cannot be undone.`,
      );
      if (!yes) return;
      await this.trainsApi.deleteMilestone(m.trainId, m.name);
      this.saved(`${m.name} deleted`);
    }
  }

  private async changeEntry(id: string, e: ScheduleEntryInfo): Promise<void> {
    const name = `${e.serviceName} ${e.version}`;
    this.versionId = e.serviceVersionId;
    if (id === 'mark-released') {
      this.show('event', `Release ${name} to ${e.stageName}`, {
        stageId: e.stageId,
        kind: 'released',
      });
    } else if (id === 'edit-event') {
      const ticket = this.ticket;
      // A rollback has no date to change here: the entry stands for the release.
      const events = await this.versionsApi.events(e.serviceVersionId);
      const live = liveEvent(
        events.filter((x) => x.kind !== 'rolledBack'),
        e.stageId,
      );
      if (ticket !== this.ticket) return;
      this.show('event', `Change ${name} on ${e.stageName}`, {
        stageId: e.stageId,
        kind: live?.kind ?? 'planned',
        date: live?.plannedDate ?? e.plannedDate ?? '',
      });
      this.supersedes.set(live?.id ?? '');
    } else if (id === 'add-to-train') {
      this.show('member', `Add ${name} to a release train`, { projectId: e.projectId });
    } else if (id === 'withdraw') {
      const yes = await this.confirm().ask(
        'Remove release',
        `Remove ${name} from the calendar? The version is withdrawn on all stages, with its history kept, and can be restored on its page.`,
        'Remove',
      );
      if (!yes) return;
      const { etag } = await this.versionsApi.version(e.serviceVersionId);
      await this.versionsApi.update(e.serviceVersionId, etag, { archived: true });
      this.saved(`${name} removed`);
    }
  }

  private async removeMember(e: ScheduleEntryInfo, trainId: string): Promise<void> {
    const train = this.known().find((t) => t.id === trainId)?.name ?? 'the release train';
    const yes = await this.confirm().ask(
      'Remove from release train',
      `Remove ${e.serviceName} ${e.version} from ${train}? The release and its dates stay.`,
      'Remove',
    );
    if (!yes) return;
    await this.trainsApi.removeMember(trainId, e.serviceVersionId);
    this.saved(`${e.serviceName} ${e.version} removed from ${train}`);
  }

  private saved(text: string): void {
    this.done.set(text);
    this.changed.emit();
  }

  private problems(): Record<string, string> {
    const d = this.draft();
    const missing: Record<string, string> = {};
    if (this.askProject() && !d.projectId) missing['projectId'] = 'Choose a project.';
    switch (this.form()) {
      case 'train':
        return { ...missing, ...checkTrain(d) };
      case 'milestone':
        return checkMilestone({ name: d.name, kind: d.label, plannedDate: d.date });
      case 'member':
        return d.trainId ? {} : { trainId: 'Choose a release train.' };
      case 'release':
        if (!d.serviceId) missing['serviceId'] = 'Choose a service.';
        if (!d.version.trim()) missing['version'] = 'Enter a version.';
        if (!d.stageId) missing['stageId'] = 'Choose a stage.';
    }
    return {
      ...missing,
      ...checkEvent(
        { kind: d.kind, plannedDate: d.date, reason: d.reason },
        this.supersedes() !== '',
      ),
    };
  }

  protected async save(): Promise<void> {
    if (this.busy()) return;
    const problems = this.problems();
    this.errors.set(problems);
    if (Object.keys(problems).length > 0) return;
    this.busy.set(true);
    const ticket = this.ticket;
    try {
      const text = await this.send();
      if (ticket === this.ticket) await this.dialog().dismissModal();
      this.saved(text);
    } catch (e) {
      if (ticket !== this.ticket) return;
      const error = asError(e);
      this.errors.set(
        error.errors.length > 0 && error.status !== 412
          ? this.visible(fieldErrors(error.errors))
          : { form: textOf(e) },
      );
    } finally {
      if (ticket === this.ticket) this.busy.set(false);
    }
  }

  /** A problem with a field this form does not show goes on top of the form. */
  private visible(errors: Record<string, string>): Record<string, string> {
    const shown: Record<Form, string[]> = {
      train: ['form', 'name', 'startDate', 'endDate', 'description'],
      milestone: ['form', 'name', 'kind', 'plannedDate'],
      member: ['form', 'trainId'],
      event: ['form', 'reason'],
      release: ['form', 'version', 'stageId'],
    };
    const fields = [...shown[this.form()]];
    if (this.form() === 'event' || this.form() === 'release') {
      if (this.draft().kind === 'planned') fields.push('plannedDate');
      if (this.draft().kind === 'released') fields.push('actualAt');
    }
    const result: Record<string, string> = {};
    for (const [field, message] of Object.entries(errors)) {
      result[fields.includes(field) ? field : 'form'] ??= message;
    }
    return result;
  }

  private async send(): Promise<string> {
    const d = this.draft();
    switch (this.form()) {
      case 'train': {
        const body = {
          startDate: d.startDate,
          endDate: d.endDate,
          description: d.description,
        };
        if (this.editing()) await this.trainsApi.update(d.trainId, this.etag, body);
        else await this.trainsApi.create(d.projectId, { name: d.name, ...body });
        return `${d.name} saved`;
      }
      case 'milestone':
        await this.trainsApi.putMilestone(d.trainId, {
          name: d.name,
          plannedDate: d.date,
          ...(d.label ? { kind: d.label } : {}),
        });
        return `${d.name} saved`;
      case 'member':
        await this.trainsApi.addMember(d.trainId, this.versionId);
        return 'Added to the release train';
      case 'event':
        await this.record(this.versionId);
        return 'Release changed';
      case 'release': {
        // Each step can be repeated without harm, so a retry after a failure goes on.
        const { id } = await this.versionsApi.create(d.serviceId, d.version.trim());
        await this.record(id);
        if (d.trainId) await this.trainsApi.addMember(d.trainId, id);
        return `${d.version.trim()} saved`;
      }
    }
  }

  private async record(versionId: string): Promise<void> {
    const d = this.draft();
    await this.versionsApi.record(versionId, this.key, {
      stageId: d.stageId,
      kind: d.kind,
      ...(d.kind === 'planned' ? { plannedDate: d.date } : {}),
      ...(d.kind === 'released' ? { actualAt: releasedAt(d.actualAt, new Date()) } : {}),
      ...(d.reason.trim() ? { reason: d.reason.trim() } : {}),
      ...(this.supersedes() ? { supersedes: this.supersedes() } : {}),
    });
  }
}
