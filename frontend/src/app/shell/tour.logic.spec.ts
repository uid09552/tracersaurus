import { describe, expect, it } from 'vitest';
import { firstOpen, readProgress, tourSteps, type TourReads } from './tour.logic';

/** A project with `n` of the things the tour asks for, in its order. */
function reads(n: number): TourReads {
  return {
    stages: async () => (n > 0 ? 1 : 0),
    services: async () => (n > 1 ? [{ id: 's1' }] : []),
    sprints: async () => (n > 2 ? 1 : 0),
    trains: async () => (n > 3 ? 1 : 0),
    versions: async () => (n > 4 ? [{ id: 'v1' }] : []),
    released: async () => n > 5,
  };
}

describe('guided tour (REQ-NAV-005)', () => {
  it('goes from the project to the first release, in the order each needs the last', () => {
    expect(tourSteps({ done: new Set() }).map((s) => s.id)).toEqual([
      'project',
      'stages',
      'services',
      'sprints',
      'train',
      'version',
      'release',
    ]);
  });

  it('offers only the project step without a project', async () => {
    const steps = tourSteps(await readProgress(undefined, reads(6)));
    expect(steps.filter((s) => s.href)).toHaveLength(1);
    expect(steps[0].href).toBe('/projects?new=1');
    expect(steps.some((s) => s.done)).toBe(false);
  });

  it('marks what exists and continues at the first open step', async () => {
    const steps = tourSteps(await readProgress('p1', reads(2)));
    expect(steps.filter((s) => s.done).map((s) => s.id)).toEqual(['project', 'stages', 'services']);
    expect(steps[firstOpen(steps)].id).toBe('sprints');
  });

  it('leads to the service and the version that exist', async () => {
    const steps = tourSteps(await readProgress('p1', reads(5)));
    const href = (id: string) => steps.find((s) => s.id === id)?.href;
    expect(href('train')).toBe('/projects/p1/trains');
    expect(href('version')).toBe('/projects/p1/services/s1/versions');
    expect(href('release')).toBe('/projects/p1/versions/v1');
  });

  it('counts a part it cannot read as open', async () => {
    const broken = { ...reads(6), sprints: () => Promise.reject(new Error('down')) };
    const steps = tourSteps(await readProgress('p1', broken));
    expect(steps.filter((s) => !s.done).map((s) => s.id)).toEqual(['sprints']);
  });
});
