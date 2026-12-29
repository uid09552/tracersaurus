import {
  Component,
  InjectionToken,
  ElementRef,
  OnDestroy,
  OnInit,
  computed,
  effect,
  inject,
  signal,
  viewChild,
} from '@angular/core';
import { NavigationEnd, Router, RouterOutlet } from '@angular/router';
import { filter } from 'rxjs';
import { AuthService } from './auth/auth.service';
import { SessionService } from './auth/session.service';
import type { ShellHandle } from './cloudscape/shell-view';
import { ErrorState } from './states/error-state';
import { CommandSearch, TOUR, searchItems } from './shell/command-search';
import { onLongPress } from './shell/long-press';
import { Snake } from './shell/snake';
import { Tour } from './shell/tour';
import { TourState } from './shell/tour-state';
import { ProjectSelection } from './shell/project-selection';
import { ProjectsService } from './shell/projects.service';
import { sideNavItems } from './shell/nav-model';
import { PageTrail } from './shell/page-trail';

/** Loads and mounts the Cloudscape layout. A token so tests can replace the React tree. */
export const MOUNT_SHELL = new InjectionToken<(host: HTMLElement) => Promise<ShellHandle>>(
  'MOUNT_SHELL',
  {
    providedIn: 'root',
    factory: () => async (host) => (await import('./cloudscape/shell-view')).mountShell(host),
  },
);

export const SIGNED_OUT_PATH = '/signed-out';

function isSignedOutPage(path: string): boolean {
  return path === SIGNED_OUT_PATH || path === `${SIGNED_OUT_PATH}/`;
}

/**
 * The cockpit: the Cloudscape app layout (top navigation, side navigation, breadcrumbs) is a
 * React tree in the `shell` element, loaded on demand. The routed page stays Angular and is
 * moved into the layout's content area.
 */
@Component({
  selector: 'app-root',
  imports: [RouterOutlet, ErrorState, Snake, Tour],
  templateUrl: './app.html',
  styleUrl: './app.scss',
})
export class App implements OnInit, OnDestroy {
  private readonly router = inject(Router);
  private readonly auth = inject(AuthService);
  private readonly selection = inject(ProjectSelection);
  private readonly trail = inject(PageTrail);
  private readonly search = inject(CommandSearch);
  protected readonly tour = inject(TourState);
  /** The easter egg behind a long press on the name (REQ-NAV-006). */
  protected readonly game = signal(false);
  private readonly stopLongPress = onLongPress('[class*="awsui_identity"]', () =>
    this.game.set(true),
  );
  private readonly searchItems = computed(() => {
    this.url(); // The selected project is in the URL.
    return searchItems(this.search.data(), this.search.versions(), {
      canWrite: this.session.canWrite(),
      project: this.selection.selected(),
    });
  });
  private readonly mountShell = inject(MOUNT_SHELL);
  protected readonly session = inject(SessionService);
  protected readonly projectList = inject(ProjectsService);

  private readonly shellHost = viewChild.required<ElementRef<HTMLElement>>('shell');
  private readonly pageHost = viewChild.required<ElementRef<HTMLElement>>('page');
  private readonly url = signal(this.router.url);
  private readonly handle = signal<ShellHandle | null>(null);
  private readonly nav = sideNavItems();
  /** A stable ref callback: React calls a new one on every render and the page would be moved each time. */
  private readonly contentHost = (el: HTMLElement | null): void => {
    if (el && this.pageHost().nativeElement.parentElement !== el) {
      el.appendChild(this.pageHost().nativeElement);
    }
  };

  constructor() {
    this.router.events
      .pipe(filter((e) => e instanceof NavigationEnd))
      .subscribe(() => this.url.set(this.router.url));
    effect(() => {
      const handle = this.handle();
      if (!handle) return;
      const url = this.url();
      const user = this.session.displayName();
      void this.projectList.projects();
      handle.render({
        title: 'Tracersaurus',
        userName: user || 'Signed-in user',
        canWrite: this.session.canWrite(),
        projects: this.projectList.projects(),
        selectedProject: this.selection.selected(),
        nav: this.nav,
        activeHref: this.activeHref(url),
        breadcrumbs: this.trail.crumbsFor(url),
        devMode: this.session.devMode(),
        search:
          this.session.state() === 'ready'
            ? {
                items: this.searchItems(),
                status: this.search.status(),
                onOpen: () => void this.search.open(),
                onType: (query) => this.search.type(query),
              }
            : null,
        onNavigate: (href) => {
          if (href === TOUR) this.tour.set(true);
          else void this.router.navigateByUrl(href);
        },
        onSelectProject: (id) => this.selection.select(id),
        onNewProject: () => this.selection.create(),
        onProfile: (id) => this.profile(id),
        onContentHost: this.contentHost,
      });
    });
  }

  async ngOnInit(): Promise<void> {
    this.handle.set(await this.mountShell(this.shellHost().nativeElement));
    this.url.set(this.router.url);
    // The gateway serves the signed-out page without a session (ADR 0020), so it must not call the API.
    if (isSignedOutPage(window.location.pathname)) this.session.signedOut();
    if (this.session.state() === 'loading') await this.session.load();
    if (this.session.state() !== 'ready') return;
    await this.projectList.ensure();
    this.selection.start();
    this.url.set(this.router.url);
  }

  ngOnDestroy(): void {
    this.stopLongPress();
    this.handle()?.destroy();
  }

  /** The menu entry of the current page: the longest entry path the URL starts with. */
  private activeHref(url: string): string {
    const path = url.split(/[?#]/)[0] || '/';
    const hrefs = ['/projects', '/services', '/releases', '/calendar', '/search'];
    return hrefs.find((h) => path === h || path.startsWith(`${h}/`)) ?? (path === '/' ? '/' : '');
  }

  private profile(id: string): void {
    if (id === 'menu-user-profile') void this.router.navigateByUrl('/profile');
    else if (id === 'menu-settings') void this.router.navigateByUrl('/settings');
    else this.logout();
  }

  /**
   * The gateway ends its session and the identity provider's, then returns to
   * the Signed-out page. A dev-mode server has no session to end.
   */
  private logout(): void {
    if (this.session.devMode()) {
      void this.router.navigateByUrl(SIGNED_OUT_PATH);
    } else {
      this.auth.signOut();
    }
  }
}
