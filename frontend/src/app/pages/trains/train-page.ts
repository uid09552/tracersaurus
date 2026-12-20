import { formatDate, formatDateTime } from '../../shared/dates';
import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  ElementRef,
  OnInit,
  inject,
  signal,
} from '@angular/core';
import { ActivatedRoute, Router } from '@angular/router';
import { ApiError, FieldProblem } from '../../api/api';
import {
  MemberInfo,
  MilestoneInfo,
  ServiceRef,
  TRAINS_API,
  TrainChange,
  TrainInfo,
  provideTrainsApi,
} from '../../api/trains-api';
import { SessionService } from '../../auth/session.service';
import { ErrorState } from '../../states/error-state';
import { fieldErrors } from '../projects/projects.logic';
import { stateLabel } from '../versions/versions.logic';
import { checkMilestone, checkTrain, milestoneState } from './trains.logic';
import { Icon } from '../dashboard/icon';
import { FormCard } from '../../shared/form-card';
import { PageHeader } from '../../shared/page-header';

interface Modal {
  showModal(): Promise<void>;
  dismissModal(): Promise<void>;
}

const DIALOGS = ['milestoneDialog', 'deleteDialog', 'conflictDialog'] as const;

/**
 * One release train (T4.11): its dates, the service versions in it with their
 * stage status, and its milestones. Changes to the train carry the ETag it was
 * read with; a 412 opens a dialog that offers to reload. An archived train is
 * read-only. The server decides what is allowed.
 */
@Component({
  selector: 'app-train-page',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideTrainsApi()],
  imports: [FormCard, Icon, PageHeader, ErrorState],
  template: `
    <a
      class="back-link"
      [href]="'/projects/' + projectId + '/trains'"
      (click)="go($event, ['/projects', projectId, 'trains'])"
      ><app-icon name="back" />Back to the trains</a
    >
    @if (error(); as e) {
      <app-error-state [title]="e.title" [traceId]="e.traceId" />
    } @else if (train(); as t) {
      <app-page-header
        icon="train"
        titleTestId="train-title"
        subtitle="Manage the dates, service versions and milestones of this release train"
        [heading]="t.name"
      />
      @if (t.archived) {
        <p class="note" role="note" data-testid="archived-note">
          This train is archived. It takes no changes until it is restored.
        </p>
      }
      @if (messages()['form']; as message) {
        <p role="alert" data-testid="error-form">{{ message }}</p>
      }

      <app-form-card heading="Details" headingId="details-heading" icon="info">
        <div class="toolbar">
          <ix-input
            data-testid="detail-start"
            label="Start date"
            type="date"
            [disabled]="!editable()"
            [value]="startDate"
            (valueChange)="startDate = $event.detail"
          ></ix-input>
          <ix-input
            data-testid="detail-end"
            label="End date"
            type="date"
            [disabled]="!editable()"
            [value]="endDate"
            (valueChange)="endDate = $event.detail"
          ></ix-input>
        </div>
        <ix-textarea
          [textareaRows]="5"
          [textareaWidth]="'100%'"
          data-testid="detail-description"
          label="Description"
          [disabled]="!editable()"
          [value]="description"
          (valueChange)="description = $event.detail"
        ></ix-textarea>
        @for (field of ['startDate', 'endDate', 'description']; track field) {
          @if (messages()[field]; as message) {
            <p role="alert" [attr.data-testid]="'error-' + field">{{ message }}</p>
          }
        }
        @if (session.canWrite()) {
          <div class="toolbar">
            @if (editable()) {
              <ix-button data-testid="save-details" (click)="saveDetails()">Save details</ix-button>
            }
            @if (t.archived) {
              <ix-button variant="secondary" data-testid="restore" (click)="setArchived(false)"
                >Restore train</ix-button
              >
            } @else {
              <ix-button variant="secondary" data-testid="archive" (click)="setArchived(true)"
                >Archive train</ix-button
              >
            }
          </div>
        }
      </app-form-card>

      <app-form-card heading="Members" headingId="members-heading" icon="cube">
        @if (members().length === 0) {
          <p class="soft" data-testid="no-members">No service versions in this train yet.</p>
        } @else {
          <table class="table" data-testid="member-table">
            <caption class="visually-hidden">
              Service versions in the train
            </caption>
            <thead>
              <tr>
                <th scope="col">Service</th>
                <th scope="col">Version</th>
                <th scope="col">Stages</th>
                <th scope="col">Released</th>
                @if (editable()) {
                  <th scope="col">Actions</th>
                }
              </tr>
            </thead>
            <tbody>
              @for (m of members(); track m.id) {
                <tr data-testid="member-row">
                  <td data-testid="member-service">{{ m.serviceName }}</td>
                  <td>
                    <a
                      data-testid="member-version"
                      [href]="'/projects/' + projectId + '/versions/' + m.id"
                      (click)="go($event, ['/projects', projectId, 'versions', m.id])"
                      >{{ m.version }}</a
                    >
                  </td>
                  <td data-testid="member-stages">
                    @for (s of m.stages; track s.stageId) {
                      <span class="chip">{{ s.stageName }}: {{ label(s.state) }}</span>
                    }
                  </td>
                  <td data-testid="member-released">
                    {{ formatDate(m.releasedAt) }}
                  </td>
                  @if (editable()) {
                    <td>
                      <ix-button
                        variant="secondary"
                        outline
                        data-testid="remove-member"
                        (click)="removeMember(m)"
                        >Remove</ix-button
                      >
                    </td>
                  }
                </tr>
              }
            </tbody>
          </table>
        }
        @if (editable()) {
          <div class="toolbar">
            <ix-select
              data-testid="member-service-select"
              label="Service"
              [value]="pickedService"
              (valueChange)="pickService($event.detail)"
            >
              @for (s of services(); track s.id) {
                <ix-select-item [label]="s.name" [value]="s.id" />
              }
            </ix-select>
            <ix-select
              data-testid="member-version-select"
              label="Version"
              [disabled]="versions().length === 0"
              [value]="pickedVersion"
              (valueChange)="pickVersion($event.detail)"
            >
              @for (v of versions(); track v.id) {
                <ix-select-item [label]="v.version" [value]="v.id" />
              }
            </ix-select>
            <ix-button data-testid="add-member" (click)="addMember()">Add to train</ix-button>
          </div>
          @if (messages()['member']; as message) {
            <p role="alert" data-testid="error-member">{{ message }}</p>
          }
        }
      </app-form-card>

      <app-form-card heading="Milestones" headingId="milestones-heading" icon="calendar">
        @if (milestones().length === 0) {
          <p class="soft" data-testid="no-milestones">No milestones yet.</p>
        } @else {
          <table class="table" data-testid="milestone-table">
            <caption class="visually-hidden">
              Milestones
            </caption>
            <thead>
              <tr>
                <th scope="col">Name</th>
                <th scope="col">Label</th>
                <th scope="col">Planned</th>
                <th scope="col">Status</th>
                <th scope="col">Reached</th>
                @if (editable()) {
                  <th scope="col">Actions</th>
                }
              </tr>
            </thead>
            <tbody>
              @for (m of milestones(); track m.id) {
                <tr data-testid="milestone-row">
                  <td data-testid="milestone-name">{{ m.name }}</td>
                  <td>{{ m.kind ?? '' }}</td>
                  <td data-testid="milestone-planned">{{ formatDate(m.plannedDate) }}</td>
                  <td data-testid="milestone-state">{{ stateOf(m) }}</td>
                  <td data-testid="milestone-reached">
                    {{ formatDateTime(m.reachedAt) }}
                  </td>
                  @if (editable()) {
                    <td>
                      <div class="actions">
                        @if (m.state === 'open') {
                          <ix-button
                            variant="secondary"
                            outline
                            data-testid="reach-milestone"
                            (click)="reach(m)"
                            >Mark reached</ix-button
                          >
                        }
                        <ix-button
                          variant="secondary"
                          outline
                          data-testid="edit-milestone"
                          (click)="openMilestone(m)"
                          >Edit</ix-button
                        >
                        <ix-button
                          variant="secondary"
                          outline
                          data-testid="delete-milestone"
                          (click)="askDelete(m)"
                          >Delete</ix-button
                        >
                      </div>
                    </td>
                  }
                </tr>
              }
            </tbody>
          </table>
        }
        @if (editable()) {
          <ix-button variant="secondary" data-testid="add-milestone" (click)="openMilestone(null)"
            >Add milestone</ix-button
          >
        }
        @if (messages()['milestone']; as message) {
          <p role="alert" data-testid="error-milestone">{{ message }}</p>
        }
      </app-form-card>
    }

    <ix-modal size="720" data-testid="milestone-dialog">
      <ix-modal-header>{{ editingMilestone ? 'Edit milestone' : 'New milestone' }}</ix-modal-header>
      <ix-modal-content>
        @if (messages()['milestoneForm']; as message) {
          <p role="alert" data-testid="error-milestone-form">{{ message }}</p>
        }
        <ix-input
          data-testid="milestone-name-input"
          label="Name"
          [disabled]="!!editingMilestone"
          [value]="mName"
          (valueChange)="mName = $event.detail"
        ></ix-input>
        @if (messages()['mName']; as message) {
          <p role="alert" data-testid="error-m-name">{{ message }}</p>
        }
        <ix-input
          data-testid="milestone-kind-input"
          label="Label (for example code-freeze)"
          [value]="mKind"
          (valueChange)="mKind = $event.detail"
        ></ix-input>
        @if (messages()['mKind']; as message) {
          <p role="alert" data-testid="error-m-kind">{{ message }}</p>
        }
        <ix-input
          data-testid="milestone-date-input"
          label="Planned date"
          type="date"
          [value]="mDate"
          (valueChange)="mDate = $event.detail"
        ></ix-input>
        @if (messages()['mDate']; as message) {
          <p role="alert" data-testid="error-m-date">{{ message }}</p>
        }
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" (click)="dialog('milestoneDialog').dismissModal()"
          >Cancel</ix-button
        >
        <ix-button data-testid="save-milestone" (click)="saveMilestone()">Save</ix-button>
      </ix-modal-footer>
    </ix-modal>

    <ix-modal size="720" data-testid="delete-dialog">
      <ix-modal-header>Delete milestone</ix-modal-header>
      <ix-modal-content>
        <p>Delete the milestone {{ deleting?.name }}? This cannot be undone.</p>
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" (click)="dialog('deleteDialog').dismissModal()"
          >Cancel</ix-button
        >
        <ix-button data-testid="confirm-delete" (click)="deleteMilestone()">Delete</ix-button>
      </ix-modal-footer>
    </ix-modal>

    <ix-modal size="720" data-testid="conflict-dialog">
      <ix-modal-header>Changed by someone else</ix-modal-header>
      <ix-modal-content>
        <p>
          This train changed after you opened it, so your change was not saved. Reload to see the
          current train; your unsaved edits are dropped.
        </p>
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" (click)="dialog('conflictDialog').dismissModal()"
          >Keep editing</ix-button
        >
        <ix-button data-testid="reload" (click)="reload()">Reload</ix-button>
      </ix-modal-footer>
    </ix-modal>
  `,
  styles: `
    .note {
      padding: var(--theme-space-3, 0.75rem) var(--theme-space-4, 1rem);
      border: 1px solid var(--si-sys-color-border-3);
    }
    .toolbar,
    .actions {
      display: flex;
      flex-wrap: wrap;
      align-items: flex-end;
      gap: var(--theme-space-2, 0.5rem);
      margin-block: var(--theme-space-3, 0.75rem);
    }
    .chip {
      display: inline-block;
      margin-inline-end: var(--theme-space-2, 0.5rem);
      white-space: nowrap;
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
export class TrainPage implements OnInit {
  protected readonly formatDate = formatDate;
  protected readonly formatDateTime = formatDateTime;
  private readonly api = inject(TRAINS_API);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  protected readonly session = inject(SessionService);

  protected projectId = '';
  private trainId = '';
  private etag = '';

  protected readonly train = signal<TrainInfo | null>(null);
  protected readonly members = signal<MemberInfo[]>([]);
  protected readonly milestones = signal<MilestoneInfo[]>([]);
  protected readonly services = signal<ServiceRef[]>([]);
  protected readonly versions = signal<{ id: string; version: string }[]>([]);
  protected readonly error = signal<ApiError | null>(null);
  protected readonly messages = signal<Record<string, string>>({});
  protected readonly label = stateLabel;

  protected startDate = '';
  protected endDate = '';
  protected description = '';
  protected pickedService = '';
  protected pickedVersion = '';
  protected mName = '';
  protected mKind = '';
  protected mDate = '';
  protected editingMilestone: MilestoneInfo | null = null;
  protected deleting: MilestoneInfo | null = null;

  protected editable(): boolean {
    return this.session.canWrite() && this.train()?.archived === false;
  }

  protected stateOf(m: MilestoneInfo): string {
    return milestoneState(m);
  }

  protected dialog(name: (typeof DIALOGS)[number]): Modal {
    return this.host.nativeElement.querySelectorAll('ix-modal')[
      DIALOGS.indexOf(name)
    ] as unknown as Modal;
  }

  protected go(event: Event, commands: string[]): void {
    event.preventDefault();
    void this.router.navigate(commands);
  }

  async ngOnInit(): Promise<void> {
    const params = this.route.snapshot.paramMap;
    this.projectId = params.get('projectId') ?? '';
    this.trainId = params.get('trainId') ?? '';
    await this.load();
    if (this.session.canWrite()) {
      try {
        this.services.set(await this.api.services(this.projectId));
      } catch {
        this.services.set([]);
      }
    }
  }

  private async load(): Promise<void> {
    try {
      const [{ train, etag }, members, milestones] = await Promise.all([
        this.api.train(this.trainId),
        this.api.members(this.trainId),
        this.api.milestones(this.trainId),
      ]);
      this.adopt(train, etag);
      this.members.set(members);
      this.milestones.set(milestones);
      this.error.set(null);
    } catch (e) {
      this.error.set(this.asError(e));
    }
  }

  private adopt(train: TrainInfo, etag: string): void {
    this.train.set(train);
    this.etag = etag;
    this.startDate = train.startDate;
    this.endDate = train.endDate;
    this.description = train.description ?? '';
  }

  private asError(e: unknown): ApiError {
    return e instanceof ApiError ? e : new ApiError(0, 'Request failed');
  }

  private problems(e: unknown): FieldProblem[] {
    const problem = this.asError(e);
    return problem.errors.length
      ? problem.errors
      : [{ pointer: '', message: problem.detail ?? problem.title }];
  }

  protected async reload(): Promise<void> {
    await this.dialog('conflictDialog').dismissModal();
    this.messages.set({});
    await this.load();
  }

  /** A change to the train itself; a 412 opens the conflict dialog. */
  private async change(body: TrainChange): Promise<boolean> {
    this.messages.set({});
    try {
      await this.api.update(this.trainId, this.etag, body);
      const { train, etag } = await this.api.train(this.trainId);
      this.adopt(train, etag);
      return true;
    } catch (e) {
      if (this.asError(e).status === 412) {
        void this.dialog('conflictDialog').showModal();
      } else {
        const errors = fieldErrors(this.problems(e));
        this.messages.set({
          startDate: errors['startDate'] ?? '',
          endDate: errors['endDate'] ?? '',
          description: errors['description'] ?? '',
          form: errors['form'] ?? '',
        });
      }
      return false;
    }
  }

  protected async saveDetails(): Promise<void> {
    const t = this.train();
    if (!t) return;
    const problems = checkTrain({
      name: t.name,
      startDate: this.startDate,
      endDate: this.endDate,
      description: this.description,
    });
    this.messages.set(problems);
    if (Object.keys(problems).length > 0) return;
    await this.change({
      startDate: this.startDate,
      endDate: this.endDate,
      description: this.description,
    });
  }

  protected async setArchived(archived: boolean): Promise<void> {
    await this.change({ archived });
  }

  // Members

  protected async pickService(value: string | string[]): Promise<void> {
    this.pickedService = Array.isArray(value) ? value[0] : value;
    this.pickedVersion = '';
    this.versions.set([]);
    try {
      this.versions.set(await this.api.versions(this.pickedService));
    } catch (e) {
      this.messages.update((m) => ({ ...m, member: this.problems(e)[0].message }));
    }
  }

  protected pickVersion(value: string | string[]): void {
    this.pickedVersion = Array.isArray(value) ? value[0] : value;
  }

  protected async addMember(): Promise<void> {
    this.messages.update((m) => ({ ...m, member: '' }));
    if (!this.pickedVersion) {
      this.messages.update((m) => ({ ...m, member: 'Choose a service and a version.' }));
      return;
    }
    try {
      await this.api.addMember(this.trainId, this.pickedVersion);
      this.members.set(await this.api.members(this.trainId));
    } catch (e) {
      this.messages.update((m) => ({ ...m, member: this.problems(e)[0].message }));
    }
  }

  protected async removeMember(member: MemberInfo): Promise<void> {
    try {
      await this.api.removeMember(this.trainId, member.id);
      this.members.set(await this.api.members(this.trainId));
    } catch (e) {
      this.messages.update((m) => ({ ...m, member: this.problems(e)[0].message }));
    }
  }

  // Milestones

  protected openMilestone(milestone: MilestoneInfo | null): void {
    this.editingMilestone = milestone;
    this.mName = milestone?.name ?? '';
    this.mKind = milestone?.kind ?? '';
    this.mDate = milestone?.plannedDate ?? '';
    this.messages.update((m) => ({ ...m, mName: '', mKind: '', mDate: '', milestoneForm: '' }));
    void this.dialog('milestoneDialog').showModal();
  }

  protected async saveMilestone(): Promise<void> {
    const problems = checkMilestone({
      name: this.mName,
      kind: this.mKind,
      plannedDate: this.mDate,
    });
    this.messages.update((m) => ({
      ...m,
      mName: problems['name'] ?? '',
      mKind: problems['kind'] ?? '',
      mDate: problems['plannedDate'] ?? '',
      milestoneForm: '',
    }));
    if (Object.keys(problems).length > 0) return;
    try {
      await this.api.putMilestone(this.trainId, {
        name: this.mName,
        plannedDate: this.mDate,
        ...(this.mKind ? { kind: this.mKind } : {}),
      });
      await this.dialog('milestoneDialog').dismissModal();
      this.milestones.set(await this.api.milestones(this.trainId));
    } catch (e) {
      this.messages.update((m) => ({ ...m, milestoneForm: this.problems(e)[0].message }));
    }
  }

  protected async reach(milestone: MilestoneInfo): Promise<void> {
    this.messages.update((m) => ({ ...m, milestone: '' }));
    try {
      await this.api.reached(this.trainId, milestone.name, {});
      this.milestones.set(await this.api.milestones(this.trainId));
    } catch (e) {
      this.messages.update((m) => ({ ...m, milestone: this.problems(e)[0].message }));
    }
  }

  protected askDelete(milestone: MilestoneInfo): void {
    this.deleting = milestone;
    void this.dialog('deleteDialog').showModal();
  }

  protected async deleteMilestone(): Promise<void> {
    if (!this.deleting) return;
    this.messages.update((m) => ({ ...m, milestone: '' }));
    try {
      await this.api.deleteMilestone(this.trainId, this.deleting.name);
      await this.dialog('deleteDialog').dismissModal();
      this.milestones.set(await this.api.milestones(this.trainId));
    } catch (e) {
      await this.dialog('deleteDialog').dismissModal();
      this.messages.update((m) => ({ ...m, milestone: this.problems(e)[0].message }));
    }
  }
}
