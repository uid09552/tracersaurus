import { TestBed } from '@angular/core/testing';
import { Router, provideRouter } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';
import { App } from './app';
import { routes } from './app.routes';
import { provideIx } from './shell/ix';
import { API, Api, ApiError, MeInfo, PROJECTS_API, ProjectInfo, ProjectsApi } from './api/api';
import { AuthService } from './auth/auth.service';
import { SessionService } from './auth/session.service';
import { RUNTIME_CONFIG } from './runtime-config';
import { ProjectSwitcher } from './shell/project-switcher';
import { ProjectsService } from './shell/projects.service';

const q = (el: Element, id: string) => el.querySelector(`[data-testid="${id}"]`);
const prop = (el: Element, name: string) => (el as unknown as Record<string, unknown>)[name];
const all = (el: Element, sel: string) => Array.from(el.querySelectorAll(sel));

const caller = (roles: MeInfo['roles'], devMode = false): MeInfo => ({
  subject: 's',
  displayName: 'Release Manager',
  tenant: { id: 't', name: 'Acme' },
  roles,
  authMethod: devMode ? 'dev' : 'jwt',
  devMode,
});
const project = (id: string, name: string): ProjectInfo => ({
  id,
  name,
  labels: [],
  archived: false,
  audit: { createdAt: '2026-01-01T00:00:00Z' } as ProjectInfo['audit'],
});

/** jsdom has no IntersectionObserver; the iX components the projects page renders need one. */
class NoopObserver {
  observe(): void {}
  unobserve(): void {}
  disconnect(): void {}
  takeRecords(): [] {
    return [];
  }
}

describe('Cockpit shell', () => {
  beforeAll(() => vi.stubGlobal('IntersectionObserver', NoopObserver));
  afterAll(() => vi.unstubAllGlobals());

  let me: MeInfo | ApiError;
  let projects: ProjectInfo[];
  const logout = vi.fn(() => Promise.resolve());

  beforeEach(async () => {
    me = caller(['user']);
    projects = [project('p1', 'Payments'), project('p2', 'Checkout')];
    logout.mockClear();
    const api: Api = {
      me: () => (me instanceof ApiError ? Promise.reject(me) : Promise.resolve(me)),
      projects: () => Promise.resolve(projects),
    };
    const projectsApi: ProjectsApi = {
      search: () => Promise.resolve({ items: projects }),
      get: () => Promise.reject(new Error('not used')),
      create: () => Promise.reject(new Error('not used')),
      update: () => Promise.reject(new Error('not used')),
      labels: () => Promise.resolve([]),
    };
    await TestBed.configureTestingModule({
      imports: [App],
      providers: [
        provideRouter(routes),
        provideIx(),
        { provide: API, useValue: api },
        { provide: PROJECTS_API, useValue: projectsApi },
        {
          provide: AuthService,
          useValue: { enabled: false, logout, accessToken: () => undefined },
        },
        { provide: RUNTIME_CONFIG, useValue: {} },
      ],
    }).compileComponents();
  });

  async function render(url = '/') {
    const harness = await RouterTestingHarness.create();
    await TestBed.inject(SessionService).load();
    const fixture = TestBed.createComponent(App);
    await harness.navigateByUrl(url);
    fixture.detectChanges();
    await fixture.whenStable();
    const el = fixture.nativeElement as HTMLElement;
    const caller = me;
    if (!(caller instanceof ApiError)) {
      // The switcher and the banner load on demand (see App).
      await vi.waitFor(() => {
        fixture.detectChanges();
        expect(q(el, 'project-switcher')).not.toBeNull();
        if (caller.devMode) expect(q(el, 'dev-banner')).not.toBeNull();
      });
    }
    return { fixture, el, harness };
  }

  it('shows the product name in the header', async () => {
    const { el } = await render();
    expect(prop(q(el, 'app-title')!, 'name')).toBe('Tracersaurus');
  });

  it('groups the main sections under four root destinations', async () => {
    const { el } = await render();
    const menu = q(el, 'side-menu')!;
    const roots = Array.from(menu.children).filter((item) =>
      ['ix-menu-item', 'ix-menu-category'].includes(item.localName),
    );
    expect(roots.map((item) => prop(item, 'label'))).toEqual([
      'Dashboard',
      'Workspace',
      'Release Management',
      'Search',
    ]);
    expect(all(q(el, 'nav-workspace')!, 'ix-menu-item').map((item) => prop(item, 'label'))).toEqual(
      ['Projects', 'Services'],
    );
    expect(
      all(q(el, 'nav-release-management')!, 'ix-menu-item').map((item) => prop(item, 'label')),
    ).toEqual(['Releases', 'Calendar']);
  });

  it('marks the menu item of the current page as active', async () => {
    const { el } = await render('/releases');
    const active = all(el, '[data-testid="side-menu"] ix-menu-item').filter(
      (i) => prop(i, 'active') === true,
    );
    expect(active.map((i) => prop(i, 'label'))).toEqual(['Releases']);
  });

  it('marks Projects active on a project-specific route', async () => {
    const { el } = await render('/projects/p1');
    expect(prop(q(el, 'nav-projects')!, 'active')).toBe(true);
  });

  it('has a profile menu on the right with profile, settings and logout', async () => {
    const { el } = await render();
    const items = all(el, '[data-testid="profile-menu"] ix-dropdown-item');
    expect(items.map((i) => i.getAttribute('data-testid'))).toEqual([
      'menu-user-profile',
      'menu-settings',
      'menu-logout',
    ]);
    expect(items.map((i) => prop(i, 'label'))).toEqual(['User Profile', 'Settings', 'Logout']);
  });

  it('the profile menu is in the header, after the title', async () => {
    const { el } = await render();
    const header = el.querySelector('ix-application-header');
    expect(header?.contains(q(el, 'profile-menu'))).toBe(true);
    expect(header?.contains(q(el, 'side-menu'))).toBe(false);
  });

  it('profile and settings items open their pages', async () => {
    const { el, harness } = await render();
    (q(el, 'menu-user-profile') as HTMLElement).click();
    await harness.fixture.whenStable();
    expect(TestBed.inject(Router).url).toBe('/profile');
    (q(el, 'menu-settings') as HTMLElement).click();
    await harness.fixture.whenStable();
    expect(TestBed.inject(Router).url).toBe('/settings');
  });

  it('logout leads to the signed-out page', async () => {
    const { el, harness } = await render();
    (q(el, 'menu-logout') as HTMLElement).click();
    await harness.fixture.whenStable();
    expect(TestBed.inject(Router).url).toBe('/signed-out');
  });

  it('every page has a heading', async () => {
    const harness = await RouterTestingHarness.create();
    for (const [url, heading] of [
      ['/', 'Release Management'],
      ['/projects', 'Projects'],
      ['/releases', 'Releases'],
      ['/services', 'Services'],
      ['/profile', 'User Profile'],
      ['/settings', 'Settings'],
      ['/signed-out', 'Signed out'],
    ]) {
      await harness.navigateByUrl(url);
      expect(harness.routeNativeElement?.querySelector('h1')?.textContent?.trim()).toBe(heading);
    }
  });

  it('shows the caller in the profile menu', async () => {
    const { el } = await render();
    expect(prop(q(el, 'profile-menu')!, 'username')).toBe('Release Manager');
  });

  it('shows write controls to a user', async () => {
    const { el } = await render();
    expect(q(el, 'new-project')).not.toBeNull();
  });

  it('hides write controls from a viewer', async () => {
    me = caller(['viewer']);
    const { el } = await render();
    expect(q(el, 'new-project')).toBeNull();
    expect(q(el, 'project-switcher')).not.toBeNull();
  });

  it('shows the dev-mode banner on every page when the server is in dev mode', async () => {
    me = caller(['user'], true);
    const { el, harness } = await render('/projects');
    expect(q(el, 'dev-banner')?.textContent).toContain('Dev mode: authorization is disabled');
    expect(prop(q(el, 'dev-banner')!, 'persistent')).toBe(true);
    await harness.navigateByUrl('/settings');
    harness.fixture.detectChanges();
    expect(q(el, 'dev-banner')).not.toBeNull();
  });

  it('shows no banner outside dev mode', async () => {
    const { el } = await render();
    expect(q(el, 'dev-banner')).toBeNull();
  });

  it('lists the projects in the switcher', async () => {
    const { el } = await render();
    const labels = all(el, '[data-testid="project-switcher"] ix-select-item').map((i) =>
      prop(i, 'label'),
    );
    expect(labels).toEqual(['Payments', 'Checkout']);
  });

  it('keeps the selected project in the URL', async () => {
    const { el, harness } = await render();
    q(el, 'project-switcher')!.dispatchEvent(new CustomEvent('valueChange', { detail: 'p2' }));
    await harness.fixture.whenStable();
    expect(TestBed.inject(Router).url).toBe('/?project=p2');
  });

  describe('remembered project', () => {
    const KEY = 'tracersaurus.project';
    beforeEach(() => localStorage.clear());
    afterEach(() => localStorage.clear());

    it('asks to select a project', async () => {
      const { el } = await render();
      expect(prop(q(el, 'project-switcher')!, 'i18nPlaceholder')).toBe('Select project');
    });

    it('stores the selection in the browser', async () => {
      const { el, harness } = await render();
      q(el, 'project-switcher')!.dispatchEvent(new CustomEvent('valueChange', { detail: 'p2' }));
      await harness.fixture.whenStable();
      expect(localStorage.getItem(KEY)).toBe('p2');
    });

    it('selects the stored project again when the URL names none', async () => {
      localStorage.setItem(KEY, 'p2');
      const { el } = await render();
      await vi.waitFor(() => expect(TestBed.inject(Router).url).toBe('/?project=p2'));
      expect(prop(q(el, 'project-switcher')!, 'value')).toBe('p2');
    });

    it('keeps it when the user comes back to the dashboard from another page', async () => {
      localStorage.setItem(KEY, 'p2');
      const { harness } = await render('/settings');
      await harness.navigateByUrl('/');
      await vi.waitFor(() => expect(TestBed.inject(Router).url).toBe('/?project=p2'));
    });

    it('ignores a stored project that no longer exists', async () => {
      localStorage.setItem(KEY, 'gone');
      const { harness } = await render();
      await harness.fixture.whenStable();
      expect(TestBed.inject(Router).url).toBe('/');
    });

    it('does not redirect a deep link before the router has read the URL', async () => {
      localStorage.setItem(KEY, 'p2');
      TestBed.inject(ProjectsService).projects.set(projects);
      const router = TestBed.inject(Router);
      expect(router.navigated).toBe(false);
      const navigate = vi.spyOn(router, 'navigateByUrl');
      TestBed.createComponent(ProjectSwitcher);
      expect(navigate).not.toHaveBeenCalled();
    });

    it('lets a shared link win and remembers its project', async () => {
      localStorage.setItem(KEY, 'p1');
      await render('/?project=p2');
      await vi.waitFor(() => expect(localStorage.getItem(KEY)).toBe('p2'));
      expect(TestBed.inject(Router).url).toBe('/?project=p2');
    });
  });

  it('shows the error state with the traceId instead of the page when /me fails', async () => {
    me = new ApiError(401, 'Unauthorized', 'trace-9');
    const { el } = await render();
    expect(q(el, 'error-state')).not.toBeNull();
    expect(q(el, 'error-trace-id')?.textContent).toContain('trace-9');
    expect(q(el, 'new-project')).toBeNull();
    expect(q(el, 'page-title')).toBeNull();
  });

  it('logs out at the identity provider when login is configured', async () => {
    TestBed.overrideProvider(AuthService, {
      useValue: { enabled: true, logout, accessToken: () => undefined },
    });
    const { el } = await render();
    (q(el, 'menu-logout') as HTMLElement).click();
    expect(logout).toHaveBeenCalledOnce();
  });
});
