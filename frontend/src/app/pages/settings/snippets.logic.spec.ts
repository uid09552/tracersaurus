import { KEY_PLACEHOLDER } from './keys.logic';
import { versionSnippets } from './snippets.logic';

const SERVICE = '0b6c1d7e-1111-4222-8333-444455556666';
const PROJECT = '0b6c1d7e-9999-4222-8333-444455556666';
const STAGES = [
  { id: 'stage-1', name: 'dev' },
  { id: 'stage-2', name: 'prod' },
];
const TARGET = { projectId: PROJECT, id: SERVICE, name: 'orders' };

describe('curl snippets of a service (REQ-SVC-007)', () => {
  const all = () => versionSnippets('https://t.example.com', TARGET, STAGES);
  const of = (id: string) => all().find((s) => s.id === id)?.command ?? '';

  it('sends the key placeholder in the header of every command', () => {
    expect(all().length).toBeGreaterThan(5);
    for (const s of all()) {
      expect(s.command).toContain(`-H "X-API-Key: ${KEY_PLACEHOLDER}"`);
      expect(s.command).toContain('https://t.example.com/api/v1/');
    }
  });

  it('registers and changes a version of this service', () => {
    expect(of('add')).toContain(
      `curl -X PUT 'https://t.example.com/api/v1/services/${SERVICE}/versions/1.0.0'`,
    );
    expect(of('update')).toContain('"releaseNotes"');
  });

  it('archives and restores with the ETag, as versions are not deleted', () => {
    expect(of('archive')).toContain('-X PATCH');
    expect(of('archive')).toContain(`-H 'If-Match: "ETAG"'`);
    expect(of('archive')).toContain('"archived": true');
    expect(of('restore')).toContain('"archived": false');
    expect(all().some((s) => s.command.includes('-X DELETE'))).toBe(false);
  });

  it('records a release with an idempotency key and names the stages', () => {
    expect(of('release')).toContain('# dev: stage-1');
    expect(of('release')).toContain('-H "Idempotency-Key: ');
    expect(of('release')).toContain('"kind": "released"');
  });

  it('keeps a stage name from leaving its comment line', () => {
    const [evil] = versionSnippets('https://t.example.com', TARGET, [
      { id: 'stage-1', name: 'dev\nrm -rf /' },
    ]).filter((s) => s.id === 'release');
    expect(evil.command.split('\n')).not.toContain('rm -rf /');
    expect(evil.command).toContain('# dev rm -rf /: stage-1');
  });

  /** What the shell hands to curl as the value of -d. */
  const sent = (command: string) => {
    const quoted = command.slice(command.indexOf("-d '") + 3).replaceAll("'\\''", '\u0000');
    expect(quoted.match(/'/g)?.length).toBe(2);
    return JSON.parse(quoted.slice(1, -1).replaceAll('\u0000', "'"));
  };

  it('starts with one call that registers a release', () => {
    const [first, second] = all();
    expect(first.id).toBe('register');
    expect(first.command).toContain("curl -X POST 'https://t.example.com/api/v1/releases'");
    expect(sent(first.command)).toEqual({
      project: PROJECT,
      service: 'orders',
      version: '<version>',
      stage: 'dev',
    });
    expect(first.command).toContain('# stage: dev, prod');
    for (const field of ['date', 'releaseNotes', 'tags']) {
      expect(first.command).toMatch(new RegExp(`^# .*${field}`, 'm'));
    }
    expect(second.id).toBe('plan');
    expect(sent(second.command)).toEqual({
      project: PROJECT,
      service: 'orders',
      version: '<version>',
      stage: 'dev',
      date: 'YYYY-MM-DD',
      kind: 'planned',
    });
  });

  it('leaves the stage out, and the plan, when the project has none', () => {
    const none = versionSnippets('https://t.example.com', TARGET, []);
    expect(sent(none[0].command)).toEqual({
      project: PROJECT,
      service: 'orders',
      version: '<version>',
    });
    expect(none.some((s) => s.id === 'plan')).toBe(false);
  });

  it('keeps names from leaving the quotes or the comment', () => {
    const name = `it's "$(id)" \\ \nrm -rf /`;
    const [register, plan] = versionSnippets('https://t.example.com', { ...TARGET, name }, [
      { id: 'stage-1', name },
    ]);
    for (const { command } of [register, plan]) {
      expect(sent(command).service).toBe(name);
      expect(sent(command).stage).toBe(name);
      expect(command.split('\n').some((line) => line.startsWith('rm'))).toBe(false);
    }
  });
});
