import { formatDateTime } from '../../shared/dates';
import { FormCard } from '../../shared/form-card';
import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  ElementRef,
  OnDestroy,
  OnInit,
  inject,
  input,
  signal,
  viewChild,
} from '@angular/core';
import { ApiError } from '../../api/api';
import { SBOMS_API, SbomItem, provideSbomsApi } from '../../api/sboms-api';
import { SessionService } from '../../auth/session.service';
import { ErrorState } from '../../states/error-state';

const POLL_MS = 1000;
const POLL_MAX = 120;

/**
 * SBOMs of one version (T7.6, REQ-SBOM-008): upload with progress, the summary
 * once the file is parsed, and the list of revisions with a download link. A
 * file that is not parsed yet is polled until it is parsed or failed.
 */
@Component({
  selector: 'app-sbom-panel',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideSbomsApi()],
  imports: [ErrorState, FormCard],
  template: `
    <app-form-card
      heading="SBOMs"
      headingId="sbom-heading"
      icon="doc"
      data-testid="sbom-panel"
      [compact]="true"
    >
      @if (session.canWrite()) {
        <ix-button
          cardActions
          variant="secondary"
          icon="plus"
          data-testid="upload-sbom"
          [disabled]="busy()"
          (click)="fileInput()?.nativeElement?.click()"
          >Upload SBOM</ix-button
        >
      }
      @if (session.canWrite()) {
        <div class="upload">
          <label for="sbom-file">SBOM file (CycloneDX or SPDX JSON)</label>
          <input
            #file
            id="sbom-file"
            data-testid="sbom-file"
            type="file"
            accept=".json,application/json"
            [disabled]="busy()"
            (change)="pick($event)"
          />
        </div>
      }
      @if (progress() !== null) {
        <progress
          data-testid="upload-progress"
          max="1"
          [value]="progress()"
          aria-label="Upload progress"
        ></progress>
      }
      @if (summary(); as s) {
        <p role="status" data-testid="upload-summary">{{ s }}</p>
      }
      @if (failure(); as f) {
        <p role="alert" data-testid="upload-error">{{ f }}</p>
      }
      @if (error(); as e) {
        <app-error-state [title]="e.title" [traceId]="e.traceId" />
      } @else if (items().length === 0 && !loading()) {
        <p class="soft" data-testid="sbom-empty">No SBOM has been uploaded for this version.</p>
      } @else {
        <div class="table-scroll" tabindex="0" role="region" aria-label="SBOM uploads">
          <table class="table" data-testid="sbom-table">
            <caption class="visually-hidden">
              SBOM revisions, newest first
            </caption>
            <thead>
              <tr>
                <th scope="col">Uploaded</th>
                <th scope="col">Format</th>
                <th scope="col">Status</th>
                <th scope="col">Components</th>
                <th scope="col">Licenses</th>
                <th scope="col"><span class="visually-hidden">Download</span></th>
              </tr>
            </thead>
            <tbody>
              @for (s of items(); track s.id) {
                <tr data-testid="sbom-row">
                  <td>{{ formatDateTime(s.uploadedAt) }}{{ s.current ? ' (current)' : '' }}</td>
                  <td>{{ s.format }} {{ s.specVersion ?? '' }}</td>
                  <td data-testid="sbom-status">{{ s.status }}</td>
                  <td data-testid="sbom-components">{{ s.componentCount ?? '' }}</td>
                  <td>{{ s.licenses.join(', ') }}</td>
                  <td>
                    <a
                      data-testid="sbom-download"
                      [href]="'#download-' + s.id"
                      (click)="download($event, s)"
                      >Download</a
                    >
                  </td>
                </tr>
              }
            </tbody>
          </table>
        </div>
      }
    </app-form-card>
  `,
  styles: `
    .upload {
      display: flex;
      flex-direction: column;
      gap: var(--theme-space-2, 0.5rem);
      margin-block: var(--theme-space-3, 0.75rem);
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
export class SbomPanel implements OnInit, OnDestroy {
  protected readonly formatDateTime = formatDateTime;
  readonly versionId = input.required<string>();
  protected readonly fileInput = viewChild<ElementRef<HTMLInputElement>>('file');
  protected readonly session = inject(SessionService);
  private readonly api = inject(SBOMS_API);

  protected readonly items = signal<SbomItem[]>([]);
  protected readonly loading = signal(true);
  protected readonly error = signal<ApiError | null>(null);
  protected readonly busy = signal(false);
  protected readonly progress = signal<number | null>(null);
  protected readonly summary = signal<string | null>(null);
  protected readonly failure = signal<string | null>(null);
  private timer: ReturnType<typeof setTimeout> | undefined;
  private destroyed = false;

  async ngOnInit(): Promise<void> {
    await this.reload();
  }

  ngOnDestroy(): void {
    this.destroyed = true;
    clearTimeout(this.timer);
  }

  private async reload(): Promise<void> {
    try {
      this.items.set(await this.api.list(this.versionId()));
      this.error.set(null);
    } catch (e) {
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    } finally {
      this.loading.set(false);
    }
  }

  protected async pick(event: Event): Promise<void> {
    const input = event.target as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    this.busy.set(true);
    this.summary.set(null);
    this.failure.set(null);
    this.progress.set(0);
    try {
      const sbom = await this.api.upload(this.versionId(), file, (f) => this.progress.set(f));
      await this.reload();
      await this.watch(sbom.id, 0);
    } catch (e) {
      this.failure.set(
        e instanceof ApiError ? `${e.title}${e.detail ? `: ${e.detail}` : ''}` : 'Upload failed',
      );
    } finally {
      this.busy.set(false);
      this.progress.set(null);
      input.value = '';
    }
  }

  /** Polls a pending file until it is parsed or failed, then shows the summary. */
  private async watch(id: string, round: number): Promise<void> {
    const sbom = await this.api.get(id);
    if (sbom.status === 'parsed') {
      this.summary.set(`parsed, ${sbom.componentCount ?? 0} components`);
    } else if (sbom.status === 'failed') {
      this.failure.set(
        `failed: ${sbom.error?.detail ?? sbom.error?.title ?? 'the file could not be read'}`,
      );
    } else if (round < POLL_MAX && !this.destroyed) {
      this.summary.set('pending: the file is being parsed');
      await new Promise<void>((resolve) => {
        this.timer = setTimeout(resolve, POLL_MS);
      });
      if (!this.destroyed) await this.watch(id, round + 1);
      return;
    }
    await this.reload();
  }

  protected async download(event: Event, sbom: SbomItem): Promise<void> {
    event.preventDefault();
    try {
      const blob = await this.api.download(sbom.id);
      const url = URL.createObjectURL(blob);
      const link = document.createElement('a');
      link.href = url;
      link.download = `sbom-${sbom.id}.json`;
      link.click();
      URL.revokeObjectURL(url);
    } catch (e) {
      this.failure.set(e instanceof ApiError ? e.title : 'Download failed');
    }
  }
}
