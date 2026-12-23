import { KEY_PLACEHOLDER } from './keys.logic';
import { versionSnippets } from './snippets.logic';

const SERVICE = '0b6c1d7e-1111-4222-8333-444455556666';
const STAGES = [{ id: 'stage-1', name: 'dev' }];

describe('curl snippets of a service (REQ-SVC-007)', () => {
  const all = () => versionSnippets('https://t.example.com', SERVICE, STAGES);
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
    const [evil] = versionSnippets('https://t.example.com', SERVICE, [
      { id: 'stage-1', name: 'dev\nrm -rf /' },
    ]).filter((s) => s.id === 'release');
    expect(evil.command.split('\n')).not.toContain('rm -rf /');
    expect(evil.command).toContain('# dev rm -rf /: stage-1');
  });
});
