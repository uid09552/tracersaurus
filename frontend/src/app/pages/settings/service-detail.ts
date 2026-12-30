import { AppCheckbox, AppInput, AppSelect, AppTextarea } from '../../shared/fields';
import { VersionList } from '../versions/version-list';
import { HistoryTable } from '../../shared/history-table';
import { Icon } from '../dashboard/icon';
import { CUSTOM_ELEMENTS_SCHEMA, Component, OnInit, computed, inject, signal } from '@angular/core';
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
import type { ServiceUpdate } from '../../api/generated/types.gen';
import { SessionService } from '../../auth/session.service';
import { ErrorState } from '../../states/error-state';
import { TagList } from '../../shared/tag-list';
import { PageHeader } from '../../shared/page-header';
import { PageTrail } from '../../shell/page-trail';
import { fieldErrors } from '../projects/projects.logic';
import { tagKeysOf } from './settings.logic';
import { AttributeEditorPanel, AttributesEdit } from '../../shared/attribute-editor';
import { ServiceSnippets } from './service-snippets';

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
  imports: [
    AppCheckbox,
    AppInput,
    AppSelect,
    AppTextarea,
    VersionList,
    HistoryTable,
    Icon,
    ErrorState,
    TagList,
    PageHeader,
    AttributeEditorPanel,
    ServiceSnippets,
  ],
  template: `
    <app-page-header
      titleTestId="service-title"
      [subtitle]="service()?.description ?? ''"
      [heading]="service()?.name ?? 'Service'"
    >
    </app-page-header>
    @if (service(); as s) {
      <app-tag-list [tags]="s.tags" />
    }

    @if (error(); as e) {
      <app-error-state [title]="e.title" [traceId]="e.traceId" />
    } @else if (service()) {
      <nav class="tabs" aria-label="Sections of the service">
        @for (t of tabs; track t.id) {
          <a
            [attr.data-testid]="'tab-' + t.id"
            [href]="path() + (t.id === 'versions' ? '' : '?tab=' + t.id)"
            [attr.aria-current]="tab() === t.id ? 'page' : null"
            (click)="openTab($event, t.id)"
            >{{ t.label }}</a
          >
        }
      </nav>
      @switch (tab()) {
        @case ('versions') {
          <app-version-list [embedded]="true" />
        }
        @case ('history') {
          <app-history [filter]="{ serviceId: serviceId }" />
        }
        @case ('settings') {
          <div class="settings">
            <section aria-labelledby="h-details">
              <h2 id="h-details">Details</h2>
              <div class="form-split">
                <div>
                  <app-input
                    data-testid="detail-purl"
                    label="Package URL"
                    [disabled]="!session.canWrite()"
                    [value]="purl"
                    (valueChange)="purl = $event.detail"
                    [invalid]="!!messages()['purl']"
                  ></app-input>
                  @if (messages()['purl']; as message) {
                    <p role="alert" data-testid="error-purl">{{ message }}</p>
                  }
                </div>
                <div>
                  <app-textarea
                    data-testid="detail-description"
                    label="Description"
                    [disabled]="!session.canWrite()"
                    [value]="description"
                    (valueChange)="description = $event.detail"
                  ></app-textarea>
                </div>
                <div>
                  <app-select
                    data-testid="detail-version-rule"
                    label="Version rule"
                    helperText="Checked for new versions only"
                    [disabled]="!session.canWrite()"
                    [value]="ruleFormat()"
                    (valueChange)="ruleFormat.set($any($event.detail))"
                  >
                    <ix-select-item label="Any version" value="none" />
                    <ix-select-item label="SemVer 2.0.0" value="semver" />
                    <ix-select-item label="Regular expression" value="regex" />
                  </app-select>
                  @if (ruleFormat() === 'regex') {
                    <app-input
                      data-testid="detail-version-pattern"
                      label="Pattern (must match the whole version)"
                      [disabled]="!session.canWrite()"
                      [value]="rulePattern"
                      (valueChange)="rulePattern = $event.detail"
                      [invalid]="!!messages()['versionRule']"
                    ></app-input>
                  }
                  @if (messages()['versionRule']; as message) {
                    <p role="alert" data-testid="error-version-rule">{{ message }}</p>
                  }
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
            </section>
            <section aria-labelledby="h-tags">
              <h2 id="h-tags">Tags</h2>
              @if (!session.canWrite()) {
                <ul class="list" data-testid="tag-list">
                  @for (t of tagEntries(); track t[0]) {
                    <li class="row" data-testid="tag-row">
                      <span
                        ><strong data-testid="tag-key-text">{{ t[0] }}</strong> =
                        <span data-testid="tag-value-text">{{ t[1] }}</span></span
                      >
                    </li>
                  }
                </ul>
              }
              @if (session.canWrite()) {
                <app-attribute-editor
                  [value]="tags()"
                  [suggestions]="known()"
                  (edited)="editTags($event)"
                />
                <ix-button
                  data-testid="save-tags"
                  [disabled]="!tagsChanged() || !tagsValid()"
                  (click)="saveTags()"
                  ><app-icon class="btn-icon" name="save" />Save tags</ix-button
                >
                @if (messages()['tags']; as message) {
                  <p role="alert" data-testid="error-tags">{{ message }}</p>
                }
                @if (saved() === 'tags') {
                  <p role="status" data-testid="saved-tags">Tags saved.</p>
                }
              }
            </section>
            <section aria-labelledby="h-rules">
              <h2 id="h-rules">Stage rules</h2>
              <p class="hint">A stage without a rule is optional.</p>
              <ul class="list" data-testid="rule-list">
                @for (s of stages(); track s.id) {
                  <li class="row" data-testid="rule-row">
                    <app-checkbox
                      [attr.data-testid]="'rule-mandatory-' + s.name"
                      [label]="s.name + ' is mandatory'"
                      [disabled]="!session.canWrite()"
                      [checked]="mandatory().has(s.id)"
                      (checkedChange)="setMandatory(s.id, $event.detail)"
                    ></app-checkbox>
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
            </section>
            <section aria-labelledby="h-snippets">
              <h2 id="h-snippets">API snippets</h2>
              <app-service-snippets [service]="target()" [stages]="stages()" />
            </section>
          </div>
        }
      }
    }
  `,
  styles: `
    app-tag-list {
      display: block;
      margin-bottom: 0.5rem;
    }
    .tabs {
      display: flex;
      gap: 1.25rem;
      border-bottom: 1px solid var(--cs-border);
      margin-bottom: 0.75rem;
    }
    .tabs a {
      padding: 0.35rem 0;
      text-decoration: none;
      color: inherit;
      border-bottom: 2px solid transparent;
    }
    .tabs a[aria-current='page'] {
      border-bottom-color: var(--cs-accent);
      color: var(--cs-accent);
    }
    .settings {
      display: grid;
      grid-template-columns: repeat(auto-fit, minmax(min(100%, 26rem), 1fr));
      gap: 1rem;
      align-items: start;
    }
    .settings section {
      min-width: 0;
      border: 1px solid var(--cs-border);
      border-radius: 0.75rem;
      padding: 0.75rem 1rem 1rem;
    }
    .settings h2 {
      margin: 0 0 0.75rem;
      font-size: 1.05rem;
    }
    .hint {
      color: var(--theme-color-soft-text);
    }
    .settings .form-split {
      display: flex;
      flex-direction: column;
      gap: 1rem;
    }
    .settings .form-split > :last-child {
      padding-inline-start: 0;
      border-inline-start: 0;
    }
    .settings .form-actions {
      align-self: flex-start;
    }
    .form-split ix-input,
    .form-split ix-textarea {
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
  private readonly trail = inject(PageTrail);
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

  private readonly router = inject(Router);
  protected readonly tabs = [
    { id: 'versions', label: 'Versions' },
    { id: 'settings', label: 'Settings' },
    { id: 'history', label: 'History' },
  ] as const;
  protected readonly tab = signal<'versions' | 'settings' | 'history'>('versions');

  protected path(): string {
    return `/projects/${this.projectId}/services/${this.serviceId}`;
  }

  /** The open tab is kept in the address, so a reload shows it again (REQ-SVC-010). */
  protected openTab(event: Event, id: 'versions' | 'settings' | 'history'): void {
    event.preventDefault();
    this.tab.set(id);
    void this.router.navigate([], {
      relativeTo: this.route,
      queryParams: { tab: id === 'versions' ? null : id },
      queryParamsHandling: 'merge',
      replaceUrl: true,
    });
  }

  /** What the curl snippets fill in; the name is the saved one. */
  protected readonly target = computed(() => ({
    projectId: this.projectId,
    id: this.serviceId,
    name: this.service()?.name ?? '',
  }));

  protected purl = '';
  protected description = '';
  protected readonly ruleFormat = signal<'none' | 'semver' | 'regex'>('none');
  protected rulePattern = '';
  protected readonly tagsValid = signal(true);

  protected tagEntries(): [string, string][] {
    return Object.entries(this.tags()).sort(([a], [b]) => a.localeCompare(b));
  }

  protected tagsChanged(): boolean {
    const saved = this.service()?.tags ?? {};
    const now = this.tags();
    const keys = Object.keys(now);
    return keys.length !== Object.keys(saved).length || keys.some((k) => saved[k] !== now[k]);
  }

  constructor() {
    this.trail.enter();
  }

  async ngOnInit(): Promise<void> {
    const params = this.route.snapshot.paramMap;
    this.projectId = params.get('projectId') ?? '';
    this.serviceId = params.get('serviceId') ?? '';
    const asked = this.route.snapshot.queryParamMap.get('tab');
    this.tab.set(this.tabs.find((t) => t.id === asked)?.id ?? 'versions');
    try {
      const [{ service, etag }, stages, rules, services] = await Promise.all([
        this.api.service(this.serviceId),
        this.api.stages(this.projectId),
        this.api.rules(this.serviceId),
        this.api.services(this.projectId),
      ]);
      this.adopt(service, etag);
      this.trail.show({
        text: service.name,
        href: `/projects/${this.projectId}/services/${this.serviceId}`,
      });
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
    this.ruleFormat.set(service.versionRule?.format ?? 'none');
    this.rulePattern = service.versionRule?.pattern ?? '';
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

  protected editTags(edit: AttributesEdit): void {
    this.tags.set(edit.value);
    this.tagsValid.set(edit.valid);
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

  /** The rule to send, only when the form differs from what is saved. */
  private ruleChange(): Pick<ServiceUpdate, 'versionRule'> {
    const format = this.ruleFormat();
    const pattern = format === 'regex' ? this.rulePattern : undefined;
    const saved = this.service()?.versionRule;
    if (format === (saved?.format ?? 'none') && pattern === saved?.pattern) return {};
    return { versionRule: { format, ...(pattern ? { pattern } : {}) } };
  }

  protected async saveDetails(): Promise<void> {
    this.messages.update((m) => ({ ...m, details: '', purl: '', versionRule: '' }));
    try {
      const updated = await this.api.updateService(this.serviceId, this.etag, {
        description: this.description,
        ...(this.purl ? { purl: this.purl } : {}),
        ...this.ruleChange(),
      });
      this.service.set(updated);
      this.etag = (await this.api.service(this.serviceId)).etag;
    } catch (e) {
      const errors = fieldErrors(this.problem(e));
      this.messages.update((m) => ({
        ...m,
        purl: errors['purl'] ?? '',
        versionRule: errors['versionRule'] ?? '',
        details:
          errors['purl'] || errors['versionRule']
            ? ''
            : (errors['form'] ?? errors['description'] ?? ''),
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
