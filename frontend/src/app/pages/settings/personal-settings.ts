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
import { KeyRole, checkKey, defaultExpiry, expiryTimestamp, rolesFor, stateOf } from './keys.logic';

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
  imports: [ErrorState],
  template: `
    <h1 class="ix-text-h1" data-testid="page-title">Settings</h1>

    @if (session.devMode()) {
      <p class="note" role="note" data-testid="dev-notice">
        Dev mode: API keys are not checked. Every request runs as the dev user, whatever key it
        sends.
      </p>
    }

    <section aria-labelledby="profile-heading">
      <h2 id="profile-heading" class="ix-text-h2">Profile</h2>
      <dl class="profile">
        <dt>Name</dt>
        <dd data-testid="profile-name">{{ session.displayName() }}</dd>
        <dt>Tenant</dt>
        <dd data-testid="profile-tenant">{{ session.tenantName() }}</dd>
        <dt>Role</dt>
        <dd data-testid="profile-role">{{ own() }}</dd>
      </dl>
    </section>

    <section aria-labelledby="keys-heading">
      <div class="head">
        <div>
          <h2 id="keys-heading" class="ix-text-h2">My API keys</h2>
          <p class="soft">
            A key lets a pipeline act as you, never with more rights than you have. Send it in the
            <code>X-API-Key</code> header.
          </p>
        </div>
        <ix-button data-testid="create-key" icon="plus" (click)="openCreate()"
          >New API key</ix-button
        >
      </div>

      @if (error(); as e) {
        <app-error-state [title]="e.title" [traceId]="e.traceId" />
      } @else if (!loading() && keys().length === 0) {
        <ix-empty-state data-testid="empty-state" header="No API keys yet"></ix-empty-state>
      } @else {
        <table class="table" data-testid="keys-table">
          <caption class="visually-hidden">
            My API keys
          </caption>
          <thead>
            <tr>
              <th scope="col">Name</th>
              <th scope="col">Key</th>
              <th scope="col">Role</th>
              <th scope="col">Expires</th>
              <th scope="col">Last used</th>
              <th scope="col">Status</th>
              <th scope="col" class="end">Actions</th>
            </tr>
          </thead>
          <tbody>
            @for (k of keys(); track k.id) {
              <tr data-testid="key-row">
                <td data-testid="key-name">{{ k.name }}</td>
                <td>
                  <code data-testid="key-prefix">{{ k.prefix }}</code>
                </td>
                <td data-testid="key-role">{{ k.role }}</td>
                <td data-testid="key-expiry" title="UTC">{{ day(k.expiresAt) }}</td>
                <td data-testid="key-last-used" title="UTC">
                  {{ k.lastUsedAt ? time(k.lastUsedAt) : 'Never' }}
                </td>
                <td data-testid="key-state">{{ state(k) }}</td>
                <td class="end">
                  @if (isActive(k)) {
                    <ix-button
                      variant="secondary"
                      outline
                      data-testid="revoke-key"
                      (click)="askRevoke(k)"
                      >Revoke</ix-button
                    >
                  }
                </td>
              </tr>
            }
          </tbody>
        </table>
        @if (next()) {
          <ix-button variant="secondary" data-testid="more" (click)="more()">Show more</ix-button>
        }
      }
    </section>

    <ix-modal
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
          @if (copied()) {
            <p role="status" data-testid="copied">Copied to the clipboard.</p>
          }
        </ix-modal-content>
        <ix-modal-footer>
          <ix-button variant="secondary" data-testid="copy-secret" (click)="copy(c.secret)"
            >Copy</ix-button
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
          <ix-input
            data-testid="new-key-name"
            label="Name"
            helperText="What the key is for, for example the pipeline"
            [value]="name"
            (valueChange)="name = $event.detail"
            [class.ix-invalid]="!!errors()['name']"
          ></ix-input>
          @if (errors()['name']; as message) {
            <p data-testid="error-name">{{ message }}</p>
          }
          <ix-select
            data-testid="new-key-role"
            label="Role"
            [value]="role"
            (valueChange)="pickRole($event.detail)"
          >
            @for (r of roles(); track r) {
              <ix-select-item [label]="r" [value]="r" />
            }
          </ix-select>
          <ix-input
            data-testid="new-key-expiry"
            label="Expires on"
            type="date"
            helperText="At most 365 days from today"
            [value]="expiry"
            (valueChange)="expiry = $event.detail"
            [class.ix-invalid]="!!errors()['expiry']"
          ></ix-input>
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
    </ix-modal>

    <ix-modal #revokeDialog data-testid="revoke-dialog">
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
    </ix-modal>
  `,
  styles: `
    section {
      margin-block: var(--theme-space-6, 1.5rem);
    }
    .head {
      display: flex;
      align-items: flex-end;
      justify-content: space-between;
      gap: var(--theme-space-4, 1rem);
    }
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
    .table {
      width: 100%;
      border-collapse: collapse;
      border: 1px solid var(--si-sys-color-border-3);
      margin-block: var(--theme-space-4, 1rem);
    }
    th,
    td {
      padding: var(--theme-space-3, 0.75rem) var(--theme-space-4, 1rem);
      text-align: start;
      border-bottom: 1px solid var(--si-sys-color-border-3);
    }
    thead th {
      background: var(--tr-raised, var(--si-sys-color-background-1));
    }
    .end {
      text-align: end;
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
  protected readonly next = signal<string | undefined>(undefined);
  protected readonly loading = signal(true);
  protected readonly error = signal<ApiError | null>(null);
  protected readonly errors = signal<Record<string, string>>({});
  protected readonly saving = signal(false);
  protected readonly created = signal<CreatedKey | null>(null);
  protected readonly copied = signal(false);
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
    return this.host.nativeElement.querySelectorAll('ix-modal')[index] as unknown as Modal;
  }

  async ngOnInit(): Promise<void> {
    await this.reload();
  }

  protected day(at?: string): string {
    return at ? at.slice(0, 10) : '';
  }

  protected time(at: string): string {
    return `${at.slice(0, 10)} ${at.slice(11, 16)}`;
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
    this.copied.set(false);
    this.name = '';
    this.role = this.own();
    this.expiry = defaultExpiry(new Date());
    this.errors.set({});
    void this.dialog('createDialog').showModal();
  }

  protected forgetSecret(): void {
    this.created.set(null);
    this.copied.set(false);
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

  protected async copy(secret: string): Promise<void> {
    try {
      await navigator.clipboard.writeText(secret);
      this.copied.set(true);
    } catch {
      this.copied.set(false);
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
      await this.dialog('revokeDialog').dismissModal();
      this.revoking.set(null);
      await this.reload();
    } catch (e) {
      const problem = e instanceof ApiError ? e : new ApiError(0, 'Request failed');
      this.errors.set({ revoke: problem.detail ?? problem.title });
    }
  }
}
