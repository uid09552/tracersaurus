import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  OnDestroy,
  OnInit,
  inject,
  input,
  signal,
  viewChild,
} from '@angular/core';
import { ApiError } from '../../api/api';
import { SPRINT_API } from '../../api/sprints-api';
import type { SprintSchedule } from '../../api/generated/types.gen';
import { formatDate } from '../../shared/dates';
import { AppInput } from '../../shared/fields';
import { FormCard } from '../../shared/form-card';
import { AppModal } from '../../shared/modal';
import { prepareSprintChange, type SprintDraft } from './sprint-settings.logic';

type Preview = ReturnType<typeof prepareSprintChange> & { etag: string; oldEnd?: string };

@Component({
  selector: 'app-sprint-settings',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  imports: [AppInput, AppModal, FormCard],
  template: `
    <app-form-card heading="Sprint schedule" headingId="sprints-heading" icon="calendar">
      @if (loading()) {
        <p role="status" aria-busy="true">Loading sprint schedule…</p>
      } @else if (schedule(); as current) {
        @if (current.segments.length === 0) {
          <p>No sprint schedule configured.</p>
        } @else {
          <p>Last included date: {{ lastDate(current.endExclusive) }}</p>
          <ul>
            @for (segment of current.segments; track segment.startDate) {
              <li>
                Sprint {{ segment.startNumber }} from {{ formatDate(segment.startDate) }}, every
                {{ segment.cycleWeeks }} {{ segment.cycleWeeks === 1 ? 'week' : 'weeks' }}
              </li>
            }
          </ul>
        }
        @if (canWrite()) {
          @if (current.segments.length > 0) {
            <div role="group" aria-label="Sprint schedule action">
              <ix-button variant="secondary" [disabled]="saving()" (click)="setAction('extend')"
                >Extend</ix-button
              >
              <ix-button variant="secondary" [disabled]="saving()" (click)="setAction('adjust')"
                >Adjust future cycle</ix-button
              >
            </div>
          }
          <div class="fields">
            @if (draft().action !== 'extend') {
              <app-input
                label="Start date"
                type="date"
                [value]="draft().startDate"
                (valueChange)="setField('startDate', $event.detail)"
              />
              @if (draft().action === 'create') {
                <app-input
                  label="Starting sprint number"
                  type="number"
                  [value]="draft().startNumber"
                  (valueChange)="setField('startNumber', $event.detail)"
                />
              }
              <app-input
                label="Sprint cycle in weeks"
                type="number"
                [value]="draft().cycleWeeks"
                (valueChange)="setField('cycleWeeks', $event.detail)"
              />
            }
            <app-input
              label="Duration in months"
              type="number"
              [value]="draft().months"
              (valueChange)="setField('months', $event.detail)"
            />
          </div>
          <ix-button [disabled]="saving() || conflict()" (click)="openPreview()">
            Preview {{ draft().action }}
          </ix-button>
        }
      }
      @if (problem(); as e) {
        <p role="alert">
          {{ e.detail || e.title }}{{ e.traceId ? ' (trace ' + e.traceId + ')' : '' }}
        </p>
        @for (field of e.errors; track field.pointer) {
          <p role="alert">{{ field.pointer }}: {{ field.message }}</p>
        }
        <ix-button variant="secondary" [disabled]="loading()" (click)="load()"
          >Reload schedule</ix-button
        >
      }
    </app-form-card>
    <app-modal #confirm>
      <ix-modal-header>Confirm sprint schedule {{ draft().action }}</ix-modal-header>
      <ix-modal-content>
        @if (preview(); as p) {
          @if (p.oldEnd) {
            <p>Current last included date: {{ lastDate(p.oldEnd) }}</p>
          }
          @if (p.boundaryNumber !== undefined) {
            <p>
              Sprint {{ p.boundaryNumber }} starts the new cycle on
              {{ formatDate(draft().startDate) }}. Later planned sprint labels will change; earlier
              labels are preserved.
            </p>
          }
          <p>New last included date: {{ lastDate(p.endExclusive) }}</p>
        }
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" [disabled]="saving()" (click)="confirm.dismissModal()"
          >Cancel</ix-button
        >
        <ix-button [disabled]="saving()" (click)="save()">{{
          saving() ? 'Saving…' : 'Confirm'
        }}</ix-button>
      </ix-modal-footer>
    </app-modal>
  `,
  styles: `
    .fields {
      display: flex;
      flex-wrap: wrap;
      gap: var(--theme-space-3, 0.75rem);
      margin-block: var(--theme-space-3, 0.75rem);
    }
  `,
})
export class SprintSettings implements OnInit, OnDestroy {
  readonly project = input.required<string>();
  readonly canWrite = input.required<boolean>();
  private readonly api = inject(SPRINT_API);
  protected readonly confirm = viewChild.required<AppModal>('confirm');
  protected readonly schedule = signal<SprintSchedule | null>(null);
  protected readonly loading = signal(true);
  protected readonly saving = signal(false);
  protected readonly conflict = signal(false);
  protected readonly problem = signal<ApiError | null>(null);
  protected readonly preview = signal<Preview | null>(null);
  protected readonly draft = signal<SprintDraft>({
    action: 'create',
    startDate: '',
    startNumber: '1',
    cycleWeeks: '2',
    months: '24',
  });
  protected readonly formatDate = formatDate;
  private etag = '';
  private initialized = false;
  private loadTicket = 0;
  private loadController?: AbortController;
  private readonly refresh = () => void this.load();

  ngOnInit(): void {
    window.addEventListener('focus', this.refresh);
    void this.load();
  }

  ngOnDestroy(): void {
    window.removeEventListener('focus', this.refresh);
    this.loadTicket++;
    this.loadController?.abort();
  }

  protected async load(): Promise<void> {
    const ticket = ++this.loadTicket;
    this.loadController?.abort();
    const controller = new AbortController();
    this.loadController = controller;
    this.loading.set(true);
    try {
      const { schedule, etag } = await this.api.get(this.project(), controller.signal);
      if (ticket !== this.loadTicket) return;
      this.schedule.set(schedule);
      this.etag = etag;
      this.conflict.set(false);
      this.problem.set(null);
      if (!this.initialized && schedule.segments.length) this.setAction('extend');
      this.initialized = true;
    } catch (error) {
      if (ticket !== this.loadTicket) return;
      this.problem.set(error instanceof ApiError ? error : new ApiError(0, 'Request failed'));
    } finally {
      if (ticket === this.loadTicket) this.loading.set(false);
    }
  }

  protected setAction(action: SprintDraft['action']): void {
    this.draft.update((draft) => ({ ...draft, action }));
    this.problem.set(null);
  }

  protected setField(field: Exclude<keyof SprintDraft, 'action'>, value: string): void {
    this.draft.update((draft) => ({ ...draft, [field]: value }));
  }

  protected lastDate(end: string | undefined): string {
    if (!end) return '';
    return formatDate(
      new Date(Date.parse(`${end}T00:00:00Z`) - 86_400_000).toISOString().slice(0, 10),
    );
  }

  protected async openPreview(): Promise<void> {
    const schedule = this.schedule();
    if (!schedule) return;
    let change: ReturnType<typeof prepareSprintChange>;
    try {
      change = prepareSprintChange(schedule, this.draft(), new Date().toISOString().slice(0, 10));
    } catch (error) {
      this.problem.set(
        new ApiError(422, error instanceof Error ? error.message : 'Invalid sprint schedule'),
      );
      return;
    }
    this.preview.set({ ...change, etag: this.etag, oldEnd: schedule.endExclusive });
    this.problem.set(null);
    await this.confirm().showModal();
  }

  protected async save(): Promise<void> {
    const preview = this.preview();
    if (!preview || this.saving()) return;
    this.saving.set(true);
    try {
      const result = await this.api.change(this.project(), preview.etag, preview.body);
      this.loadTicket++;
      this.loadController?.abort();
      this.loading.set(false);
      this.schedule.set(result.schedule);
      this.etag = result.etag;
      this.problem.set(null);
      this.setAction('extend');
      await this.confirm().dismissModal();
      window.dispatchEvent(new Event('tracersaurus:sprint-changed'));
    } catch (error) {
      const problem = error instanceof ApiError ? error : new ApiError(0, 'Request failed');
      this.conflict.set(problem.status === 412);
      this.problem.set(
        problem.status === 412
          ? new ApiError(
              412,
              'Schedule changed. Reload it and review your changes.',
              problem.traceId,
            )
          : problem,
      );
      await this.confirm().dismissModal();
    } finally {
      this.saving.set(false);
    }
  }
}
