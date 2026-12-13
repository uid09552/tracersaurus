import { TestBed } from '@angular/core/testing';
import { API, Api, ApiError, MeInfo, ProjectInfo } from '../api/api';
import { SessionService } from './session.service';

const me = (roles: MeInfo['roles'], devMode = false): MeInfo => ({
  subject: 's',
  displayName: 'Release Manager',
  tenant: { id: 't', name: 'Acme' },
  roles,
  authMethod: devMode ? 'dev' : 'jwt',
  devMode,
});

function setup(result: MeInfo | ApiError) {
  const api: Api = {
    me: () => (result instanceof ApiError ? Promise.reject(result) : Promise.resolve(result)),
    projects: () => Promise.resolve<ProjectInfo[]>([]),
  };
  TestBed.configureTestingModule({ providers: [{ provide: API, useValue: api }] });
  return TestBed.inject(SessionService);
}

describe('SessionService', () => {
  it('starts loading and has no caller', () => {
    const s = setup(me(['user']));
    expect(s.state()).toBe('loading');
    expect(s.me()).toBeNull();
    expect(s.canWrite()).toBe(false);
  });

  it('lets a user write', async () => {
    const s = setup(me(['user']));
    await s.load();
    expect(s.state()).toBe('ready');
    expect(s.canWrite()).toBe(true);
    expect(s.displayName()).toBe('Release Manager');
  });

  it('keeps a viewer read-only', async () => {
    const s = setup(me(['viewer']));
    await s.load();
    expect(s.canWrite()).toBe(false);
  });

  it('reports dev mode from /me', async () => {
    const s = setup(me(['user'], true));
    await s.load();
    expect(s.devMode()).toBe(true);
  });

  it('is not in dev mode by default', async () => {
    const s = setup(me(['user']));
    await s.load();
    expect(s.devMode()).toBe(false);
  });

  it('fails closed with the traceId of a problem response', async () => {
    const s = setup(new ApiError(401, 'Unauthorized', 'trace-123'));
    await s.load();
    expect(s.state()).toBe('error');
    expect(s.canWrite()).toBe(false);
    expect(s.error()?.traceId).toBe('trace-123');
  });
});
