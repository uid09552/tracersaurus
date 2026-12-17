import { CUSTOM_ELEMENTS_SCHEMA, Component, OnInit, inject, signal } from '@angular/core';
import { ActivatedRoute, Router } from '@angular/router';
import { ApiError } from '../../api/api';
import {
  DependentInfo,
  PACKAGES_API,
  PackageInfo,
  providePackagesApi,
} from '../../api/packages-api';
import { SessionService } from '../../auth/session.service';
import { ErrorState } from '../../states/error-state';
import { checkTag } from '../settings/settings.logic';
import { stateLabel } from '../versions/versions.logic';
import { FormCard } from '../../shared/form-card';
import { toSignal } from '@angular/core/rxjs-interop';
import { Explore } from '../explore/explore';
import { Icon } from '../dashboard/icon';

/**
 * Global package search (T8.4, REQ-PKG-005): "which services contain X". Search
 * a package, open it, and see its tags and the service versions that contain it.
 * The query and the opened package live in the URL.
 */
@Component({
  selector: 'app-package-search',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [providePackagesApi()],
  imports: [ErrorState, Explore, FormCard, Icon],
  template: `
    <h1 class="ix-text-h1" data-testid="page-title">Search</h1>
    <nav class="tabs" aria-label="Search views">
      @for (t of tabs; track t.id) {
        <a
          [attr.data-testid]="'tab-' + t.id"
          [href]="t.id === 'explore' ? '/search?tab=explore' : '/search'"
          [attr.aria-current]="tab() === t.id ? 'page' : null"
          (click)="openTab($event, t.id)"
          ><app-icon [name]="t.icon" />{{ t.label }}</a
        >
      }
    </nav>

    @if (tab() === 'explore') {
      @defer (on immediate) {
        <app-explore />
      }
    } @else {
      <form
        class="filters"
        role="search"
        aria-label="Search packages"
        (submit)="$event.preventDefault()"
      >
        <ix-input
          data-testid="search-q"
          label="Package"
          placeholder="Name, namespace or purl"
          [value]="q()"
          (valueChange)="type($event.detail)"
        ></ix-input>
      </form>

      @if (error(); as e) {
        <app-error-state [title]="e.title" [traceId]="e.traceId" />
      } @else if (q().length >= 2 && !loading() && results().length === 0) {
        <ix-empty-state
          data-testid="empty-state"
          header="No package found"
          subHeader="No package of this tenant matches the search."
        ></ix-empty-state>
      } @else if (results().length > 0) {
        <table class="table" data-testid="package-table">
          <caption class="visually-hidden">
            Matching packages
          </caption>
          <thead>
            <tr>
              <th scope="col">Package</th>
              <th scope="col">Type</th>
              <th scope="col">Used by</th>
            </tr>
          </thead>
          <tbody>
            @for (p of results(); track p.id) {
              <tr data-testid="package-row">
                <td>
                  <a
                    data-testid="package-link"
                    [href]="'/search?package=' + p.id"
                    (click)="open($event, p)"
                    >{{ label(p) }}</a
                  >
                </td>
                <td>{{ p.type }}</td>
                <td data-testid="row-count">{{ p.dependentCount }}</td>
              </tr>
            }
          </tbody>
        </table>
        @if (next()) {
          <ix-button variant="secondary" data-testid="more-packages" (click)="morePackages()"
            >Show more</ix-button
          >
        }
      }

      @if (selected(); as p) {
        <section aria-labelledby="package-title" data-testid="package-detail">
          <h2 id="package-title" class="ix-text-h2">{{ label(p) }}</h2>
          @if (p.purl) {
            <p data-testid="detail-purl">{{ p.purl }}</p>
          }
          @if (p.licenses?.length) {
            <p data-testid="detail-licenses">Licenses: {{ p.licenses!.join(', ') }}</p>
          }
          @if (tagList(p).length > 0) {
            <ul class="tags" aria-label="Tags" data-testid="detail-tags">
              @for (t of tagList(p); track t) {
                <li>{{ t }}</li>
              }
            </ul>
          }
          @if (session.canWrite()) {
            <app-form-card
              heading="Edit tags"
              headingId="edit-tags-heading"
              icon="tag"
              data-testid="tag-editor"
            >
              <ul class="list">
                @for (t of draftEntries(); track t[0]) {
                  <li class="row" data-testid="tag-row">
                    <span
                      ><strong>{{ t[0] }}</strong> = {{ t[1] }}</span
                    >
                    <ix-button
                      variant="secondary"
                      data-testid="remove-tag"
                      (click)="removeTag(t[0])"
                      >Remove</ix-button
                    >
                  </li>
                }
              </ul>
              <div class="filters">
                <ix-input
                  data-testid="tag-key-input"
                  label="Key"
                  placeholder="license-file"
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
              @if (tagMessage()) {
                <p role="alert" data-testid="error-tag">{{ tagMessage() }}</p>
              }
              <ix-button data-testid="save-tags" [disabled]="!tagsChanged()" (click)="saveTags()"
                >Save tags</ix-button
              >
              @if (saveMessage()) {
                <p role="alert" data-testid="error-tags">{{ saveMessage() }}</p>
              }
            </app-form-card>
          }

          <h3 class="ix-text-h3">Service versions that contain it</h3>
          <ix-checkbox
            data-testid="transitive"
            label="Include indirect dependents"
            [checked]="transitive()"
            (checkedChange)="setTransitive($event.detail)"
          ></ix-checkbox>
          @if (dependentsError(); as e) {
            <app-error-state [title]="e.title" [traceId]="e.traceId" />
          } @else if (dependents().length === 0 && !loadingDependents()) {
            <ix-empty-state
              data-testid="dependents-empty"
              header="Nobody contains this package"
              subHeader="No service version has it in a current SBOM or as a manual dependency."
            ></ix-empty-state>
          } @else {
            @if (truncated()) {
              <p role="alert" data-testid="truncated">
                The list is incomplete: the search stopped at its limits.
              </p>
            }
            @if (archivedHidden()) {
              <p class="soft" data-testid="archived-hidden">
                {{ archivedHidden() }} withdrawn
                {{ archivedHidden() === 1 ? 'version is' : 'versions are' }} not shown.
              </p>
            }
            <table class="table" data-testid="dependents-table">
              <caption class="visually-hidden">
                Service versions that contain the package
              </caption>
              <thead>
                <tr>
                  <th scope="col">Service</th>
                  <th scope="col">Project</th>
                  <th scope="col">Version</th>
                  <th scope="col">Via</th>
                  <th scope="col">Stages</th>
                </tr>
              </thead>
              <tbody>
                @for (d of dependents(); track d.serviceVersion.serviceVersionId) {
                  <tr data-testid="dependent-row">
                    <td data-testid="dependent-service">{{ d.serviceVersion.serviceName }}</td>
                    <td>{{ d.projectName }}</td>
                    <td>
                      <a
                        data-testid="dependent-version"
                        [href]="
                          '/projects/' +
                          d.serviceVersion.projectId +
                          '/versions/' +
                          d.serviceVersion.serviceVersionId
                        "
                        (click)="goto($event, d)"
                        >{{ d.serviceVersion.version }}</a
                      >
                    </td>
                    <td>{{ d.direct ? 'Direct' : (d.path ?? []).join(' → ') }}</td>
                    <td>{{ stages(d) }}</td>
                  </tr>
                }
              </tbody>
            </table>
            @if (nextDependents()) {
              <ix-button
                variant="secondary"
                data-testid="more-dependents"
                (click)="moreDependents()"
                >Show more</ix-button
              >
            }
          }
        </section>
      }
    }
  `,
  styles: `
    .tabs {
      display: flex;
      gap: var(--theme-space-2, 0.5rem);
      margin-block: var(--theme-space-4, 1rem);
    }
    .tabs a {
      display: inline-flex;
      align-items: center;
      gap: var(--theme-space-2, 0.5rem);
      padding: var(--theme-space-2, 0.5rem) var(--theme-space-4, 1rem);
      border: 1px solid var(--si-sys-color-border-3);
      border-radius: var(--theme-space-2, 0.5rem);
      background: var(--si-sys-color-background-1);
      color: inherit;
      font-weight: 600;
      text-decoration: none;
    }
    .tabs a[aria-current] {
      border-color: transparent;
      background: var(--si-sys-color-background-accent);
      color: var(--si-sys-color-text-on-accent);
    }
    .filters {
      display: flex;
      gap: var(--theme-space-3, 0.75rem);
      margin-block: var(--theme-space-4, 1rem);
    }
    .tags {
      display: flex;
      flex-wrap: wrap;
      gap: var(--theme-space-2, 0.5rem);
      padding: 0;
      list-style: none;
    }
    .list {
      padding: 0;
      list-style: none;
    }
    .row {
      display: flex;
      align-items: center;
      gap: var(--theme-space-3, 0.75rem);
    }
    .soft {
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
export class PackageSearch implements OnInit {
  private readonly api = inject(PACKAGES_API);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);
  protected readonly session = inject(SessionService);
  private etag = '';
  private readonly queryParams = toSignal(inject(ActivatedRoute).queryParamMap, {
    requireSync: true,
  });
  protected readonly tabs = [
    { id: 'search', label: 'Search', icon: 'search' },
    { id: 'explore', label: 'Explore', icon: 'graph' },
  ];
  protected tab(): string {
    return this.queryParams().get('tab') === 'explore' ? 'explore' : 'search';
  }
  protected openTab(event: Event, id: string): void {
    event.preventDefault();
    void this.router.navigate([], {
      queryParams: id === 'explore' ? { tab: 'explore' } : {},
    });
  }
  protected tagKey = '';
  protected tagValue = '';
  protected readonly draft = signal<Record<string, string>>({});
  protected readonly tagMessage = signal('');
  protected readonly saveMessage = signal('');

  protected readonly q = signal('');
  protected readonly results = signal<PackageInfo[]>([]);
  protected readonly next = signal<string | undefined>(undefined);
  protected readonly loading = signal(false);
  protected readonly error = signal<ApiError | null>(null);

  protected readonly selected = signal<PackageInfo | null>(null);
  protected readonly transitive = signal(false);
  protected readonly dependents = signal<DependentInfo[]>([]);
  protected readonly nextDependents = signal<string | undefined>(undefined);
  protected readonly truncated = signal(false);
  protected readonly archivedHidden = signal(0);
  protected readonly loadingDependents = signal(false);
  protected readonly dependentsError = signal<ApiError | null>(null);
  private timer: ReturnType<typeof setTimeout> | undefined;

  async ngOnInit(): Promise<void> {
    const params = this.route.snapshot.queryParamMap;
    this.q.set(params.get('q') ?? '');
    this.transitive.set(params.get('transitive') === 'true');
    await this.runSearch();
    const id = params.get('package');
    if (id) await this.select(id);
  }

  protected label(p: PackageInfo): string {
    return p.version ? `${p.name} ${p.version}` : p.name;
  }

  protected tagList(p: PackageInfo): string[] {
    return Object.entries(p.tags ?? {}).map(([key, value]) => `${key}: ${value}`);
  }

  protected stages(d: DependentInfo): string {
    return d.stages.map((s) => `${s.stageName}: ${stateLabel(s.state)}`).join(', ');
  }

  protected type(text: string): void {
    clearTimeout(this.timer);
    this.q.set(text);
    this.timer = setTimeout(() => void this.update({ q: text || undefined }, true), 250);
  }

  protected open(event: Event, p: PackageInfo): void {
    event.preventDefault();
    void this.update({ package: p.id }, false).then(() => this.select(p.id));
  }

  protected goto(event: Event, d: DependentInfo): void {
    event.preventDefault();
    const v = d.serviceVersion;
    void this.router.navigate(['/projects', v.projectId, 'versions', v.serviceVersionId]);
  }

  protected setTransitive(on: boolean): void {
    this.transitive.set(on);
    void this.update({ transitive: on ? 'true' : undefined }, false);
    const id = this.selected()?.id;
    if (id) void this.loadDependents(id);
  }

  private async update(params: Record<string, string | undefined>, search: boolean): Promise<void> {
    await this.router.navigate([], {
      queryParams: params,
      queryParamsHandling: 'merge',
      replaceUrl: true,
    });
    if (search) await this.runSearch();
  }

  private async runSearch(): Promise<void> {
    const q = this.q();
    if (q.length < 2) {
      this.results.set([]);
      this.next.set(undefined);
      return;
    }
    this.loading.set(true);
    try {
      const page = await this.api.search(q);
      this.results.set(page.items);
      this.next.set(page.nextCursor);
      this.error.set(null);
    } catch (e) {
      this.results.set([]);
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    } finally {
      this.loading.set(false);
    }
  }

  protected async morePackages(): Promise<void> {
    try {
      const page = await this.api.search(this.q(), this.next());
      this.results.update((all) => [...all, ...page.items]);
      this.next.set(page.nextCursor);
    } catch (e) {
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    }
  }

  private async select(id: string): Promise<void> {
    try {
      const found = await this.api.get(id);
      this.adopt(found.package, found.etag);
      this.error.set(null);
    } catch (e) {
      this.selected.set(null);
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
      return;
    }
    await this.loadDependents(id);
  }

  private adopt(p: PackageInfo, etag: string): void {
    this.selected.set(p);
    this.etag = etag;
    this.draft.set({ ...(p.tags ?? {}) });
    this.tagMessage.set('');
    this.saveMessage.set('');
  }

  protected draftEntries(): [string, string][] {
    return Object.entries(this.draft()).sort(([a], [b]) => a.localeCompare(b));
  }

  protected tagsChanged(): boolean {
    const saved = this.selected()?.tags ?? {};
    const now = this.draft();
    const keys = Object.keys(now);
    return keys.length !== Object.keys(saved).length || keys.some((k) => saved[k] !== now[k]);
  }

  protected addTag(): void {
    const key = this.tagKey.trim();
    const message = checkTag(key, this.tagValue, this.draft());
    this.tagMessage.set(message ?? '');
    if (message) return;
    this.draft.update((t) => ({ ...t, [key]: this.tagValue }));
    this.tagKey = '';
    this.tagValue = '';
  }

  protected removeTag(key: string): void {
    this.draft.update((t) => Object.fromEntries(Object.entries(t).filter(([k]) => k !== key)));
  }

  protected async saveTags(): Promise<void> {
    const id = this.selected()?.id;
    if (!id) return;
    this.saveMessage.set('');
    try {
      const saved = await this.api.updateTags(id, this.etag, this.draft());
      this.adopt(saved.package, saved.etag);
    } catch (e) {
      const error = e instanceof ApiError ? e : new ApiError(0, 'Request failed');
      this.saveMessage.set(
        error.status === 412
          ? 'The package changed since you opened it. Open it again and repeat the edit.'
          : error.title,
      );
    }
  }

  private async loadDependents(id: string): Promise<void> {
    this.loadingDependents.set(true);
    try {
      const page = await this.api.dependents(id, this.transitive());
      this.dependents.set(page.items);
      this.nextDependents.set(page.nextCursor);
      this.truncated.set(page.truncated);
      this.archivedHidden.set(page.archivedHidden ?? 0);
      this.dependentsError.set(null);
    } catch (e) {
      this.dependents.set([]);
      this.dependentsError.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    } finally {
      this.loadingDependents.set(false);
    }
  }

  protected async moreDependents(): Promise<void> {
    const id = this.selected()?.id;
    if (!id) return;
    try {
      const page = await this.api.dependents(id, this.transitive(), this.nextDependents());
      this.dependents.update((all) => [...all, ...page.items]);
      this.nextDependents.set(page.nextCursor);
    } catch (e) {
      this.dependentsError.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    }
  }
}
