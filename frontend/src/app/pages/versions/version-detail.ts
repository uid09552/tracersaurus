import { AppInput, AppSelect, AppTextarea } from '../../shared/fields';
import { AppModal } from '../../shared/modal';
import { Location } from '@angular/common';
import { formatDate, formatDateTime } from '../../shared/dates';
import { Icon } from '../dashboard/icon';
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
import { AttributeEditorPanel, AttributesEdit } from '../../shared/attribute-editor';
import { MarkdownView } from './markdown-view';
import { DependentsPanel } from './dependents-panel';
import { HistoryTable } from '../../shared/history-table';
import { SbomPanel } from './sbom-panel';
import { ComponentsPanel } from './components-panel';
import {
  amendTarget,
  backLabel,
  EventInfo,
  EventKind,
  checkEvent,
  historyOf,
  isDone,
  isPublished,
  statusLabel,
  stateLabel,
  releasedAt,
  rollbackTime,
} from './versions.logic';
import { BoardEntry, BoardPanel } from '../../shared/board';
import { linkOf } from '../../shared/tags';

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
function cameFrom(router: Router): { url: string; label: string } | null {
  const url = router.getCurrentNavigation()?.previousNavigation?.finalUrl?.toString();
  const label = url ? backLabel(url) : null;
  return url && label ? { url, label } : null;
}

@Component({
  selector: 'app-version-detail',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideVersionsApi()],
  imports: [
    AppInput,
    AppSelect,
    AppTextarea,
    AppModal,
    ComponentsPanel,
    Icon,
    BoardPanel,
    AttributeEditorPanel,
    DependentsPanel,
    HistoryTable,
    ErrorState,
    MarkdownView,
    SbomPanel,
  ],
  template: `
    <div class="way">
      <a class="back-link" data-testid="back" [href]="backHref()" (click)="goBack($event)"
        ><app-icon name="back" />Back to
        {{ came?.label ?? (version() ? 'service' : 'Dashboard') }}</a
      >
      @if (version(); as v) {
        <nav aria-label="Breadcrumb">
          <ol class="crumbs">
            <li>
              <a
                data-testid="crumb-dashboard"
                [href]="dashboardHref()"
                (click)="follow($event, dashboardHref())"
                >Dashboard</a
              >
            </li>
            <li>
              <a
                data-testid="crumb-service"
                [href]="serviceHref(v)"
                (click)="follow($event, serviceHref(v))"
                >{{ v.serviceName || 'Service' }}</a
              >
            </li>
            <li aria-current="page">{{ v.version }}</li>
          </ol>
        </nav>
      }
    </div>
    @if (error(); as e) {
      <app-error-state [title]="e.title" [traceId]="e.traceId" />
    } @else if (version(); as v) {
      <div class="head">
        <app-icon class="head-icon" name="cube" [size]="48" />
        <div class="head-text">
          <div class="title-row">
            <h1 class="ix-text-h1" data-testid="version-title">
              {{ v.serviceName }} {{ v.version }}
            </h1>
            <span class="status" data-testid="version-status" [attr.data-state]="status()">{{
              status()
            }}</span>
          </div>
          <p class="soft">Manage release notes, tags and stages</p>
        </div>
        <ol class="stepper" aria-label="Release progress">
          @for (s of steps(); track s.id) {
            <li [attr.data-phase]="s.phase" [attr.aria-current]="s.phase === 'current' || null">
              <span class="dot" aria-hidden="true">
                @if (s.phase === 'done') {
                  <app-icon name="check" [size]="16" />
                }
              </span>
              <strong>{{ s.name }}</strong>
              <span class="soft">{{ s.date || '—' }}</span>
            </li>
          }
        </ol>
        <div class="head-actions">
          <ix-button variant="secondary" data-testid="view-calendar" (click)="openCalendar()"
            ><app-icon class="btn-icon" name="calendar" />View in Calendar</ix-button
          >
          @if (session.canWrite()) {
            @if (v.archived) {
              <ix-button variant="secondary" data-testid="restore" (click)="restore()"
                >Restore version</ix-button
              >
            } @else {
              <ix-button variant="secondary" data-testid="withdraw" (click)="openWithdraw()"
                >Withdraw version</ix-button
              >
            }
          }
        </div>
      </div>
      @if (v.archived) {
        <p class="note" role="note" data-testid="archived-note">
          This version is withdrawn. It accepts no new stage events; its history stays.
        </p>
      }
      @if (messages()['form']; as message) {
        <p role="alert" data-testid="error-form">{{ message }}</p>
      }

      <app-board [entries]="boardEntries" storageKey="tracersaurus.board.version">
        <div data-board-actions="notes">
          @if (session.canWrite() && !editing()) {
            <ix-button variant="secondary" data-testid="edit-notes" (click)="editNotes()">{{
              v.releaseNotes ? 'Edit notes' : 'Add release notes'
            }}</ix-button>
          }
        </div>
        <div data-board-item="notes" id="section-notes">
          <div class="notes-body">
            @if (editing()) {
              <app-textarea
                data-testid="notes-input"
                label="Release notes (Markdown)"
                [rows]="10"
                [value]="notes"
                (valueChange)="notes = $event.detail"
              ></app-textarea>
              @if (messages()['notes']; as message) {
                <p role="alert" data-testid="error-notes">{{ message }}</p>
              }
              @if (preview()) {
                <app-markdown data-testid="notes-preview" [source]="draftNotes()" />
              }
              <div class="toolbar">
                <ix-button
                  variant="secondary"
                  data-testid="toggle-preview"
                  (click)="togglePreview()"
                  >{{ preview() ? 'Hide preview' : 'Preview' }}</ix-button
                >
                <ix-button data-testid="save-notes" (click)="saveNotes()"
                  ><app-icon class="btn-icon" name="save" />Save notes</ix-button
                >
                <ix-button variant="secondary" data-testid="cancel-notes" (click)="cancelNotes()"
                  >Cancel</ix-button
                >
              </div>
            } @else if (v.releaseNotes) {
              <app-markdown data-testid="notes" [source]="v.releaseNotes ?? ''" />
            } @else {
              <p class="soft" data-testid="no-notes">No release notes.</p>
            }
          </div>
        </div>

        <div data-board-item="tags" id="section-tags">
          <div class="card-body">
            @if (!session.canWrite()) {
              <p class="soft">
                {{ tagEntries().length }} {{ tagEntries().length === 1 ? 'tag' : 'tags' }}
              </p>
              <ul class="tags" data-testid="tag-list">
                @for (t of tagEntries(); track t[0]) {
                  <li data-testid="tag-row">
                    @if (linkTo(t[1]); as url) {
                      <a
                        class="tag-chip"
                        data-testid="tag-link"
                        [href]="url.href"
                        target="_blank"
                        rel="noopener noreferrer"
                        >{{ t[0] }} · {{ url.host }}</a
                      >
                    } @else {
                      <span class="tag"
                        ><strong data-testid="tag-key-text">{{ t[0] }}</strong> =
                        <span data-testid="tag-value-text">{{ t[1] }}</span></span
                      >
                    }
                  </li>
                }
              </ul>
            }
            @if (session.canWrite()) {
              <app-attribute-editor [value]="tags()" (edited)="editTags($event)" />
              <ix-button
                data-testid="save-tags"
                [disabled]="!tagsChanged() || !tagsValid()"
                (click)="saveTags()"
                ><app-icon class="btn-icon" name="save" />Save tags</ix-button
              >
              @if (messages()['tags']; as message) {
                <p role="alert" data-testid="error-tags">{{ message }}</p>
              }
            }
          </div>
        </div>

        <div data-board-item="stages" id="section-stages">
          <div class="pipeline">
            @for (h of history(); track h.stageId; let last = $last) {
              <article
                class="stage"
                data-testid="stage-card"
                [attr.data-state]="stateOf(h.stageId)"
                [attr.title]="stateOf(h.stageId) === 'rolledBack' ? 'Rolled back' : null"
                [attr.aria-label]="stageName(h.stageId)"
              >
                <h3 data-testid="stage-name">{{ stageName(h.stageId) }}</h3>
                <span data-testid="stage-state">{{ stateText(h.stageId) }}</span>
                <span class="stage-date">{{ stageDate(h.stageId) }}</span>
                @if (session.canWrite() && !v.archived) {
                  @if (published(h.stageId)) {
                    <ix-button
                      variant="secondary"
                      data-testid="roll-back"
                      (click)="openRollback(h.stageId)"
                      >Roll back</ix-button
                    >
                  } @else if (stateOf(h.stageId) === 'rolledBack') {
                    <ix-button
                      variant="secondary"
                      data-testid="release-again"
                      (click)="openReleaseAgain(h.stageId)"
                      >Release again</ix-button
                    >
                  }
                  <ix-button
                    variant="secondary"
                    data-testid="record-event"
                    (click)="openRecord(h.stageId)"
                    >Record event</ix-button
                  >
                }
                @if (h.events.length === 0) {
                  <span class="soft" data-testid="no-history">No events yet.</span>
                } @else {
                  <details>
                    <summary data-testid="history-toggle">History ({{ h.events.length }})</summary>
                    <ol class="events" data-testid="stage-history">
                      @for (e of h.events; track e.id) {
                        <li data-testid="event-row" [class.superseded]="e.superseded">
                          <span data-testid="event-text">{{ eventText(e) }}</span>
                          @if (e.reason) {
                            <span class="soft" data-testid="event-reason"
                              >Reason: {{ e.reason }}</span
                            >
                          }
                          <span class="soft"
                            >{{ formatDateTime(e.recordedAt) }}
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
                  </details>
                }
              </article>
              @if (!last) {
                <app-icon class="chevron" name="right" [size]="22" />
              }
            }
          </div>
        </div>

        <div data-board-item="components" id="section-dependencies">
          <app-components-panel [versionId]="v.id" />
        </div>
        <div data-board-item="sboms"><app-sbom-panel [versionId]="v.id" /></div>
        <div data-board-item="dependents"><app-dependents-panel [versionId]="v.id" /></div>
        <div data-board-item="history">
          <app-history [filter]="{ serviceVersionId: v.id }" />
        </div>
      </app-board>
    }

    <app-modal size="720" data-testid="event-dialog">
      <ix-modal-header>{{ dialogTitle() }}</ix-modal-header>
      <ix-modal-content>
        <p data-testid="event-stage">{{ stageName(draftStage) }}</p>
        @if (messages()['event']; as message) {
          <p role="alert" data-testid="error-event">{{ message }}</p>
        }
        @if (!fixedKind()) {
          <app-select
            data-testid="event-kind"
            label="What happened"
            [value]="kind"
            (valueChange)="pickKind($event.detail)"
          >
            <ix-select-item label="Planned" value="planned" />
            <ix-select-item label="Released" value="released" />
            <ix-select-item label="Skipped" value="skipped" />
            @if (amendsRollback()) {
              <ix-select-item label="Rolled back" value="rolledBack" />
            }
          </app-select>
        }
        @if (kind === 'planned') {
          <app-input
            data-testid="event-date"
            label="Planned date"
            type="date"
            [value]="plannedDate"
            (valueChange)="plannedDate = $event.detail"
            [invalid]="!!messages()['plannedDate']"
          ></app-input>
          @if (messages()['plannedDate']; as message) {
            <p role="alert" data-testid="error-date">{{ message }}</p>
          }
        }
        @if (kind === 'released') {
          <app-input
            data-testid="event-actual"
            label="Release date (blank: now)"
            type="date"
            [value]="actualAt"
            (valueChange)="actualAt = $event.detail"
          ></app-input>
        }
        @if (kind === 'rolledBack') {
          <app-input
            data-testid="rollback-date"
            label="Rollback date (blank: today)"
            type="date"
            [value]="rollbackDate"
            (valueChange)="rollbackDate = $event.detail"
          ></app-input>
          <app-input
            data-testid="rollback-time"
            label="Time, UTC, as HH:MM (blank: now)"
            placeholder="HH:MM"
            [value]="rollbackClock"
            (valueChange)="rollbackClock = $event.detail"
            [invalid]="!!messages()['actualAt']"
          ></app-input>
        }
        @if (messages()['actualAt']; as message) {
          <p role="alert" data-testid="error-actual">{{ message }}</p>
        }
        <app-textarea
          data-testid="event-reason-input"
          [label]="amending() ? 'Reason for the correction' : 'Reason'"
          [value]="reason"
          (valueChange)="reason = $event.detail"
          [invalid]="!!messages()['reason']"
        ></app-textarea>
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
    </app-modal>

    <app-modal size="720" data-testid="withdraw-dialog">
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
    </app-modal>

    <app-modal size="720" data-testid="conflict-dialog">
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
    </app-modal>
  `,
  styles: `
    .way {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      gap: var(--theme-space-2, 0.5rem) var(--theme-space-6, 1.5rem);
    }
    .crumbs {
      display: flex;
      flex-wrap: wrap;
      margin: 0;
      padding: 0;
      list-style: none;
      color: var(--si-sys-color-text-weak);
    }
    .crumbs li:not(:last-child)::after {
      content: '›';
      margin-inline: var(--theme-space-2, 0.5rem);
    }
    .crumbs a {
      color: var(--si-sys-color-text-accent);
    }
    .head {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      gap: var(--theme-space-4, 1rem);
      margin-block: var(--theme-space-2, 0.5rem);
    }
    .head-icon {
      color: var(--si-sys-color-text-accent);
    }
    .head-text {
      flex: 1 1 16rem;
      min-width: 0;
      overflow-wrap: anywhere;
    }
    .title-row {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      gap: var(--theme-space-3, 0.75rem);
    }
    h1,
    h2,
    h3,
    p {
      margin: 0;
    }
    .soft {
      color: var(--si-sys-color-text-weak);
    }
    .status {
      padding: var(--theme-space-1, 0.25rem) var(--theme-space-4, 1rem);
      border-radius: 999rem;
      border: 1px solid var(--si-sys-color-border-information);
      background: var(--si-sys-color-background-information-subtle);
    }
    .status[data-state='Released'] {
      border-color: var(--si-sys-color-border-success);
      background: var(--si-sys-color-background-success-subtle);
    }
    .status[data-state='Withdrawn'] {
      border-color: var(--si-sys-color-border-warning);
      background: var(--si-sys-color-background-warning-subtle);
    }
    .stepper {
      display: flex;
      flex: 2 1 22rem;
      list-style: none;
      margin: 0;
      padding: 0;
    }
    .stepper li {
      position: relative;
      flex: 1;
      display: flex;
      flex-direction: column;
      align-items: center;
      gap: var(--theme-space-1, 0.25rem);
      text-align: center;
    }
    .stepper li:not(:last-child)::after {
      content: '';
      position: absolute;
      top: 0.7rem;
      left: calc(50% + 0.75rem);
      right: calc(-50% + 0.75rem);
      border-top: 2px solid var(--si-sys-color-border-3);
    }
    .stepper li[data-phase='done']:not(:last-child)::after {
      border-color: var(--si-sys-color-border-accent);
    }
    .dot {
      box-sizing: border-box;
      width: 1.5rem;
      height: 1.5rem;
      border-radius: 50%;
      border: 2px solid var(--si-sys-color-border-3);
      display: flex;
      align-items: center;
      justify-content: center;
    }
    li[data-phase='done'] .dot {
      border-color: var(--si-sys-color-border-accent);
      background: var(--si-sys-color-background-accent);
      color: var(--si-sys-color-text-on-accent);
    }
    li[data-phase='current'] .dot {
      border-color: var(--si-sys-color-border-information);
      background: var(--si-sys-color-background-information);
    }
    .head-actions {
      display: flex;
      flex-direction: column;
      align-items: stretch;
      gap: var(--theme-space-2, 0.5rem);
    }
    .note {
      padding: var(--theme-space-3, 0.75rem) var(--theme-space-4, 1rem);
      border: 1px solid var(--si-sys-color-border-3);
      margin-block-end: var(--theme-space-4, 1rem);
    }
    .notes-body {
      overflow-wrap: anywhere;
    }
    .toolbar {
      display: flex;
      flex-wrap: wrap;
      align-items: flex-end;
      gap: var(--theme-space-2, 0.5rem);
      margin-block: var(--theme-space-3, 0.75rem);
    }
    .tags {
      list-style: none;
      margin: 0;
      padding: 0;
      display: flex;
      flex-direction: column;
      gap: var(--theme-space-2, 0.5rem);
    }
    .tags li {
      display: flex;
      align-items: center;
      gap: var(--theme-space-3, 0.75rem);
    }
    .tag {
      flex: 0 1 28rem;
      min-width: 0;
      overflow-wrap: anywhere;
      padding: var(--theme-space-2, 0.5rem) var(--theme-space-4, 1rem);
      border-radius: var(--theme-space-2, 0.5rem);
      background: var(--si-sys-color-background-2);
    }
    .pipeline {
      display: flex;
      align-items: stretch;
      gap: var(--theme-space-2, 0.5rem);
      overflow-x: auto;
    }
    .chevron {
      align-self: center;
      color: var(--si-sys-color-text-weak);
    }
    .stage {
      flex: 1 1 0;
      min-width: 11rem;
      display: flex;
      flex-direction: column;
      align-items: flex-start;
      gap: var(--theme-space-1, 0.25rem);
      padding: var(--theme-space-3, 0.75rem) var(--theme-space-4, 1rem);
      border: 1px solid var(--si-sys-color-border-3);
      border-radius: var(--theme-space-2, 0.5rem);
      background: var(--si-sys-color-background-2);
    }
    .stage[data-state='released'] {
      border-color: var(--si-sys-color-border-success);
      background: var(--si-sys-color-background-success-subtle);
    }
    .stage[data-state='planned'] {
      border-color: var(--si-sys-color-border-information);
      background: var(--si-sys-color-background-information-subtle);
    }
    .stage[data-state='skipped'] {
      border-color: var(--si-sys-color-border-warning);
      background: var(--si-sys-color-background-warning-subtle);
    }
    .stage[data-state='rolledBack'] {
      border-style: dashed;
      color: var(--si-sys-color-text-weak);
    }
    .stage h3 {
      font-weight: 600;
    }
    .stage-date {
      min-height: 1lh;
    }
    summary {
      cursor: pointer;
    }
    .events {
      list-style: none;
      margin: var(--theme-space-2, 0.5rem) 0 0;
      padding: 0;
      display: flex;
      flex-direction: column;
      gap: var(--theme-space-3, 0.75rem);
    }
    .events li {
      display: flex;
      flex-direction: column;
      align-items: flex-start;
      gap: var(--theme-space-1, 0.25rem);
    }
    .superseded [data-testid='event-text'] {
      text-decoration: line-through;
    }
  `,
})
export class VersionDetail implements OnInit {
  protected readonly linkTo = linkOf;
  protected readonly formatDateTime = formatDateTime;
  private readonly api = inject(VERSIONS_API);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);
  private readonly location = inject(Location);
  /** The page of the app this one was opened from; null after a reload or from a shared link. */
  protected readonly came = cameFrom(this.router);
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
  protected readonly tagsValid = signal(true);
  protected draftStage = '';
  protected kind: EventKind = 'released';
  protected plannedDate = '';
  protected actualAt = '';
  protected rollbackDate = '';
  protected rollbackClock = '';
  protected reason = '';
  protected readonly dialogTitle = signal('');
  /** Whether the dialog was opened for one thing, so there is nothing to choose. */
  protected readonly fixedKind = signal(false);
  protected readonly amendsRollback = signal(false);
  private amends: EventInfo | null = null;
  private idempotencyKey = '';

  protected readonly history = computed(() =>
    historyOf(
      this.events(),
      this.stages().map((s) => s.id),
    ),
  );

  protected readonly boardEntries: readonly BoardEntry[] = [
    { id: 'notes', title: 'Release notes', columnSpan: 2, rowSpan: 3 },
    { id: 'tags', title: 'Tags', columnSpan: 2, rowSpan: 3 },
    { id: 'stages', title: 'Stages', columnSpan: 4, rowSpan: 3 },
    { id: 'components', title: 'Components', columnSpan: 4, rowSpan: 4 },
    { id: 'sboms', title: 'SBOMs', columnSpan: 2, rowSpan: 4 },
    { id: 'dependents', title: 'Used by', columnSpan: 2, rowSpan: 4 },
    { id: 'history', title: 'History', columnSpan: 4, rowSpan: 4 },
  ];

  protected readonly status = computed(() => {
    const v = this.version();
    if (v?.archived) return 'Withdrawn';
    if (v?.releasedAt) return 'Released';
    return v?.stages.some((s) => s.state !== 'notPlanned') ? 'Planned' : 'Not planned';
  });

  protected readonly steps = computed(() => {
    const stages = this.version()?.stages ?? [];
    const current = stages.find((s) => !isDone(s));
    return stages.map((s) => ({
      id: s.stageId,
      name: s.stageName,
      phase: isDone(s) ? 'done' : s === current ? 'current' : 'open',
      date: s.rolledBackAt
        ? `Rolled back ${formatDate(s.rolledBackAt)}`
        : formatDate(s.actualAt ?? s.plannedDate),
    }));
  });

  private statusOf(stageId: string) {
    return this.version()?.stages.find((s) => s.stageId === stageId);
  }

  /** The API's state, or `rolledBack` for a release that was rolled back. */
  protected stateOf(stageId: string): string {
    const status = this.statusOf(stageId);
    return status?.rolledBackAt ? 'rolledBack' : (status?.state ?? 'notPlanned');
  }

  protected published(stageId: string): boolean {
    const status = this.statusOf(stageId);
    return !!status && isPublished(status);
  }

  protected stageDate(stageId: string): string {
    const status = this.statusOf(stageId);
    const at = status?.rolledBackAt ?? status?.actualAt;
    return at ? formatDateTime(at) : formatDate(status?.plannedDate);
  }

  protected dashboardHref(): string {
    return `/?project=${this.projectId}`;
  }

  protected serviceHref(v: VersionInfo): string {
    return `/projects/${this.projectId}/services/${v.serviceId}`;
  }

  protected backHref(): string {
    const v = this.version();
    return this.came?.url ?? (v ? this.serviceHref(v) : this.dashboardHref());
  }

  protected follow(event: Event, url: string): void {
    event.preventDefault();
    void this.router.navigateByUrl(url);
  }

  /** Back in the history when the visitor came from a page of the app, so its filters and scroll stay. */
  protected goBack(event: Event): void {
    if (!this.came) return this.follow(event, this.backHref());
    event.preventDefault();
    this.location.back();
  }

  protected openCalendar(): void {
    void this.router.navigate(['/calendar']);
  }

  protected dialog(name: (typeof DIALOGS)[number]): Modal {
    // Only this page's own dialogs: the panels on it have dialogs of their own.
    return this.host.nativeElement.querySelectorAll(':scope > app-modal')[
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
    const status = this.statusOf(stageId);
    return status ? statusLabel(status) : stateLabel('notPlanned');
  }

  protected eventText(e: EventInfo): string {
    switch (e.kind) {
      case 'planned':
        return `Planned for ${formatDate(e.plannedDate)}`;
      case 'released':
        return `Released ${formatDateTime(e.actualAt)}`;
      case 'rolledBack':
        return `Rolled back ${formatDateTime(e.actualAt)}`;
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

  protected editTags(edit: AttributesEdit): void {
    this.tags.set(edit.value);
    this.tagsValid.set(edit.valid);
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
    this.openNew(stageId, 'released', 'Record event', false);
  }

  protected openRollback(stageId: string): void {
    this.openNew(stageId, 'rolledBack', 'Roll back', true);
  }

  protected openReleaseAgain(stageId: string): void {
    this.openNew(stageId, 'released', 'Release again', true);
  }

  private openNew(stageId: string, kind: EventKind, title: string, fixed: boolean): void {
    this.amends = null;
    this.amending.set(false);
    this.amendsRollback.set(false);
    this.dialogTitle.set(title);
    this.fixedKind.set(fixed);
    this.draftStage = stageId;
    this.kind = kind;
    this.plannedDate = '';
    this.actualAt = '';
    this.rollbackDate = '';
    this.rollbackClock = '';
    this.reason = '';
    this.open();
  }

  protected openAmend(event: EventInfo): void {
    this.amends = amendTarget(this.events(), event);
    this.amending.set(true);
    this.amendsRollback.set(this.amends.kind === 'rolledBack');
    this.dialogTitle.set('Amend event');
    this.fixedKind.set(false);
    this.draftStage = event.stageId;
    this.kind = this.amends.kind;
    this.plannedDate = this.amends.plannedDate ?? '';
    this.actualAt = '';
    const rolledBack = this.amendsRollback() ? this.amends.actualAt : undefined;
    this.rollbackDate = rolledBack?.slice(0, 10) ?? '';
    this.rollbackClock = rolledBack?.slice(11, 16) ?? '';
    this.reason = '';
    this.open();
  }

  private open(): void {
    this.idempotencyKey = crypto.randomUUID();
    this.messages.update((m) => ({ ...m, event: '', plannedDate: '', reason: '', actualAt: '' }));
    void this.dialog('eventDialog').showModal();
  }

  protected pickKind(value: string | string[]): void {
    const v = Array.isArray(value) ? value[0] : value;
    if (v === 'planned' || v === 'released' || v === 'skipped' || v === 'rolledBack') this.kind = v;
  }

  protected async saveEvent(): Promise<void> {
    const problems = checkEvent(
      { kind: this.kind, plannedDate: this.plannedDate, reason: this.reason },
      this.amending(),
    );
    const rollback = this.kind === 'rolledBack' ? this.rollbackAt() : {};
    if (rollback.error) problems['actualAt'] = rollback.error;
    this.messages.update((m) => ({
      ...m,
      event: '',
      plannedDate: '',
      reason: '',
      actualAt: '',
      ...problems,
    }));
    if (Object.keys(problems).length > 0) return;
    const body: NewEvent = {
      stageId: this.draftStage,
      kind: this.kind,
      ...(this.kind === 'planned' ? { plannedDate: this.plannedDate } : {}),
      ...(this.kind === 'released' ? { actualAt: releasedAt(this.actualAt, new Date()) } : {}),
      ...(rollback.actualAt ? { actualAt: rollback.actualAt } : {}),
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
      const { plannedDate, reason, actualAt, ...others } = fieldErrors(this.problems(e));
      const { traceId } = this.asError(e);
      const rest = Object.values(others).join(' ') || (traceId ? 'Not saved.' : '');
      this.messages.update((m) => ({
        ...m,
        plannedDate: plannedDate ?? '',
        reason: reason ?? '',
        actualAt: actualAt ?? '',
        event: traceId ? `${rest} (trace ${traceId})` : rest,
      }));
    }
  }

  /** The time of the rollback; an amended one that was not edited keeps its exact time. */
  private rollbackAt(): { actualAt?: string; error?: string } {
    const old = this.amends?.kind === 'rolledBack' ? this.amends.actualAt : undefined;
    const kept =
      old && this.rollbackDate === old.slice(0, 10) && this.rollbackClock === old.slice(11, 16);
    return kept
      ? { actualAt: old }
      : rollbackTime(this.rollbackDate, this.rollbackClock, new Date());
  }
}
