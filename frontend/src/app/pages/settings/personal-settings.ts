import { AppInput, AppSelect } from '../../shared/fields';
import { AppModal } from '../../shared/modal';
import { formatDate, formatDateTime } from '../../shared/dates';
import { DataTable, TableAction, TableColumn } from '../../shared/data-table';
import { AutoMore } from '../../shared/auto-more';
import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  ElementRef,
  OnInit,
  computed,
  inject,
  signal,
} from '@angular/core';
import { ApiError, FieldProblem } from '../../api/api';
import { CreatedKey, KEYS_API, KeyInfo, provideKeysApi } from '../../api/keys-api';
import { SessionService } from '../../auth/session.service';
import { ErrorState } from '../../states/error-state';
import { fieldErrors } from '../projects/projects.logic';
import {
  KeyRole,
  checkKey,
  defaultExpiry,
  expiryTimestamp,
  mcpConfig,
  rolesFor,
  stateOf,
} from './keys.logic';
import { FormCard } from '../../shared/form-card';
import { PageHeader } from '../../shared/page-header';

interface Modal {
  showModal(): Promise<void>;
  dismissModal(): Promise<void>;
}

/**
 * Personal settings (T4.7): who I am (read-only) and my API keys. A key shows
 * its secret once, in the dialog that created it. It uses the iX web components
 * directly, like the other pages (DESIGN.md). The server decides what is
 * allowed; the UI offers only the roles the caller has.
 */
@Component({
  selector: 'app-personal-settings',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideKeysApi()],
  imports: [AppInput, AppSelect, AppModal, DataTable, AutoMore, ErrorState, FormCard, PageHeader],
  template: `
    <app-page-header
      icon="cog"
      titleTestId="page-title"
      heading="Settings"
      subtitle="Your profile and your API keys"
    />

    @if (session.devMode()) {
      <p class="note" role="note" data-testid="dev-notice">
        Dev mode: API keys are not checked. Every request runs as the dev user, whatever key it
        sends.
      </p>
    }

    <app-form-card heading="Profile" headingId="profile-heading" icon="info">
      <dl class="profile">
        <dt>Name</dt>
        <dd data-testid="profile-name">{{ session.displayName() }}</dd>
        <dt>Tenant</dt>
        <dd data-testid="profile-tenant">{{ session.tenantName() }}</dd>
        <dt>Role</dt>
        <dd data-testid="profile-role">{{ own() }}</dd>
      </dl>
    </app-form-card>

    <app-form-card heading="My API keys" headingId="keys-heading" icon="rules">
      <ix-button
        cardActions
        variant="secondary"
        data-testid="create-key"
        icon="plus"
        (click)="openCreate()"
        >New API key</ix-button
      >
      <p class="soft">
        A key lets a pipeline act as you, never with more rights than you have. Send it in the
        <code>X-API-Key</code> header.
      </p>
      <p class="soft">
        To try the API, open the
        <a href="/swagger/" target="_blank" rel="noopener" data-testid="api-explorer"
          >API explorer (new tab)</a
        >
        and paste a key under "Authorize".
      </p>

      @if (error(); as e) {
        <app-error-state [title]="e.title" [traceId]="e.traceId" />
      } @else if (!loading() && keys().length === 0) {
        <ix-empty-state data-testid="empty-state" header="No API keys yet"></ix-empty-state>
      } @else {
        <app-data-table
          testid="keys-table"
          ariaLabel="My API keys"
          [rows]="keys()"
          [columns]="columns"
          [actions]="actions"
          (acted)="askRevoke($event.row)"
        />
        @if (next()) {
          <ix-button variant="secondary" data-testid="more" [appAutoMore]="next()" (click)="more()"
            >Show more</ix-button
          >
        }
      }
    </app-form-card>

    <app-form-card heading="MCP client" headingId="mcp-heading" icon="doc">
      <ix-button cardActions variant="secondary" data-testid="copy-mcp" (click)="copy(mcp(), 'mcp')"
        >Copy JSON</ix-button
      >
      <p class="soft">
        An assistant connects with this configuration, for example in <code>.mcp.json</code>.
      </p>
      @if (recent()) {
        <p class="note" role="note" data-testid="mcp-key-note">
          The JSON holds your new key. It is gone when you leave or reload this page. Do not commit
          it to a repository.
        </p>
      } @else {
        <p class="soft">
          Create a key to get the JSON with the key filled in, or set
          <code>TRACERSAURUS_KEY</code> in the assistant's environment.
        </p>
      }
      <pre class="secret" data-testid="mcp-config" tabindex="0">{{ mcp() }}</pre>
      @if (copied() === 'mcp') {
        <p role="status" data-testid="copied-mcp">Copied to the clipboard.</p>
      }
    </app-form-card>

    <app-modal
      size="720"
      #createDialog
      data-testid="key-dialog"
      (dialogClose)="forgetSecret()"
      (dialogDismiss)="forgetSecret()"
    >
      @if (created(); as c) {
        <ix-modal-header>API key created</ix-modal-header>
        <ix-modal-content>
          <p role="alert" data-testid="secret-warning">
            Copy the key now. It is shown only once and cannot be shown again.
          </p>
          <p>
            <code class="secret" data-testid="secret">{{ c.secret }}</code>
          </p>
          <p>
            <a href="/swagger/" target="_blank" rel="noopener" data-testid="dialog-api-explorer"
              >Try it in the API explorer (new tab)</a
            >
          </p>
          <p>MCP client configuration with this key:</p>
          <pre class="secret" data-testid="dialog-mcp-config" tabindex="0">{{ mcp() }}</pre>
          @if (copied() === 'secret' || copied() === 'dialog') {
            <p role="status" data-testid="copied">Copied to the clipboard.</p>
          }
        </ix-modal-content>
        <ix-modal-footer>
          <ix-button
            variant="secondary"
            data-testid="copy-secret"
            (click)="copy(c.secret, 'secret')"
            >Copy key</ix-button
          >
          <ix-button
            variant="secondary"
            data-testid="copy-dialog-mcp"
            (click)="copy(mcp(), 'dialog')"
            >Copy JSON</ix-button
          >
          <ix-button data-testid="done-secret" (click)="createDialog.dismissModal()"
            >Done</ix-button
          >
        </ix-modal-footer>
      } @else {
        <ix-modal-header>New API key</ix-modal-header>
        <ix-modal-content>
          @if (errors()['form']; as message) {
            <p role="alert" data-testid="error-form">{{ message }}</p>
          }
          <app-input
            data-testid="new-key-name"
            label="Name"
            helperText="What the key is for, for example the pipeline"
            [value]="name"
            (valueChange)="name = $event.detail"
            [invalid]="!!errors()['name']"
          ></app-input>
          @if (errors()['name']; as message) {
            <p data-testid="error-name">{{ message }}</p>
          }
          <app-select
            data-testid="new-key-role"
            label="Role"
            [value]="role"
            (valueChange)="pickRole($event.detail)"
          >
            @for (r of roles(); track r) {
              <ix-select-item [label]="r" [value]="r" />
            }
          </app-select>
          <app-input
            data-testid="new-key-expiry"
            label="Expires on"
            type="date"
            helperText="At most 365 days from today"
            [value]="expiry"
            (valueChange)="expiry = $event.detail"
            [invalid]="!!errors()['expiry']"
          ></app-input>
          @if (errors()['expiry']; as message) {
            <p data-testid="error-expiry">{{ message }}</p>
          }
        </ix-modal-content>
        <ix-modal-footer>
          <ix-button variant="secondary" (click)="createDialog.dismissModal()">Cancel</ix-button>
          <ix-button data-testid="save-key" [disabled]="saving()" (click)="save()"
            >Create key</ix-button
          >
        </ix-modal-footer>
      }
    </app-modal>

    <app-modal size="720" #revokeDialog data-testid="revoke-dialog">
      <ix-modal-header>Revoke API key</ix-modal-header>
      <ix-modal-content>
        <p>
          Revoke <strong>{{ revoking()?.name }}</strong> ({{ revoking()?.prefix }})? Every pipeline
          that uses it stops working at once. This cannot be undone.
        </p>
        @if (errors()['revoke']; as message) {
          <p role="alert" data-testid="error-revoke">{{ message }}</p>
        }
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" (click)="revokeDialog.dismissModal()">Cancel</ix-button>
        <ix-button data-testid="confirm-revoke" (click)="revoke()">Revoke key</ix-button>
      </ix-modal-footer>
    </app-modal>
  `,
  styles: `
    .note {
      padding: var(--theme-space-3, 0.75rem) var(--theme-space-4, 1rem);
      border: 1px solid var(--si-sys-color-border-3);
    }
    .profile {
      display: grid;
      grid-template-columns: max-content 1fr;
      gap: var(--theme-space-2, 0.5rem) var(--theme-space-6, 1.5rem);
    }
    .profile dt {
      color: var(--si-sys-color-text-weak);
    }
    .profile dd {
      margin: 0;
    }
    .soft {
      color: var(--si-sys-color-text-weak);
    }
    .secret {
      display: block;
      padding: var(--theme-space-3, 0.75rem);
      border: 1px solid var(--si-sys-color-border-3);
      overflow-wrap: anywhere;
    }
    pre.secret {
      white-space: pre-wrap;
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
export class PersonalSettings implements OnInit {
  private readonly api = inject(KEYS_API);
  protected readonly session = inject(SessionService);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);

  protected readonly keys = signal<KeyInfo[]>([]);
  protected readonly columns: TableColumn<KeyInfo>[] = [
    { id: 'name', header: 'Name', testid: 'key-name', value: (k) => k.name },
    { id: 'prefix', header: 'Key', testid: 'key-prefix', mono: true, value: (k) => k.prefix },
    { id: 'role', header: 'Role', testid: 'key-role', value: (k) => k.role },
    { id: 'expires', header: 'Expires', testid: 'key-expiry', value: (k) => this.day(k.expiresAt) },
    {
      id: 'lastUsed',
      header: 'Last used',
      testid: 'key-last-used',
      value: (k) => (k.lastUsedAt ? this.time(k.lastUsedAt) : 'Never'),
    },
    { id: 'status', header: 'Status', testid: 'key-state', value: (k) => this.state(k) },
  ];
  protected readonly actions: TableAction<KeyInfo>[] = [
    {
      id: 'revoke-key',
      label: 'Revoke',
      icon: 'lock-private',
      visible: (k) => this.isActive(k),
      name: (k) => `Revoke ${k.name}`,
    },
  ];
  protected readonly next = signal<string | undefined>(undefined);
  protected readonly loading = signal(true);
  protected readonly error = signal<ApiError | null>(null);
  protected readonly errors = signal<Record<string, string>>({});
  protected readonly saving = signal(false);
  protected readonly created = signal<CreatedKey | null>(null);
  protected readonly copied = signal<'secret' | 'dialog' | 'mcp' | null>(null);
  /** The key made last on this page. Kept in memory only (REQ-KEY-009). */
  protected readonly recent = signal<CreatedKey | null>(null);
  protected readonly mcp = computed(() => mcpConfig(location.origin, this.recent()?.secret));
  protected readonly revoking = signal<KeyInfo | null>(null);

  /** The caller's own role: a viewer's keys are viewer keys. */
  protected readonly own = computed<KeyRole>(() =>
    this.session.me()?.roles.includes('user') ? 'user' : 'viewer',
  );
  protected readonly roles = computed(() => rolesFor(this.own()));

  protected name = '';
  protected role: KeyRole = 'viewer';

  protected pickRole(value: string | string[]): void {
    const v = Array.isArray(value) ? value[0] : value;
    if (v === 'user' || v === 'viewer') {
      this.role = v;
    }
  }
  protected expiry = '';

  private dialog(name: 'createDialog' | 'revokeDialog'): Modal {
    const index = name === 'createDialog' ? 0 : 1;
    return this.host.nativeElement.querySelectorAll('app-modal')[index] as unknown as Modal;
  }

  async ngOnInit(): Promise<void> {
    await this.reload();
  }

  protected day(at?: string): string {
    return formatDate(at);
  }

  protected time(at: string): string {
    return formatDateTime(at);
  }

  protected isActive(key: KeyInfo): boolean {
    return stateOf(key, new Date()) === 'active';
  }

  protected state(key: KeyInfo): string {
    const state = stateOf(key, new Date());
    return state.charAt(0).toUpperCase() + state.slice(1);
  }

  private async reload(): Promise<void> {
    this.loading.set(true);
    try {
      const page = await this.api.list();
      this.keys.set(page.items);
      this.next.set(page.nextCursor);
      this.error.set(null);
    } catch (e) {
      this.keys.set([]);
      this.next.set(undefined);
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    } finally {
      this.loading.set(false);
    }
  }

  protected async more(): Promise<void> {
    try {
      const page = await this.api.list(this.next());
      this.keys.update((all) => [...all, ...page.items]);
      this.next.set(page.nextCursor);
    } catch (e) {
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    }
  }

  protected openCreate(): void {
    this.created.set(null);
    this.copied.set(null);
    this.name = '';
    this.role = this.own();
    this.expiry = defaultExpiry(new Date());
    this.errors.set({});
    void this.dialog('createDialog').showModal();
  }

  protected forgetSecret(): void {
    this.created.set(null);
    this.copied.set(null);
    this.errors.set({});
  }

  protected async save(): Promise<void> {
    const problems = checkKey({ name: this.name, expiry: this.expiry }, new Date());
    this.errors.set(problems);
    if (Object.keys(problems).length > 0) return;
    this.saving.set(true);
    try {
      const made = await this.api.create({
        name: this.name,
        role: this.role,
        expiresAt: expiryTimestamp(this.expiry),
      });
      this.created.set(made);
      this.recent.set(made);
      await this.reload();
    } catch (e) {
      const problem = e instanceof ApiError ? e : new ApiError(0, 'Request failed');
      const fields: FieldProblem[] = problem.errors.length
        ? problem.errors.map((f) => ({
            ...f,
            pointer: f.pointer === '/expiresAt' ? '/expiry' : f.pointer,
          }))
        : [{ pointer: '', message: problem.detail ?? problem.title }];
      this.errors.set(fieldErrors(fields));
    } finally {
      this.saving.set(false);
    }
  }

  protected async copy(text: string, what: 'secret' | 'dialog' | 'mcp'): Promise<void> {
    try {
      await navigator.clipboard.writeText(text);
      this.copied.set(what);
    } catch {
      this.copied.set(null);
    }
  }

  protected askRevoke(key: KeyInfo): void {
    this.revoking.set(key);
    this.errors.set({});
    void this.dialog('revokeDialog').showModal();
  }

  protected async revoke(): Promise<void> {
    const key = this.revoking();
    if (!key) return;
    try {
      await this.api.revoke(key.id);
      if (this.recent()?.apiKey.id === key.id) this.recent.set(null);
      await this.dialog('revokeDialog').dismissModal();
      this.revoking.set(null);
      await this.reload();
    } catch (e) {
      const problem = e instanceof ApiError ? e : new ApiError(0, 'Request failed');
      this.errors.set({ revoke: problem.detail ?? problem.title });
    }
  }
}
