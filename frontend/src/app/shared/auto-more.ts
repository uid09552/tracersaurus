import {
  AfterViewInit,
  Directive,
  ElementRef,
  OnChanges,
  OnDestroy,
  inject,
  input,
} from '@angular/core';

/**
 * Lazy loading for a paged table: put it on the "Show more" button and bind the
 * cursor of the next page. When the button scrolls near the viewport it is
 * clicked once per cursor, so a page is never fetched twice. The button stays,
 * for keyboards and for browsers without `IntersectionObserver`.
 */
@Directive({ selector: '[appAutoMore]' })
export class AutoMore implements AfterViewInit, OnChanges, OnDestroy {
  /** The cursor of the next page; each value is loaded automatically at most once. */
  readonly appAutoMore = input<string | undefined>();
  private readonly element = inject<ElementRef<HTMLElement>>(ElementRef).nativeElement;
  private observer: IntersectionObserver | undefined;
  private fired: string | undefined;

  ngAfterViewInit(): void {
    if (typeof IntersectionObserver === 'undefined') return;
    this.observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) this.confirm();
      },
      { rootMargin: '300px' },
    );
    this.observer.observe(this.element);
  }

  /** A new cursor means a new page is wanted: look at the button again. */
  ngOnChanges(): void {
    this.look();
  }

  ngOnDestroy(): void {
    this.observer?.disconnect();
  }

  private look(): void {
    if (!this.observer) return;
    this.observer.unobserve(this.element);
    this.observer.observe(this.element);
  }

  /**
   * The rows above the button can still be on their way (a table that renders on its own):
   * look again after two frames, and load only if the button is still near the viewport.
   */
  private confirm(): void {
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        if (this.element.getBoundingClientRect().top < window.innerHeight + 300) this.fire();
        else this.look();
      }),
    );
  }

  private fire(): void {
    const cursor = this.appAutoMore();
    if (!cursor || cursor === this.fired) return;
    this.fired = cursor;
    this.element.click();
  }
}
