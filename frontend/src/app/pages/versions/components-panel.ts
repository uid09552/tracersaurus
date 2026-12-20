import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  ElementRef,
  OnInit,
  inject,
  input,
  signal,
  viewChild,
} from '@angular/core';
import { ApiError } from '../../api/api';
import {
  DEPENDENCIES_API,
  DependencyInfo,
  provideDependenciesApi,
} from '../../api/dependencies-api';
import { SessionService } from '../../auth/session.service';
import { ConfirmDialog } from '../../shared/confirm-dialog';
import { FormCard } from '../../shared/form-card';
import { ErrorState } from '../../states/error-state';

interface Row {
  id: string;
  manual: boolean;
  name: string;
  version: string;
  type: 'Package' | 'Service';
}

/** The target is a package or a service version; the generated union type cannot be narrowed. */
function rowOf(d: DependencyInfo): Row {
  const target = d.target as { name?: string; serviceName?: string; version?: string };
  return {
    id: d.id,
    manual: d.source === 'manual',
    name: target.name ?? target.serviceName ?? '',
    version: target.version ?? '',
    type: target.serviceName ? 'Service' : 'Package',
  };
}

interface Modal extends HTMLElement {
  showModal(): Promise<void>;
  dismissModal(): Promise<void>;
}

/**
 * The components of one service version (REQ-DEP-009): what it depends on
 * directly. A user adds a package by its package URL and deletes what was added
 * by hand; what came from an SBOM changes with the next SBOM.
 */
@Component({
  selector: 'app-components-panel',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideDependenciesApi()],
  imports: [ConfirmDialog, ErrorState, FormCard],
  template: `
    <app-form-card heading="Components" headingId="components-heading" icon="cube" [compact]="true">
      @if (session.canWrite()) {
        <ix-button
          cardActions
          variant="secondary"
          icon="plus"
          data-testid="add-component"
          (click)="openAdd()"
          >Add component</ix-button
        >
      }
      @if (error(); as e) {
        <app-error-state [title]="e.title" [traceId]="e.traceId" />
      } @else if (items().length === 0 && !loading()) {
        <p class="soft" data-testid="components-empty">This version has no components yet.</p>
      } @else {
        <div class="table-scroll" tabindex="0" role="region" aria-label="Components table">
          <table class="table">
            <caption class="visually-hidden">
              Direct components of this version
            </caption>
            <thead>
              <tr>
                <th scope="col">Name</th>
                <th scope="col">Version</th>
                <th scope="col">Type</th>
                <th scope="col">Source</th>
                @if (session.canWrite()) {
                  <th scope="col">Actions</th>
                }
              </tr>
            </thead>
            <tbody>
              @for (d of items(); track d.id) {
                <tr data-testid="component-row">
                  <td>{{ d.name }}</td>
                  <td>{{ d.version }}</td>
                  <td>{{ d.type }}</td>
                  <td>{{ d.manual ? 'Added by hand' : 'From SBOM' }}</td>
                  @if (session.canWrite()) {
                    <td>
                      @if (d.manual) {
                        <ix-button
                          variant="secondary"
                          outline
                          data-testid="delete-component"
                          (click)="remove(d)"
                          >Delete</ix-button
                        >
                      }
                    </td>
                  }
                </tr>
              }
            </tbody>
          </table>
        </div>
      }
      @if (failure(); as message) {
        <p role="alert" data-testid="component-failure">{{ message }}</p>
      }
    </app-form-card>

    <ix-modal size="720" #dialog data-testid="component-dialog">
      <ix-modal-header>Add component</ix-modal-header>
      <ix-modal-content>
        @if (addError(); as message) {
          <p role="alert" data-testid="component-error">{{ message }}</p>
        }
        <ix-input
          data-testid="component-purl"
          label="Package URL, with version"
          helperText="For example pkg:npm/axios@1.7.9"
          [value]="purl"
          (valueChange)="purl = $event.detail"
        ></ix-input>
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" (click)="dialog.dismissModal()">Cancel</ix-button>
        <ix-button data-testid="save-component" [disabled]="saving()" (click)="add()"
          >Add</ix-button
        >
      </ix-modal-footer>
    </ix-modal>
    <app-confirm-dialog />
  `,
  styles: `
    .soft {
      margin: 0;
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
export class ComponentsPanel implements OnInit {
  readonly versionId = input.required<string>();
  protected readonly session = inject(SessionService);
  private readonly api = inject(DEPENDENCIES_API);
  private readonly dialog = viewChild.required<ElementRef<Modal>>('dialog');
  private readonly confirm = viewChild.required(ConfirmDialog);

  protected readonly items = signal<Row[]>([]);
  protected readonly loading = signal(true);
  protected readonly error = signal<ApiError | null>(null);
  protected readonly failure = signal('');
  protected readonly addError = signal('');
  protected readonly saving = signal(false);
  protected purl = '';

  async ngOnInit(): Promise<void> {
    try {
      this.items.set((await this.api.list(this.versionId())).map(rowOf));
    } catch (e) {
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    } finally {
      this.loading.set(false);
    }
  }

  private reason(e: unknown): string {
    if (!(e instanceof ApiError)) return 'Request failed';
    return e.errors[0]?.message ?? e.detail ?? e.title;
  }

  protected openAdd(): void {
    this.purl = '';
    this.addError.set('');
    void this.dialog().nativeElement.showModal();
  }

  protected async add(): Promise<void> {
    this.saving.set(true);
    this.addError.set('');
    try {
      await this.api.add(this.versionId(), this.purl.trim());
      await this.dialog().nativeElement.dismissModal();
      this.items.set((await this.api.list(this.versionId())).map(rowOf));
    } catch (e) {
      this.addError.set(this.reason(e));
    } finally {
      this.saving.set(false);
    }
  }

  protected async remove(d: Row): Promise<void> {
    const yes = await this.confirm().ask(
      'Delete component',
      `Remove ${d.name} ${d.version} from this version?`,
    );
    if (!yes) return;
    this.failure.set('');
    try {
      await this.api.remove(this.versionId(), d.id);
      this.items.update((all) => all.filter((x) => x.id !== d.id));
    } catch (e) {
      this.failure.set(this.reason(e));
    }
  }
}
