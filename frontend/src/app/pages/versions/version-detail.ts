import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  ElementRef,
  OnInit,
  computed,
  inject,
  signal,
} from '@angular/core';
import { ActivatedRoute, Router } from '@angular/router';
import { ApiError, FieldProblem } from '../../api/api';
import {
  EventRecord,
  NewEvent,
  VERSIONS_API,
  VersionChange,
  VersionInfo,
  provideVersionsApi,
} from '../../api/versions-api';
import { SessionService } from '../../auth/session.service';
import { ErrorState } from '../../states/error-state';
import { fieldErrors } from '../projects/projects.logic';
import { checkTag } from '../settings/settings.logic';
import { MarkdownView } from './markdown-view';
import { DependentsPanel } from './dependents-panel';
import { SbomPanel } from './sbom-panel';
import {
  EventInfo,
  EventKind,
  checkEvent,
  historyOf,
  liveEvent,
  stateLabel,
} from './versions.logic';

interface Modal {
  showModal(): Promise<void>;
  dismissModal(): Promise<void>;
}

const NOTES_MAX = 65536;
const DIALOGS = ['eventDialog', 'withdrawDialog', 'conflictDialog'] as const;

/**
 * One version (T4.6): release notes (markdown, edited with a preview and shown
 * sanitized), tags, withdraw and restore, and the stage timeline with its full
 * history. A correction is a new event that supersedes the old one and asks for a
 * reason. Every change carries the ETag it was read with; a 412 opens the
 * conflict dialog instead of overwriting someone else's change.
 */
@Component({
  selector: 'app-version-detail',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideVersionsApi()],
  imports: [DependentsPanel, ErrorState, MarkdownView, SbomPanel],
  template: `
    <a
      [href]="'/projects/' + projectId + '/services/' + (version()?.serviceId ?? '') + '/versions'"
      (click)="
        go($event, ['/projects', projectId, 'services', version()?.serviceId ?? '', 'versions'])
      "
      >Back to the versions</a
    >
    @if (error(); as e) {
      <app-error-state [title]="e.title" [traceId]="e.traceId" />
    } @else if (version(); as v) {
      <h1 class="ix-text-h1" data-testid="version-title">{{ v.serviceName }} {{ v.version }}</h1>
      @if (v.archived) {
        <p class="note" role="note" data-testid="archived-note">
          This version is withdrawn. It accepts no new stage events; its history stays.
        </p>
      }
      @if (session.canWrite()) {
        <div class="toolbar">
          @if (v.archived) {
            <ix-button variant="secondary" data-testid="restore" (click)="restore()"
              >Restore version</ix-button
            >
          } @else {
            <ix-button variant="secondary" data-testid="withdraw" (click)="openWithdraw()"
              >Withdraw version</ix-button
            >
          }
        </div>
      }
      @if (messages()['form']; as message) {
        <p role="alert" data-testid="error-form">{{ message }}</p>
      }

      <section aria-labelledby="notes-heading">
        <h2 id="notes-heading" class="ix-text-h2">Release notes</h2>
        @if (editing()) {
          <ix-textarea
            data-testid="notes-input"
            label="Release notes (Markdown)"
            rows="10"
            [value]="notes"
            (valueChange)="notes = $event.detail"
          ></ix-textarea>
          @if (messages()['notes']; as message) {
            <p role="alert" data-testid="error-notes">{{ message }}</p>
          }
          @if (preview()) {
            <app-markdown class="notes" data-testid="notes-preview" [source]="draftNotes()" />
          }
          <div class="toolbar">
            <ix-button variant="secondary" data-testid="toggle-preview" (click)="togglePreview()">{{
              preview() ? 'Hide preview' : 'Preview'
            }}</ix-button>
            <ix-button data-testid="save-notes" (click)="saveNotes()">Save notes</ix-button>
            <ix-button variant="secondary" data-testid="cancel-notes" (click)="cancelNotes()"
              >Cancel</ix-button
            >
          </div>
        } @else {
          @if (v.releaseNotes) {
            <app-markdown class="notes" data-testid="notes" [source]="v.releaseNotes ?? ''" />
          } @else {
            <p class="soft" data-testid="no-notes">No release notes.</p>
          }
          @if (session.canWrite()) {
            <ix-button variant="secondary" data-testid="edit-notes" (click)="editNotes()"
              >Edit notes</ix-button
            >
          }
        }
      </section>

      <section aria-labelledby="tags-heading">
        <h2 id="tags-heading" class="ix-text-h2">Tags</h2>
        <ul class="list" data-testid="tag-list">
          @for (t of tagEntries(); track t[0]) {
            <li class="row" data-testid="tag-row">
              <span
                ><strong data-testid="tag-key-text">{{ t[0] }}</strong> =
                <span data-testid="tag-value-text">{{ t[1] }}</span></span
              >
              @if (session.canWrite()) {
                <ix-button variant="secondary" data-testid="remove-tag" (click)="removeTag(t[0])"
                  >Remove</ix-button
                >
              }
            </li>
          }
        </ul>
        @if (session.canWrite()) {
          <div class="toolbar">
            <ix-input
              data-testid="tag-key-input"
              label="Key"
              [value]="tagKey"
              (valueChange)="tagKey = $event.detail"
            ></ix-input>
            <ix-input
              data-testid="tag-value-input"
              label="Value"
              [value]="tagValue"
              (valueChange)="tagValue = $event.detail"
            ></ix-input>
            <ix-button data-testid="add-tag" (click)="addTag()">Add tag</ix-button>
          </div>
          @if (messages()['tag']; as message) {
            <p role="alert" data-testid="error-tag">{{ message }}</p>
          }
          <ix-button data-testid="save-tags" [disabled]="!tagsChanged()" (click)="saveTags()"
            >Save tags</ix-button
          >
          @if (messages()['tags']; as message) {
            <p role="alert" data-testid="error-tags">{{ message }}</p>
          }
        }
      </section>

      <section aria-labelledby="timeline-heading">
        <h2 id="timeline-heading" class="ix-text-h2">Stages</h2>
        @for (h of history(); track h.stageId) {
          <article class="stage" data-testid="stage-card" [attr.aria-label]="stageName(h.stageId)">
            <header class="row">
              <h3 class="ix-text-h3" data-testid="stage-name">{{ stageName(h.stageId) }}</h3>
              <span data-testid="stage-state">{{ stateText(h.stageId) }}</span>
              @if (session.canWrite() && !v.archived) {
                <ix-button
                  variant="secondary"
                  data-testid="record-event"
                  (click)="openRecord(h.stageId)"
                  >Record event</ix-button
                >
              }
            </header>
            @if (h.events.length === 0) {
              <p class="soft" data-testid="no-history">No events yet.</p>
            } @else {
              <ol class="list" data-testid="stage-history">
                @for (e of h.events; track e.id) {
                  <li class="row" data-testid="event-row" [class.superseded]="e.superseded">
                    <span data-testid="event-text">{{ eventText(e) }}</span>
                    @if (e.reason) {
                      <span class="soft" data-testid="event-reason">Reason: {{ e.reason }}</span>
                    }
                    <span class="soft"
                      >{{ e.recordedAt.slice(0, 16).replace('T', ' ') }}
                      {{ e.recordedBy?.displayName ?? '' }}</span
                    >
                    @if (e.superseded) {
                      <span data-testid="event-superseded">Replaced</span>
                    } @else if (session.canWrite() && !v.archived) {
                      <ix-button
                        variant="secondary"
                        data-testid="amend-event"
                        (click)="openAmend(e)"
                        >Amend</ix-button
                      >
                    }
                  </li>
                }
              </ol>
            }
          </article>
        }
      </section>
      <app-sbom-panel [versionId]="v.id" />
      <app-dependents-panel [versionId]="v.id" />
    }

    <ix-modal data-testid="event-dialog">
      <ix-modal-header>{{ amending() ? 'Amend event' : 'Record event' }}</ix-modal-header>
      <ix-modal-content>
        <p data-testid="event-stage">{{ stageName(draftStage) }}</p>
        @if (messages()['event']; as message) {
          <p role="alert" data-testid="error-event">{{ message }}</p>
        }
        <ix-select
          data-testid="event-kind"
          label="What happened"
          [value]="kind"
          (valueChange)="pickKind($event.detail)"
        >
          <ix-select-item label="Planned" value="planned" />
          <ix-select-item label="Released" value="released" />
          <ix-select-item label="Skipped" value="skipped" />
        </ix-select>
        @if (kind === 'planned') {
          <ix-input
            data-testid="event-date"
            label="Planned date"
            type="date"
            [value]="plannedDate"
            (valueChange)="plannedDate = $event.detail"
            [class.ix-invalid]="!!messages()['plannedDate']"
          ></ix-input>
          @if (messages()['plannedDate']; as message) {
            <p role="alert" data-testid="error-date">{{ message }}</p>
          }
        }
        @if (kind === 'released') {
          <ix-input
            data-testid="event-actual"
            label="Released at (blank: now)"
            type="datetime-local"
            [value]="actualAt"
            (valueChange)="actualAt = $event.detail"
          ></ix-input>
        }
        <ix-textarea
          data-testid="event-reason-input"
          [label]="amending() ? 'Reason for the correction' : 'Reason'"
          [value]="reason"
          (valueChange)="reason = $event.detail"
          [class.ix-invalid]="!!messages()['reason']"
        ></ix-textarea>
        @if (messages()['reason']; as message) {
          <p role="alert" data-testid="error-reason">{{ message }}</p>
        }
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" (click)="dialog('eventDialog').dismissModal()"
          >Cancel</ix-button
        >
        <ix-button data-testid="save-event" (click)="saveEvent()">Save</ix-button>
      </ix-modal-footer>
    </ix-modal>

    <ix-modal data-testid="withdraw-dialog">
      <ix-modal-header>Withdraw version</ix-modal-header>
      <ix-modal-content>
        <p>
          Withdraw {{ version()?.version }}? It stays in the history but accepts no new stage
          events. Record a final stage event first if one is missing.
        </p>
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" (click)="dialog('withdrawDialog').dismissModal()"
          >Cancel</ix-button
        >
        <ix-button data-testid="confirm-withdraw" (click)="withdraw()">Withdraw</ix-button>
      </ix-modal-footer>
    </ix-modal>

    <ix-modal data-testid="conflict-dialog">
      <ix-modal-header>Changed by someone else</ix-modal-header>
      <ix-modal-content>
        <p>
          This version changed after you opened it, so your change was not saved. Reload to see the
          current version; your unsaved text is dropped.
        </p>
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button
          variant="secondary"
          data-testid="keep-editing"
          (click)="dialog('conflictDialog').dismissModal()"
          >Keep editing</ix-button
        >
        <ix-button data-testid="reload" (click)="reload()">Reload</ix-button>
      </ix-modal-footer>
    </ix-modal>
  `,
  styles: `
    section {
      margin-block: var(--theme-space-6, 1.5rem);
    }
    .note {
      padding: var(--theme-space-3, 0.75rem) var(--theme-space-4, 1rem);
      border: 1px solid var(--si-sys-color-border-3);
    }
    .toolbar {
      display: flex;
      flex-wrap: wrap;
      align-items: flex-end;
      gap: var(--theme-space-2, 0.5rem);
      margin-block: var(--theme-space-3, 0.75rem);
    }
    .list {
      list-style: none;
      padding: 0;
    }
    .row {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      gap: var(--theme-space-3, 0.75rem);
      padding-block: var(--theme-space-2, 0.5rem);
      border-bottom: 1px solid var(--si-sys-color-border-3);
    }
    .stage {
      margin-block-end: var(--theme-space-4, 1rem);
    }
    .superseded [data-testid='event-text'] {
      text-decoration: line-through;
    }
    .soft {
      color: var(--si-sys-color-text-weak);
    }
    .notes {
      padding: var(--theme-space-3, 0.75rem);
      border: 1px solid var(--si-sys-color-border-3);
      overflow-wrap: anywhere;
    }
  `,
})
export class VersionDetail implements OnInit {
  private readonly api = inject(VERSIONS_API);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  protected readonly session = inject(SessionService);

  protected projectId = '';
  private versionId = '';
  private etag = '';

  protected readonly version = signal<VersionInfo | null>(null);
  protected readonly stages = signal<{ id: string; name: string }[]>([]);
  protected readonly events = signal<EventRecord[]>([]);
  protected readonly error = signal<ApiError | null>(null);
  protected readonly messages = signal<Record<string, string>>({});
  protected readonly editing = signal(false);
  protected readonly preview = signal(false);
  protected readonly tags = signal<Record<string, string>>({});
  protected readonly amending = signal(false);
  protected readonly draftNotes = signal('');

  protected notes = '';
  protected tagKey = '';
  protected tagValue = '';
  protected draftStage = '';
  protected kind: EventKind = 'released';
  protected plannedDate = '';
  protected actualAt = '';
  protected reason = '';
  private amends: EventInfo | null = null;
  private idempotencyKey = '';

  protected readonly history = computed(() =>
    historyOf(
      this.events(),
      this.stages().map((s) => s.id),
    ),
  );

  protected go(event: Event, commands: string[]): void {
    event.preventDefault();
    void this.router.navigate(commands);
  }

  protected dialog(name: (typeof DIALOGS)[number]): Modal {
    return this.host.nativeElement.querySelectorAll('ix-modal')[
      DIALOGS.indexOf(name)
    ] as unknown as Modal;
  }

  async ngOnInit(): Promise<void> {
    const params = this.route.snapshot.paramMap;
    this.projectId = params.get('projectId') ?? '';
    this.versionId = params.get('versionId') ?? '';
    await this.load();
  }

  private async load(): Promise<void> {
    try {
      const [{ version, etag }, stages, events] = await Promise.all([
        this.api.version(this.versionId),
        this.api.stages(this.projectId),
        this.api.events(this.versionId),
      ]);
      this.adopt(version, etag);
      this.stages.set(stages.map((s) => ({ id: s.id, name: s.name })));
      this.events.set(events);
      this.error.set(null);
    } catch (e) {
      this.error.set(this.asError(e));
    }
  }

  private adopt(version: VersionInfo, etag: string): void {
    this.version.set(version);
    this.etag = etag;
    this.tags.set({ ...version.tags });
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

  protected stageName(id: string): string {
    return this.stages().find((s) => s.id === id)?.name ?? '';
  }

  protected stateText(stageId: string): string {
    const status = this.version()?.stages.find((s) => s.stageId === stageId);
    return status ? stateLabel(status.state) : stateLabel('notPlanned');
  }

  protected eventText(e: EventInfo): string {
    switch (e.kind) {
      case 'planned':
        return `Planned for ${e.plannedDate}`;
      case 'released':
        return `Released ${e.actualAt?.slice(0, 16).replace('T', ' ')}`;
      default:
        return 'Skipped';
    }
  }

  /** Runs a change with the ETag; a 412 opens the conflict dialog, other problems go to `field`. */
  private async change(field: string, body: VersionChange): Promise<boolean> {
    this.messages.update((m) => ({ ...m, [field]: '', form: '' }));
    try {
      const updated = await this.api.update(this.versionId, this.etag, body);
      this.adopt(updated, (await this.api.version(this.versionId)).etag);
      return true;
    } catch (e) {
      if (this.asError(e).status === 412) {
        void this.dialog('conflictDialog').showModal();
      } else {
        this.messages.update((m) => ({ ...m, [field]: this.problems(e)[0].message }));
      }
      return false;
    }
  }

  protected async reload(): Promise<void> {
    await this.dialog('conflictDialog').dismissModal();
    this.editing.set(false);
    this.messages.set({});
    await this.load();
  }

  // Release notes

  protected editNotes(): void {
    this.notes = this.version()?.releaseNotes ?? '';
    this.draftNotes.set(this.notes);
    this.preview.set(false);
    this.messages.update((m) => ({ ...m, notes: '' }));
    this.editing.set(true);
  }

  protected togglePreview(): void {
    this.draftNotes.set(this.notes);
    this.preview.update((on) => !on);
  }

  protected cancelNotes(): void {
    this.editing.set(false);
  }

  protected async saveNotes(): Promise<void> {
    if (this.notes.length > NOTES_MAX) {
      this.messages.update((m) => ({ ...m, notes: 'The notes must be at most 65536 characters.' }));
      return;
    }
    if (await this.change('notes', { releaseNotes: this.notes })) this.editing.set(false);
  }

  // Tags

  protected tagEntries(): [string, string][] {
    return Object.entries(this.tags()).sort(([a], [b]) => a.localeCompare(b));
  }

  protected tagsChanged(): boolean {
    const saved = this.version()?.tags ?? {};
    const now = this.tags();
    const keys = Object.keys(now);
    return keys.length !== Object.keys(saved).length || keys.some((k) => saved[k] !== now[k]);
  }

  protected addTag(): void {
    const key = this.tagKey.trim();
    const message = checkTag(key, this.tagValue, this.tags());
    this.messages.update((m) => ({ ...m, tag: message ?? '' }));
    if (message) return;
    this.tags.update((t) => ({ ...t, [key]: this.tagValue }));
    this.tagKey = '';
    this.tagValue = '';
  }

  protected removeTag(key: string): void {
    this.tags.update((t) => Object.fromEntries(Object.entries(t).filter(([k]) => k !== key)));
  }

  protected async saveTags(): Promise<void> {
    await this.change('tags', { tags: this.tags() });
  }

  // Withdraw and restore

  protected openWithdraw(): void {
    void this.dialog('withdrawDialog').showModal();
  }

  protected async withdraw(): Promise<void> {
    const done = await this.change('form', { archived: true });
    if (done) await this.dialog('withdrawDialog').dismissModal();
  }

  protected async restore(): Promise<void> {
    await this.change('form', { archived: false });
  }

  // Stage events

  protected openRecord(stageId: string): void {
    this.amends = null;
    this.amending.set(false);
    this.draftStage = stageId;
    this.kind = 'released';
    this.plannedDate = '';
    this.actualAt = '';
    this.reason = '';
    this.open();
  }

  protected openAmend(event: EventInfo): void {
    const live = liveEvent(this.events(), event.stageId);
    this.amends = live ?? event;
    this.amending.set(true);
    this.draftStage = event.stageId;
    this.kind = this.amends.kind;
    this.plannedDate = this.amends.plannedDate ?? '';
    this.actualAt = '';
    this.reason = '';
    this.open();
  }

  private open(): void {
    this.idempotencyKey = crypto.randomUUID();
    this.messages.update((m) => ({ ...m, event: '', plannedDate: '', reason: '' }));
    void this.dialog('eventDialog').showModal();
  }

  protected pickKind(value: string | string[]): void {
    const v = Array.isArray(value) ? value[0] : value;
    if (v === 'planned' || v === 'released' || v === 'skipped') this.kind = v;
  }

  protected async saveEvent(): Promise<void> {
    const problems = checkEvent(
      { kind: this.kind, plannedDate: this.plannedDate, reason: this.reason },
      this.amending(),
    );
    this.messages.update((m) => ({ ...m, event: '', plannedDate: '', reason: '', ...problems }));
    if (Object.keys(problems).length > 0) return;
    const body: NewEvent = {
      stageId: this.draftStage,
      kind: this.kind,
      ...(this.kind === 'planned' ? { plannedDate: this.plannedDate } : {}),
      ...(this.kind === 'released' && this.actualAt
        ? { actualAt: new Date(this.actualAt).toISOString() }
        : {}),
      ...(this.reason.trim() ? { reason: this.reason.trim() } : {}),
      ...(this.amends ? { supersedes: this.amends.id } : {}),
    };
    try {
      await this.api.record(this.versionId, this.idempotencyKey, body);
      await this.dialog('eventDialog').dismissModal();
      const [{ version, etag }, events] = await Promise.all([
        this.api.version(this.versionId),
        this.api.events(this.versionId),
      ]);
      this.adopt(version, etag);
      this.events.set(events);
    } catch (e) {
      const errors = fieldErrors(this.problems(e));
      this.messages.update((m) => ({
        ...m,
        plannedDate: errors['plannedDate'] ?? '',
        reason: errors['reason'] ?? '',
        event: errors['form'] ?? '',
      }));
    }
  }
}
