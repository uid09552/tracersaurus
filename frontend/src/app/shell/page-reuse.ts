import { ActivatedRouteSnapshot, BaseRouteReuseStrategy } from '@angular/router';

/**
 * A page reads its IDs from the path once, when it starts. A jump from one service to
 * another is the same route with another ID, so it needs a new page. Query parameters
 * (filters, sorting) keep the page.
 */
export class PageReuse extends BaseRouteReuseStrategy {
  override shouldReuseRoute(
    future: ActivatedRouteSnapshot,
    current: ActivatedRouteSnapshot,
  ): boolean {
    const keys = future.paramMap.keys;
    return (
      super.shouldReuseRoute(future, current) &&
      keys.length === current.paramMap.keys.length &&
      keys.every((k) => future.paramMap.get(k) === current.paramMap.get(k))
    );
  }
}
