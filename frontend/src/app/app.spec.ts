import { TestBed } from '@angular/core/testing';
import { Router, provideRouter } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';
import { App, MOUNT_SHELL } from './app';

/** The Cloudscape layout is React; these tests record what the Angular shell tells it. */
const shell = vi.hoisted(() => ({
  last: undefined as unknown,
  destroy: undefined as unknown,
}));
const fakeShell = async () => ({
  render: (p: ShellProps) => {
    shell.last = p;
  },
  destroy: () => undefined,
});
const props = () => shell.last as ShellProps;
import { routes } from './app.routes';
import { provideIx } from './shell/ix';
import { API, Api, ApiError, MeInfo, PROJECTS_API, ProjectInfo, ProjectsApi } from './api/api';
import { COMMAND_SEARCH_API } from './api/command-search-api';
import { AuthService } from './auth/auth.service';
import { SessionService } from './auth/session.service';
import { RUNTIME_CONFIG } from './runtime-config';
import { ProjectSelection } from './shell/project-selection';
import { ProjectsService } from './shell/projects.service';
import type { ShellProps } from './cloudscape/shell-view';

const q = (el: Element, id: string) => el.querySelector(`[data-testid="${id}"]`);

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
  const signOut = vi.fn();

  beforeEach(async () => {
    me = caller(['user']);
    projects = [project('p1', 'Payments'), project('p2', 'Checkout')];
    signOut.mockClear();
    const api: Api = {
      me: () => (me instanceof ApiError ? Promise.reject(me) : Promise.resolve(me)),
      projects: () => Promise.resolve(projects),
    };
    const projectsApi: ProjectsApi = {
      delete: () => Promise.resolve(),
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
        { provide: MOUNT_SHELL, useValue: fakeShell },
        { provide: API, useValue: api },
        { provide: PROJECTS_API, useValue: projectsApi },
        { provide: COMMAND_SEARCH_API, useValue: {} },
        {
          provide: AuthService,
          useValue: { signOut, reauthenticate: () => false },
        },
        { provide: RUNTIME_CONFIG, useValue: {} },
      ],
    }).compileComponents();
  });

  async function render(url = '/') {
    shell.last = undefined;
    const harness = await RouterTestingHarness.create();
    await TestBed.inject(SessionService).load();
    const fixture = TestBed.createComponent(App);
    await harness.navigateByUrl(url);
    fixture.detectChanges();
    await fixture.whenStable();
    const el = fixture.nativeElement as HTMLElement;
    if (!(me instanceof ApiError)) {
      await vi.waitFor(() => {
        fixture.detectChanges();
        expect(shell.last).toBeDefined();
        expect(props().projects.length).toBe(projects.length);
      });
    }
    return { fixture, el, harness };
  }

  it('shows the product name in the layout', async () => {
    await render();
    expect(props().title).toBe('Tracersaurus');
  });

  it('shows the caller in the profile menu', async () => {
    await render();
    expect(props().userName).toBe('Release Manager');
  });

  it('marks the menu item of the current page as active', async () => {
    await render('/releases');
    expect(props().activeHref).toBe('/releases');
  });

  it('marks Projects active on a project-specific route', async () => {
    await render('/projects/p1');
    expect(props().activeHref).toBe('/projects');
  });

  it('gives the breadcrumbs of the page', async () => {
    await render('/services');
    expect(props().breadcrumbs.map((c) => c.text)).toEqual([
      'Tracersaurus',
      'Workspace',
      'Services',
    ]);
  });

  it('follows menu links inside the app', async () => {
    const { harness } = await render();
    props().onNavigate('/services');
    await harness.fixture.whenStable();
    expect(TestBed.inject(Router).url).toBe('/services');
  });

  it('profile and settings items open their pages', async () => {
    const { harness } = await render();
    props().onProfile('menu-user-profile');
    await harness.fixture.whenStable();
    expect(TestBed.inject(Router).url).toBe('/profile');
    props().onProfile('menu-settings');
    await harness.fixture.whenStable();
    expect(TestBed.inject(Router).url).toBe('/settings');
  });

  it('logout against a dev-mode server leads to the signed-out page', async () => {
    me = caller(['user'], true);
    const { harness } = await render();
    props().onProfile('menu-logout');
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

  it('shows write controls to a user', async () => {
    await render();
    expect(props().canWrite).toBe(true);
  });

  it('hides write controls from a viewer', async () => {
    me = caller(['viewer']);
    await render();
    expect(props().canWrite).toBe(false);
  });

  it('flags dev mode on every page when the server is in dev mode', async () => {
    me = caller(['user'], true);
    const { harness } = await render('/projects');
    expect(props().devMode).toBe(true);
    await harness.navigateByUrl('/settings');
    expect(props().devMode).toBe(true);
  });

  it('shows no banner outside dev mode', async () => {
    await render();
    expect(props().devMode).toBe(false);
  });

  it('lists the projects in the switcher', async () => {
    await render();
    expect(props().projects.map((p) => p.name)).toEqual(['Payments', 'Checkout']);
  });

  it('keeps the selected project in the URL', async () => {
    const { harness } = await render();
    props().onSelectProject('p2');
    await harness.fixture.whenStable();
    expect(TestBed.inject(Router).url).toBe('/?project=p2');
  });

  describe('remembered project', () => {
    const KEY = 'tracersaurus.project';
    beforeEach(() => localStorage.clear());
    afterEach(() => localStorage.clear());

    it('has no selection at first', async () => {
      await render();
      expect(props().selectedProject).toBeUndefined();
    });

    it('stores the selection in the browser', async () => {
      const { harness } = await render();
      props().onSelectProject('p2');
      await harness.fixture.whenStable();
      expect(localStorage.getItem(KEY)).toBe('p2');
    });

    it('selects the stored project again when the URL names none', async () => {
      localStorage.setItem(KEY, 'p2');
      await render();
      await vi.waitFor(() => expect(TestBed.inject(Router).url).toBe('/?project=p2'));
      await vi.waitFor(() => expect(props().selectedProject).toBe('p2'));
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
      TestBed.inject(ProjectSelection).sync();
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
    expect(q(el, 'page-title')).toBeNull();
  });

  it('logs out at the gateway, which ends the session (REQ-AUTH-025)', async () => {
    await render();
    props().onProfile('menu-logout');
    expect(signOut).toHaveBeenCalledOnce();
  });

  it('does not call the API on the signed-out page, which has no session', async () => {
    const meCall = vi.spyOn(TestBed.inject(API), 'me');
    window.history.replaceState(null, '', '/signed-out');
    try {
      const harness = await RouterTestingHarness.create();
      const fixture = TestBed.createComponent(App);
      await harness.navigateByUrl('/signed-out');
      fixture.detectChanges();
      await fixture.whenStable();
      fixture.detectChanges();
      expect(meCall).not.toHaveBeenCalled();
      expect(TestBed.inject(SessionService).state()).toBe('signed-out');
      expect(harness.routeNativeElement?.querySelector('h1')?.textContent?.trim()).toBe(
        'Signed out',
      );
    } finally {
      window.history.replaceState(null, '', '/');
    }
  });
});
