import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  inject,
  input,
  output,
  signal,
  viewChild,
} from '@angular/core';
import { Router } from '@angular/router';
import { ApiError, SETTINGS_API } from '../../api/api';
import type { ReleaseSummary } from '../../api/generated/types.gen';
import { provideSettingsApi } from '../../api/settings-api';
import { VERSIONS_API } from '../../api/versions-api';
import { SessionService } from '../../auth/session.service';
import { type AttributesEdit, AttributeEditorPanel } from '../../shared/attribute-editor';
import { ConfirmDialog } from '../../shared/confirm-dialog';
import { AppInput, AppSelect, AppTextarea } from '../../shared/fields';
import { AppModal } from '../../shared/modal';
import { ContextMenu } from '../dashboard/context-menu';
import { fieldErrors } from '../projects/projects.logic';
import { type EventKind, checkEvent } from '../versions/versions.logic';
import { eventOf } from './release-form.logic';
import { defaultStage, releaseMenu } from './release-menu.logic';

type Form = 'event' | 'tags' | 'description';

interface Draft {
  stageId: string;
  kind: EventKind;
  date: string;
  actualAt: string;
  reason: string;
  description: string;
}

const EMPTY: Draft = {
  stageId: '',
  kind: 'released',
  date: '',
  actualAt: '',
  reason: '',
  description: '',
};

/** What the plan-or-release form needs of a release. */
export type Plannable = Pick<
  ReleaseSummary,
  'serviceVersionId' | 'serviceName' | 'version' | 'stages' | 'nextStage'
>;

export interface MenuRequest {
  id: string;
  x: number;
  y: number;
}

function textOf(e: unknown): string {
  const error = e instanceof ApiError ? e : new ApiError(0, 'Request failed');
  if (error.status === 412) {
    return 'Someone else changed it in the meantime. Close the form and open it again.';
  }
  const text = error.errors[0]?.message ?? error.detail ?? error.title;
  return error.traceId ? `${text} (trace ${error.traceId})` : text;
}

/** The menu of a release row and the forms it opens (REQ-REL-011). */
@Component({
  selector: 'app-release-actions',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideSettingsApi()],
  imports: [
    AppInput,
    AppModal,
    AppSelect,
    AppTextarea,
    AttributeEditorPanel,
    ConfirmDialog,
    ContextMenu,
  ],
  template: `
    <app-context-menu />
    <div class="result">
      <p role="status" data-testid="action-done">{{ done() }}</p>
      @if (undo()) {
        <ix-button variant="secondary" data-testid="action-undo" (click)="runUndo()"
          >Undo</ix-button
        >
      }
    </div>
    @if (failure(); as message) {
      <p role="alert" data-testid="action-failed">{{ message }}</p>
    }
    <app-modal #dialog data-testid="row-dialog">
      <ix-modal-header>{{ title() }}</ix-modal-header>
      <ix-modal-content>
        <div class="form">
          @if (errors()['form']; as message) {
            <p role="alert" data-testid="row-error">{{ message }}</p>
          }
          @switch (form()) {
            @case ('tags') {
              <app-attribute-editor
                [value]="savedTags()"
                [suggestions]="tagKeys()"
                (edited)="tags = $event"
              />
            }
            @case ('description') {
              <app-textarea
                data-testid="row-description"
                label="Description"
                [value]="draft().description"
                (valueChange)="set('description', $event.detail)"
              />
            }
            @case ('event') {
              <app-select
                data-testid="row-stage"
                label="Stage"
                [value]="draft().stageId"
                (valueChange)="set('stageId', one($event.detail))"
              >
                @for (s of stages(); track s.stageId) {
                  <ix-select-item [label]="s.stageName" [value]="s.stageId" />
                }
              </app-select>
              <app-select
                data-testid="row-kind"
                label="State"
                [value]="draft().kind"
                (valueChange)="set('kind', one($event.detail))"
              >
                <ix-select-item label="Planned" value="planned" />
                <ix-select-item label="Released" value="released" />
                <ix-select-item label="Skipped" value="skipped" />
              </app-select>
              @if (draft().kind === 'planned') {
                <app-input
                  data-testid="row-date"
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
                  data-testid="row-actual"
                  label="Release date (blank: now)"
                  type="date"
                  [value]="draft().actualAt"
                  (valueChange)="set('actualAt', $event.detail)"
                />
              }
              <app-textarea
                data-testid="row-reason"
                label="Reason"
                [value]="draft().reason"
                [invalid]="!!errors()['reason']"
                (valueChange)="set('reason', $event.detail)"
              />
              @if (errors()['reason']; as message) {
                <p role="alert">{{ message }}</p>
              }
            }
          }
        </div>
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" data-testid="row-cancel" (click)="dialog.dismissModal()"
          >Cancel</ix-button
        >
        <ix-button data-testid="row-save" [disabled]="busy()" (click)="save()">Save</ix-button>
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
    .result {
      display: flex;
      align-items: center;
      gap: 0.75rem;
    }
    [role='alert'] {
      color: var(--cs-err-text);
    }
  `,
})
export class ReleaseActions {
  /** The releases shown, to find the one a menu was opened on. */
  readonly releases = input.required<readonly ReleaseSummary[]>();
  /** Something was saved: the list reads its data again. */
  readonly changed = output<void>();
  readonly dependencies = output<string>();
  readonly newRelease = output<{ projectId: string; serviceId: string }>();

  private readonly versionsApi = inject(VERSIONS_API);
  private readonly settingsApi = inject(SETTINGS_API);
  private readonly session = inject(SessionService);
  private readonly router = inject(Router);
  private readonly menu = viewChild.required(ContextMenu);
  private readonly dialog = viewChild.required<AppModal>('dialog');
  private readonly confirm = viewChild.required(ConfirmDialog);

  protected readonly form = signal<Form>('event');
  protected readonly title = signal('');
  protected readonly draft = signal<Draft>(EMPTY);
  protected readonly errors = signal<Record<string, string>>({});
  protected readonly stages = signal<ReleaseSummary['stages']>([]);
  protected readonly savedTags = signal<Record<string, string>>({});
  protected readonly tagKeys = signal<string[]>([]);
  protected readonly busy = signal(false);
  protected readonly done = signal('');
  protected readonly failure = signal('');
  /** Takes back the last archive or withdrawal; the lists leave such things out. */
  protected readonly undo = signal<(() => Promise<void>) | null>(null);
  protected tags: AttributesEdit = { value: {}, valid: true };
  /** Sends what the open form holds; its result is the message shown after. */
  private send: () => Promise<string> = async () => '';

  open(request: MenuRequest): void {
    const release = this.releases().find((r) => r.serviceVersionId === request.id);
    if (!release) return;
    const items = releaseMenu(this.session.canWrite());
    this.menu().open(request.x, request.y, items, (id) => void this.run(id, release));
  }

  /** Opens the plan-or-release form with this stage chosen (REQ-VER-016). */
  release(release: Plannable, stageId: string): void {
    this.done.set('');
    this.failure.set('');
    this.undo.set(null);
    this.openEvent(release, stageId);
  }

  protected set(field: keyof Draft, value: string): void {
    this.draft.update((d) => ({ ...d, [field]: value }));
  }

  protected one(value: string | string[]): string {
    return Array.isArray(value) ? (value[0] ?? '') : value;
  }

  private async run(id: string, r: ReleaseSummary): Promise<void> {
    this.done.set('');
    this.failure.set('');
    this.undo.set(null);
    const versionPath = ['/projects', r.projectId, 'versions', r.serviceVersionId];
    try {
      switch (id) {
        case 'open-version':
          await this.router.navigate(versionPath);
          break;
        case 'open-service':
          await this.router.navigate(['/projects', r.projectId, 'services', r.serviceId]);
          break;
        case 'dependencies':
          this.dependencies.emit(r.serviceVersionId);
          break;
        case 'copy-link': {
          const path = this.router.serializeUrl(this.router.createUrlTree(versionPath));
          const url = new URL(path.slice(1), document.baseURI).href;
          // The clipboard can be refused: then show the address to copy by hand.
          await navigator.clipboard.writeText(url).then(
            () => this.done.set('Link copied'),
            () => this.failure.set(`Could not copy. The link is ${url}`),
          );
          break;
        }
        case 'new-release':
          this.newRelease.emit({ projectId: r.projectId, serviceId: r.serviceId });
          break;
        case 'stage-event':
          this.openEvent(r);
          break;
        case 'version-tags':
          await this.openVersionTags(r);
          break;
        case 'service-tags':
        case 'service-description':
          await this.openService(r, id === 'service-tags' ? 'tags' : 'description');
          break;
        case 'withdraw':
          await this.withdraw(r);
          break;
        case 'archive-service':
          await this.archiveService(r);
          break;
      }
    } catch (e) {
      this.failure.set(textOf(e));
    }
  }

  private show(
    form: Form,
    title: string,
    draft: Partial<Draft>,
    send: () => Promise<string>,
  ): void {
    this.form.set(form);
    this.title.set(title);
    this.draft.set({ ...EMPTY, ...draft });
    this.errors.set({});
    this.busy.set(false);
    this.send = send;
    void this.dialog().showModal();
  }

  private openEvent(r: Plannable, stageId = defaultStage(r.stages, r.nextStage?.stageId)): void {
    this.stages.set(r.stages);
    // One key per opened form, so a retry of the same save records nothing twice.
    const key = crypto.randomUUID();
    this.show('event', `Plan or release ${r.serviceName} ${r.version}`, { stageId }, async () => {
      const d = this.draft();
      await this.versionsApi.record(r.serviceVersionId, key, {
        ...eventOf(d),
        ...(d.reason.trim() ? { reason: d.reason.trim() } : {}),
      });
      return 'Release changed';
    });
  }

  private async openVersionTags(r: ReleaseSummary): Promise<void> {
    const { version, etag } = await this.versionsApi.version(r.serviceVersionId);
    this.editTags(version.tags);
    this.show('tags', `Tags of ${r.serviceName} ${r.version}`, {}, async () => {
      await this.versionsApi.update(r.serviceVersionId, etag, { tags: this.tags.value });
      return 'Tags saved';
    });
  }

  private editTags(tags: Record<string, string>): void {
    this.tags = { value: tags, valid: true };
    this.savedTags.set({ ...tags });
    this.tagKeys.set([...new Set(this.releases().flatMap((r) => Object.keys(r.tags)))].sort());
  }

  private async openService(r: ReleaseSummary, form: 'tags' | 'description'): Promise<void> {
    const { service, etag } = await this.settingsApi.service(r.serviceId);
    const save = async (body: { tags?: Record<string, string>; description?: string }) => {
      await this.settingsApi.updateService(r.serviceId, etag, body);
      return `${r.serviceName} saved`;
    };
    if (form === 'tags') {
      this.editTags(service.tags);
      this.show('tags', `Tags of the service ${r.serviceName}`, {}, () =>
        save({ tags: this.tags.value }),
      );
    } else {
      this.show(
        'description',
        `Description of the service ${r.serviceName}`,
        { description: service.description ?? '' },
        () => save({ description: this.draft().description }),
      );
    }
  }

  private async withdraw(r: ReleaseSummary): Promise<void> {
    const name = `${r.serviceName} ${r.version}`;
    const yes = await this.confirm().ask(
      'Withdraw version',
      `Withdraw ${name}? It leaves the list on all stages, keeps its history and can be restored on its page.`,
      'Withdraw',
    );
    if (!yes) return;
    const set = async (archived: boolean) => {
      const { etag } = await this.versionsApi.version(r.serviceVersionId);
      await this.versionsApi.update(r.serviceVersionId, etag, { archived });
    };
    await set(true);
    this.saved(`${name} withdrawn`, () => set(false), `${name} restored`);
  }

  private async archiveService(r: ReleaseSummary): Promise<void> {
    const yes = await this.confirm().ask(
      'Archive service',
      `Archive the service ${r.serviceName} of ${r.projectName}? All its versions leave the lists, not only ${r.version}. The history is kept. You can undo this only until you leave the page.`,
      'Archive',
    );
    if (!yes) return;
    const set = async (archived: boolean) => {
      const { etag } = await this.settingsApi.service(r.serviceId);
      await this.settingsApi.updateService(r.serviceId, etag, { archived });
    };
    await set(true);
    this.saved(`${r.serviceName} archived`, () => set(false), `${r.serviceName} restored`);
  }

  private saved(text: string, undo?: () => Promise<void>, undone = ''): void {
    this.done.set(text);
    this.undo.set(
      undo
        ? async () => {
            await undo();
            this.saved(undone);
          }
        : null,
    );
    this.changed.emit();
  }

  protected async runUndo(): Promise<void> {
    const undo = this.undo();
    this.undo.set(null);
    this.failure.set('');
    try {
      await undo?.();
    } catch (e) {
      this.failure.set(textOf(e));
      this.undo.set(undo);
    }
  }

  private problems(): Record<string, string> {
    const d = this.draft();
    if (this.form() === 'event') {
      return checkEvent({ kind: d.kind, plannedDate: d.date, reason: d.reason }, false);
    }
    // The editor marks the wrong row itself.
    return this.form() === 'tags' && !this.tags.valid ? { form: 'Correct the marked tags.' } : {};
  }

  protected async save(): Promise<void> {
    if (this.busy()) return;
    const problems = this.problems();
    this.errors.set(problems);
    if (Object.keys(problems).length > 0) return;
    this.busy.set(true);
    try {
      const text = await this.send();
      await this.dialog().dismissModal();
      this.saved(text);
    } catch (e) {
      const fields = e instanceof ApiError && e.status !== 412 ? fieldErrors(e.errors) : {};
      const shown = ['plannedDate', 'reason'].filter((f) => fields[f]);
      this.errors.set(
        this.form() === 'event' && shown.length > 0
          ? Object.fromEntries(shown.map((f) => [f, fields[f]]))
          : { form: textOf(e) },
      );
    } finally {
      this.busy.set(false);
    }
  }
}
