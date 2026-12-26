import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  Injector,
  OnInit,
  afterNextRender,
  computed,
  inject,
  input,
  signal,
  viewChild,
} from '@angular/core';
import { ApiError } from '../../api/api';
import type {
  Webhook,
  WebhookCreated,
  WebhookDelivery,
  WebhookEventType,
} from '../../api/generated/types.gen';
import { WEBHOOKS_API, provideWebhooksApi } from '../../api/webhooks-api';
import { ErrorState } from '../../states/error-state';
import { AutoMore } from '../../shared/auto-more';
import { DataTable, TableAction, TableColumn } from '../../shared/data-table';
import { formatDateTime } from '../../shared/dates';
import { AppCheckbox, AppInput } from '../../shared/fields';
import { FormCard } from '../../shared/form-card';
import { AppModal } from '../../shared/modal';
import { fieldErrors } from '../projects/projects.logic';
import {
  DELIVERY_STATES,
  EVENT_TYPES,
  WebhookForm,
  checkWebhook,
  createBody,
  deliveryText,
  eventsText,
  isDisabled,
  reasonText,
  stateText,
  updateBody,
} from './webhooks.logic';

type Row = Webhook & { last: string };

const asError = (e: unknown): ApiError =>
  e instanceof ApiError ? e : new ApiError(0, 'Request failed');

const EMPTY: WebhookForm = {
  name: '',
  url: '',
  events: EVENT_TYPES.map((t) => t.value),
  active: true,
};

/**
 * The webhooks of a project and what was sent to them (REQ-WHK-010). The address
 * can be written but is never read back, and the signing secret is shown once;
 * neither is logged, stored or put in the URL.
 */
@Component({
  selector: 'app-webhook-settings',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideWebhooksApi()],
  imports: [AppCheckbox, AppInput, AppModal, AutoMore, DataTable, ErrorState, FormCard],
  template: `
    <app-form-card heading="Webhooks" headingId="webhooks-heading" icon="rules">
      @if (canWrite()) {
        <ix-button
          cardActions
          variant="secondary"
          data-testid="add-webhook"
          icon="plus"
          (click)="openAdd()"
          >Add webhook</ix-button
        >
      }
      <p class="soft">Tracersaurus sends an HTTPS POST to an address when a release is recorded.</p>
      @if (disabled()) {
        <p class="note" role="alert" data-testid="webhooks-disabled">
          Webhooks are off. The operator of this installation has to allow the hosts they may call.
        </p>
      }
      @if (error(); as e) {
        <app-error-state [title]="e.title" [traceId]="e.traceId" />
      } @else if (loading()) {
        <p role="status" aria-busy="true">Loading webhooks…</p>
      } @else if (webhooks().length === 0) {
        <p data-testid="webhooks-empty">No webhooks yet.</p>
      } @else {
        <p class="soft">Select a name to see what was sent.</p>
        <app-data-table
          testid="webhooks-table"
          ariaLabel="Webhooks"
          [rows]="rows()"
          [columns]="columns"
          [actions]="canWrite() ? actions : []"
          (linked)="openDeliveries($event.row)"
          (acted)="act($event.row, $event.action)"
        />
      }

      @if (shown(); as w) {
        <section aria-labelledby="deliveries-heading" data-testid="deliveries-panel">
          <div class="panel-head">
            <h3 id="deliveries-heading">Deliveries of {{ w.name }}</h3>
            <ix-button
              variant="secondary"
              data-testid="close-deliveries"
              (click)="closeDeliveries()"
              >Close</ix-button
            >
          </div>
          @if (deliveriesError(); as e) {
            <app-error-state [title]="e.title" [traceId]="e.traceId" />
          } @else if (deliveriesLoading()) {
            <p role="status" aria-busy="true">Loading deliveries…</p>
          } @else if (deliveries().length === 0) {
            <p data-testid="deliveries-empty">Nothing was sent in the last 30 days.</p>
          } @else {
            <app-data-table
              testid="deliveries-table"
              ariaLabel="Deliveries"
              [rows]="deliveries()"
              [columns]="deliveryColumns"
            />
            @if (next()) {
              <ix-button
                variant="secondary"
                data-testid="more-deliveries"
                [appAutoMore]="next()"
                (click)="more()"
                >Show more</ix-button
              >
            }
          }
        </section>
      }
    </app-form-card>

    <app-modal
      size="720"
      #editor
      data-testid="webhook-dialog"
      (dialogClose)="forget()"
      (dialogDismiss)="forget()"
    >
      @if (created(); as c) {
        <ix-modal-header>Webhook added</ix-modal-header>
        <ix-modal-content>
          <p role="alert" data-testid="webhook-secret-warning">
            Copy the signing secret now. It is shown only once and cannot be shown again.
          </p>
          <p>
            <code class="secret" data-testid="webhook-secret">{{ c.secret }}</code>
          </p>
          <p>The receiver uses it to check the signature of each delivery.</p>
          @if (copied()) {
            <p role="status" data-testid="webhook-copied">Copied to the clipboard.</p>
          }
        </ix-modal-content>
        <ix-modal-footer>
          <ix-button variant="secondary" data-testid="copy-webhook-secret" (click)="copy(c.secret)"
            >Copy secret</ix-button
          >
          <ix-button data-testid="done-webhook-secret" (click)="editor.dismissModal()"
            >Done</ix-button
          >
        </ix-modal-footer>
      } @else {
        <ix-modal-header>{{ editing() ? 'Change webhook' : 'Add webhook' }}</ix-modal-header>
        <ix-modal-content>
          @if (errors()['form']; as message) {
            <p role="alert" data-testid="webhook-error-form">{{ message }}</p>
          }
          <app-input
            data-testid="webhook-name"
            label="Name"
            [value]="form.name"
            (valueChange)="form.name = $event.detail"
            [invalid]="!!errors()['name']"
          ></app-input>
          @if (errors()['name']; as message) {
            <p data-testid="webhook-error-name">{{ message }}</p>
          }
          <app-input
            data-testid="webhook-url"
            label="Address"
            [helperText]="
              editing()
                ? 'Leave empty to keep the current address. It is never shown.'
                : 'An https address. It is never shown again.'
            "
            [value]="form.url"
            (valueChange)="form.url = $event.detail"
            [invalid]="!!errors()['url']"
          ></app-input>
          @if (errors()['url']; as message) {
            <p data-testid="webhook-error-url">{{ message }}</p>
          }
          <fieldset>
            <legend>Events</legend>
            @for (type of eventTypes; track type.value) {
              <app-checkbox
                [attr.data-testid]="'webhook-event-' + type.value"
                [label]="type.label"
                [checked]="form.events.includes(type.value)"
                (checkedChange)="pick(type.value, $event.detail)"
              />
            }
          </fieldset>
          @if (errors()['events']; as message) {
            <p data-testid="webhook-error-events">{{ message }}</p>
          }
          <app-checkbox
            data-testid="webhook-active"
            label="Switched on"
            [checked]="form.active"
            (checkedChange)="form.active = $event.detail"
          />
        </ix-modal-content>
        <ix-modal-footer>
          <ix-button variant="secondary" (click)="editor.dismissModal()">Cancel</ix-button>
          <ix-button data-testid="save-webhook" [disabled]="saving()" (click)="save()"
            >Save</ix-button
          >
        </ix-modal-footer>
      }
    </app-modal>

    <app-modal size="720" #remover data-testid="webhook-delete-dialog">
      <ix-modal-header>Delete webhook</ix-modal-header>
      <ix-modal-content>
        <p>
          Delete the webhook <strong>{{ removing()?.name }}</strong>? Its deliveries are deleted
          too. This cannot be undone.
        </p>
        @if (errors()['delete']; as message) {
          <p role="alert" data-testid="webhook-error-delete">{{ message }}</p>
        }
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" (click)="remover.dismissModal()">Cancel</ix-button>
        <ix-button variant="danger-primary" data-testid="confirm-delete-webhook" (click)="remove()"
          >Delete</ix-button
        >
      </ix-modal-footer>
    </app-modal>
  `,
  styles: `
    .soft {
      color: var(--si-sys-color-text-weak);
    }
    .note,
    .secret {
      display: block;
      padding: var(--theme-space-3, 0.75rem);
      border: 1px solid var(--si-sys-color-border-3);
      overflow-wrap: anywhere;
    }
    fieldset {
      display: flex;
      flex-direction: column;
      /* Keeps the check boxes far enough apart to hit (WCAG 2.2 target size). */
      gap: var(--theme-space-3, 0.75rem);
      border: 0;
      padding: 0;
      margin-block: var(--theme-space-3, 0.75rem);
    }
    .panel-head {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: var(--theme-space-3, 0.75rem);
      margin-block: var(--theme-space-3, 0.75rem);
    }
  `,
})
export class WebhookSettings implements OnInit {
  readonly project = input.required<string>();
  readonly canWrite = input.required<boolean>();

  private readonly api = inject(WEBHOOKS_API);
  private readonly injector = inject(Injector);
  private readonly editor = viewChild.required<AppModal>('editor');
  private readonly remover = viewChild.required<AppModal>('remover');

  protected readonly webhooks = signal<Webhook[]>([]);
  /** The last delivery by webhook ID; `null` if there is none, absent if unknown. */
  private readonly lasts = signal<ReadonlyMap<string, WebhookDelivery | null>>(new Map());
  protected readonly rows = computed<Row[]>(() =>
    this.webhooks().map((w) => ({ ...w, last: deliveryText(this.lasts().get(w.id)) })),
  );
  protected readonly loading = signal(true);
  protected readonly error = signal<ApiError | null>(null);
  protected readonly disabled = signal(false);
  protected readonly errors = signal<Record<string, string>>({});
  protected readonly saving = signal(false);
  protected readonly editing = signal<{ webhook: Webhook; etag: string } | null>(null);
  protected readonly created = signal<WebhookCreated | null>(null);
  protected readonly copied = signal(false);
  protected readonly removing = signal<Webhook | null>(null);
  protected readonly shown = signal<Webhook | null>(null);
  protected readonly deliveries = signal<WebhookDelivery[]>([]);
  protected readonly deliveriesLoading = signal(false);
  protected readonly deliveriesError = signal<ApiError | null>(null);
  protected readonly next = signal<string | undefined>(undefined);
  protected form: WebhookForm = { ...EMPTY };
  protected readonly eventTypes = EVENT_TYPES;

  protected readonly columns: TableColumn<Row>[] = [
    {
      id: 'name',
      header: 'Name',
      testid: 'webhook-row-name',
      value: (w) => w.name,
      // Opens the panel; the page stays.
      href: () => location.pathname,
    },
    { id: 'host', header: 'Host', testid: 'webhook-row-host', mono: true, value: (w) => w.host },
    {
      id: 'events',
      header: 'Events',
      testid: 'webhook-row-events',
      value: (w) => eventsText(w.events),
    },
    { id: 'state', header: 'State', testid: 'webhook-row-state', value: (w) => stateText(w) },
    { id: 'last', header: 'Last delivery', testid: 'webhook-row-last', value: (w) => w.last },
  ];
  protected readonly actions: TableAction<Row>[] = [
    { id: 'change-webhook', label: 'Change' },
    { id: 'delete-webhook', label: 'Delete' },
  ];
  protected readonly deliveryColumns: TableColumn<WebhookDelivery>[] = [
    { id: 'type', header: 'Type', testid: 'delivery-type', value: (d) => d.type },
    {
      id: 'state',
      header: 'State',
      testid: 'delivery-state',
      value: (d) => DELIVERY_STATES[d.state],
    },
    {
      id: 'attempts',
      header: 'Attempts',
      testid: 'delivery-attempts',
      value: (d) => String(d.attempts),
    },
    {
      id: 'status',
      header: 'Status code',
      testid: 'delivery-status',
      value: (d) => (d.lastStatusCode === undefined ? '' : String(d.lastStatusCode)),
    },
    {
      id: 'reason',
      header: 'Reason',
      testid: 'delivery-reason',
      value: (d) => reasonText(d.lastError),
    },
    {
      id: 'time',
      header: 'Created',
      testid: 'delivery-time',
      value: (d) => formatDateTime(d.createdAt),
    },
  ];

  ngOnInit(): Promise<void> {
    return this.reload();
  }

  private async reload(): Promise<void> {
    try {
      const webhooks = await this.api.list(this.project());
      this.webhooks.set(webhooks);
      this.error.set(null);
      this.loading.set(false);
      const lasts = new Map<string, WebhookDelivery | null>();
      await Promise.all(
        webhooks.map(async (w) => {
          try {
            lasts.set(w.id, (await this.api.deliveries(w.id, 1)).items[0] ?? null);
          } catch {
            // The column says "Unknown"; the panel shows the problem.
          }
        }),
      );
      this.lasts.set(lasts);
    } catch (e) {
      this.error.set(asError(e));
      this.loading.set(false);
    }
  }

  protected async openDeliveries(webhook: Webhook): Promise<void> {
    this.shown.set(webhook);
    this.deliveries.set([]);
    this.next.set(undefined);
    this.deliveriesError.set(null);
    this.deliveriesLoading.set(true);
    try {
      const page = await this.api.deliveries(webhook.id, 50);
      if (this.shown()?.id !== webhook.id) return;
      this.deliveries.set(page.items);
      this.next.set(page.nextCursor);
    } catch (e) {
      if (this.shown()?.id !== webhook.id) return;
      this.deliveriesError.set(asError(e));
    }
    this.deliveriesLoading.set(false);
  }

  protected async more(): Promise<void> {
    const webhook = this.shown();
    if (!webhook) return;
    try {
      const page = await this.api.deliveries(webhook.id, 50, this.next());
      if (this.shown()?.id !== webhook.id) return;
      this.deliveries.update((all) => [...all, ...page.items]);
      this.next.set(page.nextCursor);
    } catch (e) {
      this.deliveriesError.set(asError(e));
    }
  }

  protected closeDeliveries(): void {
    this.shown.set(null);
  }

  protected act(webhook: Webhook, action: string): void {
    if (action === 'change-webhook') void this.openChange(webhook);
    else {
      this.removing.set(webhook);
      this.errors.set({});
      void this.remover().showModal();
    }
  }

  protected openAdd(): void {
    this.open({ ...EMPTY }, null);
  }

  /** Reads the webhook again, for the ETag that the change has to name. */
  private async openChange(row: Webhook): Promise<void> {
    try {
      const current = await this.api.get(row.id);
      const { name, events, active } = current.webhook;
      this.open({ name, url: '', events, active }, current);
    } catch (e) {
      this.error.set(asError(e));
    }
  }

  private open(form: WebhookForm, editing: { webhook: Webhook; etag: string } | null): void {
    this.form = form;
    this.editing.set(editing);
    this.created.set(null);
    this.copied.set(false);
    this.errors.set({});
    void this.editor().showModal();
  }

  /** Drops the address and the secret when the dialog closes. */
  protected forget(): void {
    this.form = { ...EMPTY };
    this.created.set(null);
    this.copied.set(false);
    this.errors.set({});
  }

  protected pick(type: WebhookEventType, chosen: boolean): void {
    const others = this.form.events.filter((e) => e !== type);
    this.form.events = chosen ? [...others, type] : others;
  }

  protected async save(): Promise<void> {
    const editing = this.editing();
    const problems = checkWebhook(this.form, !editing);
    this.errors.set(problems);
    if (Object.keys(problems).length > 0) return;
    this.saving.set(true);
    try {
      if (editing) {
        const body = updateBody(editing.webhook, this.form);
        if (body) await this.api.update(editing.webhook.id, editing.etag, body);
        await this.editor().dismissModal();
      } else {
        this.created.set(await this.api.create(this.project(), createBody(this.form)));
        this.form = { ...EMPTY };
      }
      this.disabled.set(false);
      await this.reload();
    } catch (e) {
      await this.rejected(asError(e));
    } finally {
      this.saving.set(false);
    }
  }

  private async rejected(problem: ApiError): Promise<void> {
    if (isDisabled(problem)) {
      this.disabled.set(true);
      await this.editor().dismissModal();
      return;
    }
    if (problem.status === 412) {
      this.errors.set({
        form: 'This webhook was changed meanwhile. Close this dialog and open it again.',
      });
    } else {
      this.errors.set(
        fieldErrors(
          problem.errors.length
            ? problem.errors
            : [{ pointer: '', message: problem.detail ?? problem.title }],
        ),
      );
    }
    this.focusProblem();
  }

  /**
   * Save disables its button while the request runs, which drops the focus to the page. Put it
   * back on the first rejected field, so Escape and the focus trap still reach the dialog.
   */
  private focusProblem(): void {
    const target = this.errors()['url'] ? 'webhook-url' : 'webhook-name';
    afterNextRender(
      () => {
        requestAnimationFrame(() => {
          // The modal moves its content out of this component, into the dialog.
          const content = document.querySelector<HTMLElement>(
            'ix-modal-content[data-testid="webhook-dialog"]',
          );
          const active = document.activeElement;
          if (!content || (active?.matches('input') && content.contains(active))) return;
          content.querySelector<HTMLElement>(`[data-testid="${target}"] input`)?.focus();
        });
      },
      { injector: this.injector },
    );
  }

  protected async copy(secret: string): Promise<void> {
    try {
      await navigator.clipboard.writeText(secret);
      this.copied.set(true);
    } catch {
      this.copied.set(false);
    }
  }

  protected async remove(): Promise<void> {
    const webhook = this.removing();
    if (!webhook) return;
    try {
      await this.api.delete(webhook.id);
      await this.remover().dismissModal();
      this.removing.set(null);
      if (this.shown()?.id === webhook.id) this.shown.set(null);
      await this.reload();
    } catch (e) {
      const problem = asError(e);
      this.errors.set({ delete: problem.detail ?? problem.title });
    }
  }
}
