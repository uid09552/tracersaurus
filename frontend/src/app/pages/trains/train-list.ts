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
import { NewTrain, TRAINS_API, TrainInfo, provideTrainsApi } from '../../api/trains-api';
import { SessionService } from '../../auth/session.service';
import { ErrorState } from '../../states/error-state';
import { fieldErrors } from '../projects/projects.logic';
import { checkTrain, windowText } from './trains.logic';

interface Modal {
  showModal(): Promise<void>;
  dismissModal(): Promise<void>;
}

/** The release trains of a project (T4.11): list, create. A train is created by name, idempotently. */
@Component({
  selector: 'app-train-list',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideTrainsApi()],
  imports: [ErrorState],
  template: `
    <a [href]="'/projects/' + projectId" (click)="go($event, ['/projects', projectId])"
      >Back to the project</a
    >
    <div class="head">
      <h1 class="ix-text-h1" data-testid="page-title">Release trains</h1>
      @if (session.canWrite()) {
        <ix-button data-testid="create-train" (click)="openCreate()">New train</ix-button>
      }
    </div>

    @if (error(); as e) {
      <app-error-state [title]="e.title" [traceId]="e.traceId" />
    } @else {
      <ix-checkbox
        data-testid="include-archived"
        label="Show archived trains"
        [checked]="includeArchived()"
        (checkedChange)="toggleArchived($event.detail)"
      ></ix-checkbox>
      @if (!loading() && trains().length === 0) {
        <ix-empty-state
          data-testid="empty-state"
          header="No release trains yet"
          subHeader="A train groups the service versions that ship together."
        ></ix-empty-state>
      } @else {
        <table class="table" data-testid="train-table">
          <caption class="visually-hidden">
            Release trains
          </caption>
          <thead>
            <tr>
              <th scope="col">Name</th>
              <th scope="col">Dates</th>
              <th scope="col">Description</th>
              <th scope="col">Status</th>
            </tr>
          </thead>
          <tbody>
            @for (t of trains(); track t.id) {
              <tr data-testid="train-row">
                <td>
                  <a
                    data-testid="train-link"
                    [href]="'/projects/' + projectId + '/trains/' + t.id"
                    (click)="go($event, ['/projects', projectId, 'trains', t.id])"
                    >{{ t.name }}</a
                  >
                </td>
                <td data-testid="train-dates">{{ dates(t) }}</td>
                <td>{{ t.description ?? '' }}</td>
                <td data-testid="train-status">{{ t.archived ? 'Archived' : 'Active' }}</td>
              </tr>
            }
          </tbody>
        </table>
        @if (next()) {
          <ix-button variant="secondary" data-testid="more" (click)="more()">Show more</ix-button>
        }
      }
    }

    <ix-modal data-testid="train-dialog">
      <ix-modal-header>New release train</ix-modal-header>
      <ix-modal-content>
        @if (errors()['form']; as message) {
          <p role="alert" data-testid="error-form">{{ message }}</p>
        }
        <ix-input
          data-testid="train-name"
          label="Name"
          [value]="name"
          (valueChange)="name = $event.detail"
          [class.ix-invalid]="!!errors()['name']"
        ></ix-input>
        @if (errors()['name']; as message) {
          <p role="alert" data-testid="error-name">{{ message }}</p>
        }
        <ix-input
          data-testid="train-start"
          label="Start date"
          type="date"
          [value]="startDate"
          (valueChange)="startDate = $event.detail"
        ></ix-input>
        @if (errors()['startDate']; as message) {
          <p role="alert" data-testid="error-start">{{ message }}</p>
        }
        <ix-input
          data-testid="train-end"
          label="End date"
          type="date"
          [value]="endDate"
          (valueChange)="endDate = $event.detail"
        ></ix-input>
        @if (errors()['endDate']; as message) {
          <p role="alert" data-testid="error-end">{{ message }}</p>
        }
        <ix-textarea
          data-testid="train-description"
          label="Description"
          [value]="description"
          (valueChange)="description = $event.detail"
        ></ix-textarea>
        @if (errors()['description']; as message) {
          <p role="alert" data-testid="error-description">{{ message }}</p>
        }
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" (click)="dialog().dismissModal()">Cancel</ix-button>
        <ix-button data-testid="save-train" (click)="save()">Create train</ix-button>
      </ix-modal-footer>
    </ix-modal>
  `,
  styles: `
    .head {
      display: flex;
      align-items: flex-end;
      justify-content: space-between;
      gap: var(--theme-space-4, 1rem);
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
    .visually-hidden {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip-path: inset(50%);
    }
  `,
})
export class TrainList implements OnInit {
  private readonly api = inject(TRAINS_API);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  protected readonly session = inject(SessionService);

  protected projectId = '';
  protected readonly trains = signal<TrainInfo[]>([]);
  protected readonly next = signal<string | undefined>(undefined);
  protected readonly loading = signal(true);
  protected readonly error = signal<ApiError | null>(null);
  protected readonly includeArchived = signal(false);
  protected readonly errors = signal<Record<string, string>>({});
  protected readonly dates = windowText;

  protected name = '';
  protected startDate = '';
  protected endDate = '';
  protected description = '';

  protected dialog(): Modal {
    return this.host.nativeElement.querySelector('ix-modal') as unknown as Modal;
  }

  protected go(event: Event, commands: string[]): void {
    event.preventDefault();
    void this.router.navigate(commands);
  }

  async ngOnInit(): Promise<void> {
    this.projectId = this.route.snapshot.paramMap.get('projectId') ?? '';
    await this.load();
  }

  protected async toggleArchived(on: boolean): Promise<void> {
    this.includeArchived.set(on);
    await this.load();
  }

  private async load(): Promise<void> {
    this.loading.set(true);
    try {
      const page = await this.api.trains(this.projectId, {
        includeArchived: this.includeArchived(),
      });
      this.trains.set(page.items);
      this.next.set(page.nextCursor);
      this.error.set(null);
    } catch (e) {
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    } finally {
      this.loading.set(false);
    }
  }

  protected async more(): Promise<void> {
    try {
      const page = await this.api.trains(this.projectId, {
        includeArchived: this.includeArchived(),
        cursor: this.next(),
      });
      this.trains.update((all) => [...all, ...page.items]);
      this.next.set(page.nextCursor);
    } catch (e) {
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    }
  }

  protected openCreate(): void {
    this.name = '';
    this.startDate = '';
    this.endDate = '';
    this.description = '';
    this.errors.set({});
    void this.dialog().showModal();
  }

  protected async save(): Promise<void> {
    const draft = {
      name: this.name,
      startDate: this.startDate,
      endDate: this.endDate,
      description: this.description,
    };
    const problems = checkTrain(draft);
    // A train is saved by name, so the same name would silently overwrite its dates.
    if (!problems['name'] && this.trains().some((t) => t.name === draft.name)) {
      problems['name'] = 'A train with this name already exists.';
    }
    this.errors.set(problems);
    if (Object.keys(problems).length > 0) return;
    const body: NewTrain = {
      name: draft.name,
      startDate: draft.startDate,
      endDate: draft.endDate,
      ...(draft.description ? { description: draft.description } : {}),
    };
    try {
      const train = await this.api.create(this.projectId, body);
      await this.dialog().dismissModal();
      await this.router.navigate(['/projects', this.projectId, 'trains', train.id]);
    } catch (e) {
      const problem = e instanceof ApiError ? e : new ApiError(0, 'Request failed');
      const fields: FieldProblem[] = problem.errors.length
        ? problem.errors
        : [{ pointer: '', message: problem.detail ?? problem.title }];
      this.errors.set(fieldErrors(fields));
    }
  }
}
