import { Component, computed, input } from '@angular/core';
import { Inline, parseMarkdown } from './markdown';

/** The inline parts of one line: every part is a text interpolation or a checked link. */
@Component({
  selector: 'app-md-inlines',
  template: `
    @for (i of items(); track $index) {
      @switch (i.t) {
        @case ('strong') {
          <strong>{{ i.text }}</strong>
        }
        @case ('em') {
          <em>{{ i.text }}</em>
        }
        @case ('code') {
          <code>{{ i.text }}</code>
        }
        @case ('link') {
          <a [href]="i.href" rel="noopener noreferrer">{{ i.text }}</a>
        }
        @default {
          {{ i.text }}
        }
      }
    }
  `,
})
export class MarkdownInlines {
  readonly items = input.required<Inline[]>();
}

/** Draws release notes from the parsed tree: text is interpolated, never parsed as HTML. */
@Component({
  selector: 'app-markdown',
  template: `
    @for (b of blocks(); track $index) {
      @switch (b.t) {
        @case ('heading') {
          @switch (b.level) {
            @case (1) {
              <h3>
                <app-md-inlines [items]="b.inlines" />
              </h3>
            }
            @case (2) {
              <h3>
                <app-md-inlines [items]="b.inlines" />
              </h3>
            }
            @case (3) {
              <h4>
                <app-md-inlines [items]="b.inlines" />
              </h4>
            }
            @default {
              <h5>
                <app-md-inlines [items]="b.inlines" />
              </h5>
            }
          }
        }
        @case ('list') {
          @if (b.ordered) {
            <ol>
              @for (item of b.items; track $index) {
                <li>
                  <app-md-inlines [items]="item" />
                </li>
              }
            </ol>
          } @else {
            <ul>
              @for (item of b.items; track $index) {
                <li>
                  <app-md-inlines [items]="item" />
                </li>
              }
            </ul>
          }
        }
        @case ('code') {
          <pre><code>{{ b.text }}</code></pre>
        }
        @default {
          <p><app-md-inlines [items]="b.inlines" /></p>
        }
      }
    }
  `,
  imports: [MarkdownInlines],
  styles: `
    :host {
      display: block;
      overflow-wrap: anywhere;
    }
    pre {
      overflow-x: auto;
    }
  `,
})
export class MarkdownView {
  readonly source = input('');
  protected readonly blocks = computed(() => parseMarkdown(this.source()));
}
