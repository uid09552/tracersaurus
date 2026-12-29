import { defaultStage, releaseMenu } from './release-menu.logic';

/** REQ-REL-011: what the menu of a release row offers. */
describe('releaseMenu', () => {
  const ids = (canWrite: boolean) => releaseMenu(canWrite).map((i) => i.id);

  it('lets a viewer only open and copy', () => {
    expect(ids(false)).toEqual(['open-version', 'dependencies', 'copy-link', 'open-service']);
  });

  it('adds the changes for a user, grouped by version and service', () => {
    expect(releaseMenu(true).map((i) => `${i.group}:${i.id}`)).toEqual([
      'Version:open-version',
      'Version:dependencies',
      'Version:copy-link',
      'Version:stage-event',
      'Version:version-tags',
      'Version:withdraw',
      'Service:open-service',
      'Service:new-release',
      'Service:service-tags',
      'Service:service-description',
      'Service:archive-service',
    ]);
  });
});

describe('defaultStage', () => {
  const stage = (stageId: string, state: string) => ({ stageId, state });

  it('takes the next planned stage', () => {
    expect(defaultStage([stage('a', 'notPlanned'), stage('b', 'planned')], 'b')).toBe('b');
  });

  it('else the first stage that is not done', () => {
    expect(defaultStage([stage('a', 'released'), stage('b', 'notPlanned')])).toBe('b');
  });

  it('else the last stage', () => {
    expect(defaultStage([stage('a', 'released'), stage('b', 'skipped')])).toBe('b');
  });
});
