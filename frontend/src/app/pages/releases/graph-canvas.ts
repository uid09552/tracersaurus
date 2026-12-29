import {
  Component,
  DestroyRef,
  ElementRef,
  computed,
  inject,
  input,
  output,
  signal,
  viewChild,
} from '@angular/core';
import { DOCUMENT } from '@angular/common';
import { RouterLink } from '@angular/router';
import type { ReleaseDetail, ReleaseLink } from '../../api/generated/types.gen';
import { formatDate } from '../../shared/dates';
import { GRAPH, cardHeight, fitZoom, graphLayout, stepZoom } from './graph.logic';
import { linkDetail, linkState, nextDate, stageSteps, statusOf } from './release.logic';

/**
 * The chosen release between what it needs and what needs it (REQ-REL-009): HTML cards, SVG
 * lines. The table below the graph is its text alternative.
 */
@Component({
  selector: 'app-graph-canvas',
  imports: [RouterLink],
  templateUrl: './graph-canvas.html',
  styleUrl: './graph-canvas.scss',
})
export class GraphCanvas {
  readonly detail = input.required<ReleaseDetail>();
  readonly today = input.required<string>();
  readonly chosen = output<string>();

  protected readonly size = GRAPH;
  protected readonly zoom = signal(100);
  protected readonly full = signal(false);
  private readonly document = inject(DOCUMENT);
  private readonly root = viewChild.required<ElementRef<HTMLElement>>('root');
  private readonly area = viewChild.required<ElementRef<HTMLElement>>('area');
  private readonly middle = viewChild.required<ElementRef<HTMLElement>>('middle');

  /** What the cards say; a downstream one waits for the release in the middle. */
  private readonly texts = computed(() => {
    const d = this.detail();
    const middle = `${d.release.serviceName} ${d.release.version}`;
    const text = (link: ReleaseLink, dependedOn?: string) => ({
      name: link.serviceVersion.serviceName,
      version: `${link.serviceVersion.version} · ${link.projectName}`,
      detail: linkDetail(link, this.today(), dependedOn),
    });
    return new Map([
      ...d.upstream.map((l) => [l, text(l)] as const),
      ...d.downstream.map((l) => [l, text(l, middle)] as const),
    ]);
  });
  protected readonly height = computed(() => cardHeight([...this.texts().values()]));
  protected readonly layout = computed(() =>
    graphLayout(this.detail().upstream, this.detail().downstream, this.height()),
  );
  protected readonly cards = computed(() =>
    this.layout().cards.map((c) => ({
      ...c,
      ...this.texts().get(c.link)!,
      id: c.link.serviceVersion.serviceVersionId,
      state: linkState(c.link),
      // Every second part is a date: it must not break at its hyphens.
      parts: this.texts()
        .get(c.link)!
        .detail.split(/(\d{2}-\d{2}-\d{4})/),
    })),
  );
  protected readonly release = computed(() => {
    const r = this.detail().release;
    const next = nextDate(r, this.today());
    return {
      ...r,
      name: `${r.serviceName} ${r.version}`,
      shown: statusOf(r),
      when: next ? `${formatDate(next.date)} · ${next.detail}` : 'No date',
      steps: stageSteps(r.stages, this.today()),
    };
  });

  constructor() {
    const onFull = () => this.full.set(!!this.document.fullscreenElement);
    this.document.addEventListener('fullscreenchange', onFull);
    inject(DestroyRef).onDestroy(() =>
      this.document.removeEventListener('fullscreenchange', onFull),
    );
  }

  /** The middle card, after a choice. */
  focus(): void {
    const card = this.middle().nativeElement;
    card.focus({ preventScroll: true });
    card.scrollIntoView({ block: 'nearest', inline: 'center' });
  }

  protected zoomBy(direction: 1 | -1): void {
    this.zoom.update((z) => stepZoom(z, direction));
  }

  protected fit(): void {
    this.zoom.set(fitZoom(this.area().nativeElement.clientWidth - 2, this.layout().width));
  }

  protected toggleFull(): void {
    if (this.document.fullscreenElement) void this.document.exitFullscreen();
    else void this.root().nativeElement.requestFullscreen();
  }
}
