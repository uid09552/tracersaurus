import { VersionList } from '../versions/version-list';
import { Icon } from '../dashboard/icon';
import { CUSTOM_ELEMENTS_SCHEMA, Component, OnInit, inject, signal } from '@angular/core';
import { ActivatedRoute, Router } from '@angular/router';
import { provideSettingsApi } from '../../api/settings-api';
import {
  ApiError,
  FieldProblem,
  Requirement,
  SETTINGS_API,
  ServiceInfo,
  StageInfo,
} from '../../api/api';
import { SessionService } from '../../auth/session.service';
import { ErrorState } from '../../states/error-state';
import { FormCard } from '../../shared/form-card';
import { PageHeader } from '../../shared/page-header';
import { fieldErrors } from '../projects/projects.logic';
import { checkTag, suggestKeys, tagKeysOf } from './settings.logic';

/**
 * A service (T3.4): its description and purl, its tags (with key suggestions
 * from the other services of the project) and its stage rules. Each section
 * saves on its own, with the ETag it was read with. iX web components directly
 * (DESIGN.md); the server decides what is allowed.
 */
@Component({
  selector: 'app-service-detail',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideSettingsApi()],
  imports: [VersionList, Icon, ErrorState, FormCard, PageHeader],
  template: `
    <a [href]="'/projects/' + projectId" class="back-link" (click)="back($event)"
      ><app-icon name="back" />Back to the project</a
    >
    <app-page-header
      icon="cog"
      titleTestId="service-title"
      subtitle="Versions, details, tags and stage rules of this service"
      [heading]="service()?.name ?? 'Service'"
    >
    </app-page-header>

    @if (error(); as e) {
      <app-error-state [title]="e.title" [traceId]="e.traceId" />
    } @else if (service()) {
      <div class="layout">
        <section class="versions" aria-label="Versions">
          <app-version-list [embedded]="true" />
        </section>
        <div class="settings">
          <app-form-card heading="Details" headingId="details-heading" icon="info" [compact]="true">
            <div class="form-split">
              <div>
                <ix-input
                  data-testid="detail-purl"
                  label="Package URL"
                  [disabled]="!session.canWrite()"
                  [value]="purl"
                  (valueChange)="purl = $event.detail"
                  [class.ix-invalid]="!!messages()['purl']"
                ></ix-input>
                @if (messages()['purl']; as message) {
                  <p role="alert" data-testid="error-purl">{{ message }}</p>
                }
              </div>
              <div>
                <ix-textarea
                  [textareaRows]="5"
                  [textareaWidth]="'100%'"
                  data-testid="detail-description"
                  label="Description"
                  textarea-rows="3"
                  textarea-width="100%"
                  [disabled]="!session.canWrite()"
                  [value]="description"
                  (valueChange)="description = $event.detail"
                ></ix-textarea>
              </div>
              @if (session.canWrite()) {
                <div class="form-actions">
                  <ix-button data-testid="save-service-details" (click)="saveDetails()"
                    ><app-icon class="btn-icon" name="save" />Save details</ix-button
                  >
                </div>
              }
            </div>
            @if (messages()['details']; as message) {
              <p role="alert" data-testid="error-details">{{ message }}</p>
            }
          </app-form-card>

          <app-form-card heading="Tags" headingId="tags-heading" icon="tag" [compact]="true">
            <ul class="list" data-testid="tag-list">
              @for (t of tagEntries(); track t[0]) {
                <li class="row" data-testid="tag-row">
                  <span
                    ><strong data-testid="tag-key-text">{{ t[0] }}</strong> =
                    <span data-testid="tag-value-text">{{ t[1] }}</span></span
                  >
                  @if (session.canWrite()) {
                    <ix-button
                      variant="secondary"
                      data-testid="remove-tag"
                      (click)="removeTag(t[0])"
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
                  (valueChange)="typeKey($event.detail)"
                ></ix-input>
                <ix-input
                  data-testid="tag-value-input"
                  label="Value"
                  [value]="tagValue"
                  (valueChange)="tagValue = $event.detail"
                ></ix-input>
                <ix-button data-testid="add-tag" (click)="addTag()"
                  ><app-icon class="btn-icon" name="plus" />Add tag</ix-button
                >
              </div>
              @if (suggestions().length > 0) {
                <div class="chips" role="group" aria-label="Known tag keys">
                  @for (k of suggestions(); track k) {
                    <ix-button
                      variant="secondary"
                      data-testid="key-suggestion"
                      (click)="pickKey(k)"
                      >{{ k }}</ix-button
                    >
                  }
                </div>
              }
              @if (messages()['tag']; as message) {
                <p role="alert" data-testid="error-tag">{{ message }}</p>
              }
              <ix-button data-testid="save-tags" [disabled]="!tagsChanged()" (click)="saveTags()"
                ><app-icon class="btn-icon" name="save" />Save tags</ix-button
              >
              @if (messages()['tags']; as message) {
                <p role="alert" data-testid="error-tags">{{ message }}</p>
              }
              @if (saved() === 'tags') {
                <p role="status" data-testid="saved-tags">Tags saved.</p>
              }
            }
          </app-form-card>

          <app-form-card
            heading="Stage rules"
            headingId="rules-heading"
            icon="rules"
            [compact]="true"
          >
            <p class="hint">A stage without a rule is optional.</p>
            <ul class="list" data-testid="rule-list">
              @for (s of stages(); track s.id) {
                <li class="row" data-testid="rule-row">
                  <ix-checkbox
                    [attr.data-testid]="'rule-mandatory-' + s.name"
                    [label]="s.name + ' is mandatory'"
                    [disabled]="!session.canWrite()"
                    [checked]="mandatory().has(s.id)"
                    (checkedChange)="setMandatory(s.id, $event.detail)"
                  ></ix-checkbox>
                </li>
              }
            </ul>
            @if (session.canWrite()) {
              <ix-button data-testid="save-rules" (click)="saveRules()"
                ><app-icon class="btn-icon" name="save" />Save rules</ix-button
              >
              @if (messages()['rules']; as message) {
                <p role="alert" data-testid="error-rules">{{ message }}</p>
              }
              @if (saved() === 'rules') {
                <p role="status" data-testid="saved-rules">Rules saved.</p>
              }
            }
          </app-form-card>
        </div>
      </div>
    }
  `,
  styles: `
    .layout {
      display: grid;
      grid-template-columns: minmax(0, 3fr) minmax(20rem, 2fr);
      gap: var(--theme-space-4, 1rem);
      align-items: start;
    }
    .versions {
      margin-block: var(--theme-space-2, 0.5rem);
    }
    @media (max-width: 56rem) {
      .layout {
        grid-template-columns: minmax(0, 1fr);
      }
    }
    .hint {
      color: var(--theme-color-soft-text);
    }
    .settings {
      min-width: 0;
    }
    .settings .form-split {
      grid-template-columns: minmax(0, 1fr);
      gap: var(--theme-space-3, 0.75rem);
    }
    .settings .form-split > :last-child {
      padding-inline-start: 0;
      border-inline-start: 0;
    }
    .settings .form-split ix-input,
    .settings .form-split ix-textarea {
      display: block;
      width: 100%;
    }
    .list {
      list-style: none;
      padding: 0;
      margin-block: var(--theme-space-2, 0.5rem);
    }
    .row {
      display: flex;
      justify-content: space-between;
      align-items: center;
      padding-block: var(--theme-space-2, 0.5rem);
      border-bottom: 1px solid var(--theme-color-soft-bdr);
    }
    .row > span {
      min-width: 0;
      overflow-wrap: anywhere;
    }
    .toolbar,
    .chips {
      display: flex;
      flex-wrap: wrap;
      align-items: flex-end;
      gap: var(--theme-space-2, 0.5rem);
      margin-block: var(--theme-space-3, 0.75rem);
    }
  `,
})
export class ServiceDetail implements OnInit {
  private readonly api = inject(SETTINGS_API);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);
  protected readonly session = inject(SessionService);

  protected projectId = '';
  protected serviceId = '';
  private etag = '';
  private rulesEtag = '';

  protected readonly service = signal<ServiceInfo | null>(null);
  protected readonly stages = signal<StageInfo[]>([]);
  protected readonly error = signal<ApiError | null>(null);
  protected readonly messages = signal<Record<string, string>>({});
  protected readonly saved = signal<'tags' | 'rules' | ''>('');
  protected readonly tags = signal<Record<string, string>>({});
  protected readonly mandatory = signal<Set<string>>(new Set());
  protected readonly known = signal<string[]>([]);
  protected readonly suggestions = signal<string[]>([]);

  protected purl = '';
  protected description = '';
  protected tagKey = '';
  protected tagValue = '';

  /** A plain link that routes inside the app (`RouterLink` would land in the first bundle). */
  protected back(event: Event): void {
    event.preventDefault();
    void this.router.navigate(['/projects', this.projectId]);
  }

  protected tagEntries(): [string, string][] {
    return Object.entries(this.tags()).sort(([a], [b]) => a.localeCompare(b));
  }

  protected tagsChanged(): boolean {
    const saved = this.service()?.tags ?? {};
    const now = this.tags();
    const keys = Object.keys(now);
    return keys.length !== Object.keys(saved).length || keys.some((k) => saved[k] !== now[k]);
  }

  async ngOnInit(): Promise<void> {
    const params = this.route.snapshot.paramMap;
    this.projectId = params.get('projectId') ?? '';
    this.serviceId = params.get('serviceId') ?? '';
    try {
      const [{ service, etag }, stages, rules, services] = await Promise.all([
        this.api.service(this.serviceId),
        this.api.stages(this.projectId),
        this.api.rules(this.serviceId),
        this.api.services(this.projectId),
      ]);
      this.adopt(service, etag);
      this.stages.set(stages);
      this.applyRules(rules);
      this.known.set(tagKeysOf(services));
    } catch (e) {
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    }
  }

  private adopt(service: ServiceInfo, etag: string): void {
    this.service.set(service);
    this.etag = etag;
    this.purl = service.purl ?? '';
    this.description = service.description ?? '';
    this.tags.set({ ...service.tags });
  }

  private applyRules(rules: {
    items: { stageId: string; requirement: Requirement }[];
    etag: string;
  }): void {
    this.rulesEtag = rules.etag;
    this.mandatory.set(
      new Set(rules.items.filter((r) => r.requirement === 'mandatory').map((r) => r.stageId)),
    );
  }

  private problem(e: unknown): FieldProblem[] {
    const problem = e instanceof ApiError ? e : new ApiError(0, 'Request failed');
    return problem.errors.length
      ? problem.errors
      : [{ pointer: '', message: problem.detail ?? problem.title }];
  }

  protected typeKey(text: string): void {
    this.tagKey = text;
    this.suggestions.set(suggestKeys(this.known(), text, Object.keys(this.tags())));
  }

  protected pickKey(key: string): void {
    this.tagKey = key;
    this.suggestions.set([]);
  }

  protected addTag(): void {
    const key = this.tagKey.trim();
    const message = checkTag(key, this.tagValue, this.tags());
    this.messages.update((m) => ({ ...m, tag: message ?? '' }));
    if (message) return;
    this.tags.update((t) => ({ ...t, [key]: this.tagValue }));
    this.tagKey = '';
    this.tagValue = '';
    this.suggestions.set([]);
    this.saved.set('');
  }

  protected removeTag(key: string): void {
    this.tags.update((tags) => Object.fromEntries(Object.entries(tags).filter(([k]) => k !== key)));
    this.saved.set('');
  }

  protected async saveTags(): Promise<void> {
    this.messages.update((m) => ({ ...m, tags: '' }));
    try {
      const updated = await this.api.updateService(this.serviceId, this.etag, {
        tags: this.tags(),
      });
      this.service.set(updated);
      this.etag = (await this.api.service(this.serviceId)).etag;
      this.saved.set('tags');
    } catch (e) {
      this.messages.update((m) => ({ ...m, tags: this.problem(e)[0].message }));
    }
  }

  protected async saveDetails(): Promise<void> {
    this.messages.update((m) => ({ ...m, details: '', purl: '' }));
    try {
      const updated = await this.api.updateService(this.serviceId, this.etag, {
        description: this.description,
        ...(this.purl ? { purl: this.purl } : {}),
      });
      this.service.set(updated);
      this.etag = (await this.api.service(this.serviceId)).etag;
    } catch (e) {
      const errors = fieldErrors(this.problem(e));
      this.messages.update((m) => ({
        ...m,
        purl: errors['purl'] ?? '',
        details: errors['purl'] ? '' : (errors['form'] ?? errors['description'] ?? ''),
      }));
    }
  }

  protected setMandatory(stageId: string, on: boolean): void {
    this.mandatory.update((set) => {
      const next = new Set(set);
      if (on) next.add(stageId);
      else next.delete(stageId);
      return next;
    });
    this.saved.set('');
  }

  protected async saveRules(): Promise<void> {
    this.messages.update((m) => ({ ...m, rules: '' }));
    const items = this.stages().map((s) => ({
      stageId: s.id,
      requirement: (this.mandatory().has(s.id) ? 'mandatory' : 'optional') as Requirement,
    }));
    try {
      this.applyRules(await this.api.setRules(this.serviceId, this.rulesEtag, items));
      this.saved.set('rules');
    } catch (e) {
      this.messages.update((m) => ({ ...m, rules: this.problem(e)[0].message }));
    }
  }
}
