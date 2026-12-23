/**
 * The horizontal scroll position that puts today in the middle of the days that
 * are visible next to the `fixed` pixels of the sticky name columns.
 */
export function scrollLeftFor(marker: number, viewport: number, fixed: number): number {
  return Math.max(0, marker - fixed - (viewport - fixed) / 2);
}

/** Scrolls `container` to its `marker`; `fixed` is the last sticky element of a row. */
export function focusToday(container: HTMLElement, marker: Element, fixed: Element | null): void {
  const left = container.getBoundingClientRect().left;
  const at = marker.getBoundingClientRect().left - left + container.scrollLeft;
  const covered = fixed ? fixed.getBoundingClientRect().right - left : 0;
  container.scrollLeft = scrollLeftFor(at, container.clientWidth, covered);
}
