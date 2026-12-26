import {
  Component,
  DestroyRef,
  ElementRef,
  ViewEncapsulation,
  computed,
  inject,
  input,
  output,
  signal,
} from '@angular/core';
import { CARD, curveOf, fit, layoutOf, pathOf, type Graph } from './explore.logic';

/**
 * The explore graph as a layered flow: release trains, services with version, stages and
 * dependencies in columns, joined by curves. Click or press Enter on a card to select it.
 * The text alternative is the table of the explore tab.
 */
@Component({
  selector: 'app-flow-graph',
  encapsulation: ViewEncapsulation.None,
  template: `
    <svg
      role="group"
      [attr.aria-label]="label()"
      [attr.viewBox]="'0 0 ' + layout().width + ' ' + layout().height"
      [style.width.px]="layout().width"
    >
      @for (c of layout().columns; track c.title) {
        <g class="column-title">
          <text [attr.x]="c.x" y="12">{{ c.title }}</text>
          <text [attr.x]="c.x + card.width" y="12" text-anchor="end" class="count">
            {{ c.count }}
          </text>
          <line [attr.x1]="c.x" [attr.x2]="c.x + card.width" y1="20" y2="20" />
        </g>
      }
      <g class="links">
        @for (l of links(); track l.key) {
          <path
            class="link"
            data-testid="explore-link"
            [attr.data-from]="l.from"
            [class.dim]="path() !== null && !path()!.links.has(l.key)"
            [class.lit]="path() !== null && path()!.links.has(l.key)"
            [class.rolled-back]="l.rolledBack"
            [attr.d]="l.d"
          >
            @if (l.rolledBack) {
              <title>rolled back</title>
            }
          </path>
        }
      </g>
      <g class="nodes">
        @for (n of nodes(); track n.node.id) {
          <g
            class="node"
            data-testid="explore-node"
            role="button"
            tabindex="0"
            [attr.data-kind]="n.node.kind"
            [attr.aria-pressed]="n.node.id === selected()"
            [class.selected]="n.node.id === selected()"
            [class.dim]="path() !== null && !path()!.nodes.has(n.node.id)"
            [attr.transform]="'translate(' + n.x + ',' + n.y + ')'"
            (click)="pick.emit(n.node.id)"
            (keydown.enter)="pick.emit(n.node.id)"
            (keydown.space)="$event.preventDefault(); pick.emit(n.node.id)"
          >
            <rect rx="6" [attr.width]="card.width" [attr.height]="card.height" />
            <text
              class="name"
              x="10"
              [attr.y]="n.node.subtitle ? 13 : card.height / 2"
              dominant-baseline="middle"
            >
              {{
                fit(n.node.name ?? n.node.label, n.node.badge ? 13 : 22) + (n.node.badge ? ' ' : '')
              }}
            </text>
            @if (n.node.badge) {
              <rect
                class="badge"
                rx="5"
                [attr.x]="card.width - 8 - badgeWidth(n.node.badge)"
                y="9"
                [attr.width]="badgeWidth(n.node.badge)"
                height="18"
              />
              <text
                class="version"
                text-anchor="middle"
                dominant-baseline="middle"
                [attr.x]="card.width - 8 - badgeWidth(n.node.badge) / 2"
                [attr.y]="18"
              >
                {{ fit(n.node.badge, 10) }}
              </text>
            }
            @if (n.node.subtitle) {
              <text class="subtitle" x="10" y="27" dominant-baseline="middle">
                {{ n.node.subtitle }}
              </text>
            }
          </g>
        }
      </g>
    </svg>
  `,
  styles: `
    app-flow-graph {
      display: block;
      overflow-x: auto;
      padding: var(--theme-space-4, 1rem);
      border: 1px solid var(--si-sys-color-border-3);
      border-radius: var(--theme-space-3, 0.75rem);
      background-color: var(--si-sys-color-background-1);
      background-image: radial-gradient(var(--si-sys-color-border-3) 1px, transparent 1px);
      background-size: 20px 20px;

      svg {
        display: block;
        max-width: none;
        height: auto;
      }
      .column-title text {
        font-size: 9px;
        font-weight: 600;
        letter-spacing: 0.06em;
        text-transform: uppercase;
        fill: var(--si-sys-color-text-weak);
      }
      .column-title .count {
        letter-spacing: 0;
      }
      .column-title line {
        stroke: var(--si-sys-color-border-3);
      }
      .link {
        fill: none;
        stroke: var(--si-sys-color-border-accent);
        stroke-width: 1.5;
        opacity: 0.35;
        transition: opacity 0.2s ease;
      }
      .link.rolled-back {
        stroke: var(--si-sys-color-text-weak);
        stroke-dasharray: 5 4;
      }
      .link.lit {
        opacity: 0.9;
        stroke-width: 2;
      }
      .link.dim {
        opacity: 0.06;
      }
      .node {
        cursor: pointer;
        transition: opacity 0.2s ease;
      }
      .node:focus-visible {
        outline: none;
      }
      .node:focus-visible rect:first-child {
        stroke: var(--si-sys-color-text-primary);
        stroke-width: 3;
      }
      .node.dim {
        opacity: 0.3;
        filter: grayscale(1);
      }
      .node rect:first-child {
        fill: var(--explore-color);
        stroke: transparent;
        stroke-width: 3;
      }
      .node:hover rect:first-child {
        filter: brightness(1.12);
      }
      .node.selected rect:first-child {
        stroke: var(--si-sys-color-text-primary);
      }
      .node[data-kind='release'] {
        --explore-color: var(--explore-release);
      }
      .node[data-kind='service'] {
        --explore-color: var(--explore-service);
      }
      .node[data-kind='sub-service'] {
        --explore-color: var(--explore-sub-service);
      }
      .node[data-kind='stage'] {
        --explore-color: var(--explore-stage);
      }
      .node[data-kind='component'] {
        --explore-color: var(--explore-component);
      }
      .node text {
        font-size: 11px;
        fill: #fff;
        pointer-events: none;
        user-select: none;
      }
      .node .name {
        font-weight: 600;
      }
      .node .subtitle {
        font-size: 9px;
        opacity: 0.92;
      }
      .node .badge {
        fill: rgb(0 0 0 / 0.3);
      }
      .node .version {
        font-family: ui-monospace, monospace;
        font-size: 9px;
      }
    }
  `,
})
export class FlowGraph {
  readonly graph = input.required<Graph>();
  readonly selected = input<string | null>(null);
  readonly label = input.required<string>();
  readonly pick = output<string>();

  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef).nativeElement;
  /** The width the graph may fill, kept up to date while the window or the details panel change. */
  protected readonly available = signal(0);
  protected readonly card = CARD;
  protected readonly fit = fit;
  protected readonly layout = computed(() => layoutOf(this.graph(), this.available()));
  protected readonly path = computed(() => pathOf(this.graph(), this.selected()));
  protected readonly nodes = computed(() => {
    const { nodes } = this.layout();
    return this.graph().nodes.flatMap((node) => {
      const at = nodes.get(node.id);
      return at ? [{ node, x: at.x, y: at.y }] : [];
    });
  });
  protected readonly links = computed(() => {
    const { nodes } = this.layout();
    return this.graph().links.flatMap((l) => {
      const [from, to] = [nodes.get(l.source), nodes.get(l.target)];
      return from && to
        ? [
            {
              key: `${l.source}>${l.target}`,
              from: l.source,
              rolledBack: !!l.rolledBack,
              d: curveOf(from, to),
            },
          ]
        : [];
    });
  });

  constructor() {
    const watch = new ResizeObserver(() => this.available.set(this.contentWidth()));
    watch.observe(this.host);
    inject(DestroyRef).onDestroy(() => watch.disconnect());
  }

  private contentWidth(): number {
    const style = getComputedStyle(this.host);
    return this.host.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
  }

  protected badgeWidth(badge: string): number {
    return Math.min(badge.length, 10) * 5.5 + 10;
  }
}
