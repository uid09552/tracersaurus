import { describe, expect, it } from 'vitest';
import {
  linkDetail,
  linkState,
  nextDate,
  originLabel,
  progressText,
  riskSentence,
  stageSteps,
  statusOf,
} from './release.logic';

const TODAY = '2027-01-04';
const stage = (stageName: string, state: string, extra: object = {}) => ({
  stageId: stageName,
  stageName,
  requirement: 'mandatory' as const,
  state: state as 'planned',
  ...extra,
});

/** REQ-REL-006: status, stages and next date of a row. */
describe('statusOf', () => {
  const next = { stageId: 'p', stageName: 'prod', plannedDate: '2027-01-08' };
  it.each([
    [{ status: 'overdue', atRisk: true, nextStage: next }, 'Overdue'],
    [{ status: 'open', atRisk: true, nextStage: next }, 'At risk'],
    [{ status: 'open', atRisk: false, nextStage: next }, 'On track'],
    [{ status: 'open', atRisk: false }, 'Not planned'],
    [{ status: 'released', atRisk: false }, 'Released'],
  ] as const)('%o is %s', (release, label) => {
    expect(statusOf(release).label).toBe(label);
    expect(statusOf(release).symbol).not.toBe('');
  });
});

describe('stages', () => {
  const stages = [
    stage('dev', 'released', { actualAt: '2027-01-02T10:00:00Z' }),
    stage('qa', 'skipped'),
    stage('it', 'released', {
      actualAt: '2027-01-03T10:00:00Z',
      rolledBackAt: '2027-01-03T11:00:00Z',
    }),
    stage('uat', 'planned', { plannedDate: '2027-01-03' }),
    stage('pre', 'planned', { plannedDate: '2027-01-04' }),
    stage('prod', 'notPlanned'),
  ];

  it('each have a kind that is said in words', () => {
    expect(stageSteps(stages, TODAY).map((s) => `${s.name} ${s.kind}`)).toEqual([
      'dev published',
      'qa skipped',
      'it rolledBack',
      'uat overdue',
      'pre planned',
      'prod open',
    ]);
    expect(stageSteps(stages, TODAY).map((s) => s.text)).toContain('rolled back');
  });

  it('done means published or skipped', () => {
    expect(progressText(stages)).toBe('2 of 6 stages');
  });

  it('shows the next planned stage with the days left or overdue', () => {
    const at = (plannedDate: string) =>
      nextDate({ stages: [], nextStage: { stageId: 'p', stageName: 'prod', plannedDate } }, TODAY);
    expect(at('2027-01-08')).toEqual({ date: '2027-01-08', detail: 'prod · in 4 days' });
    expect(at('2027-01-05')?.detail).toBe('prod · in 1 day');
    expect(at('2027-01-04')?.detail).toBe('prod · today');
    expect(at('2027-01-02')?.detail).toBe('prod · 2 days overdue');
  });

  it('without a plan shows the latest release that stands', () => {
    expect(nextDate({ stages }, TODAY)).toEqual({ date: '2027-01-02', detail: 'released on dev' });
    expect(nextDate({ stages: [stage('dev', 'notPlanned')] }, TODAY)).toBeNull();
  });
});

/** REQ-REL-008: each link says its state, stage and date. */
describe('links', () => {
  it('name the origin', () => {
    expect(originLabel(['manual'])).toBe('Manual');
    expect(originLabel(['sbom'])).toBe('SBOM');
    expect(originLabel(['sbom', 'manual'])).toBe('Manual + SBOM');
  });

  it('say the state in words, and withdrawn before it', () => {
    expect(linkState({ state: 'atRisk' }).label).toBe('At risk');
    expect(linkState({ state: 'waiting' }).label).toBe('Waiting');
    expect(linkState({ state: 'ready' }).label).toBe('Ready');
    expect(linkState({ withdrawn: true }).label).toBe('Withdrawn');
    expect(linkState({}).label).toBe('Nothing planned');
  });

  it('say the stage and date that gave the state', () => {
    expect(linkDetail({ state: 'ready', stageName: 'prod' }, TODAY)).toBe('ready for prod');
    expect(
      linkDetail({ state: 'waiting', stageName: 'prod', plannedDate: '2027-01-07' }, TODAY),
    ).toBe('prod planned 07-01-2027');
    expect(
      linkDetail({ state: 'atRisk', stageName: 'prod', plannedDate: '2027-01-11' }, TODAY),
    ).toBe('prod planned 11-01-2027, too late');
    expect(linkDetail({ state: 'atRisk', stageName: 'prod', plannedDate: TODAY }, TODAY)).toMatch(
      /^prod planned .*, too late$/,
    );
    expect(
      linkDetail({ state: 'atRisk', stageName: 'prod', plannedDate: '2027-01-03' }, TODAY),
    ).toBe('prod was planned 03-01-2027');
    expect(linkDetail({ state: 'atRisk', stageName: 'prod' }, TODAY)).toBe('not ready for prod');
    expect(linkDetail({}, TODAY)).toBe('');
  });
});

/** A downstream link carries the date of the release depended on, so it is named (REQ-REL-008). */
describe('downstream links', () => {
  const on = 'checkout 3.4.0';
  const say = (link: Parameters<typeof linkDetail>[0]) => linkDetail(link, TODAY, on);

  it('say whose stage and date it is', () => {
    expect(say({ state: 'waiting', stageName: 'prod', plannedDate: '2027-01-08' })).toBe(
      'waits for checkout 3.4.0: prod planned 08-01-2027',
    );
    expect(say({ state: 'atRisk', stageName: 'prod', plannedDate: '2027-01-08' })).toBe(
      'waits for checkout 3.4.0: prod planned 08-01-2027, too late',
    );
    expect(say({ state: 'atRisk', stageName: 'prod', plannedDate: '2027-01-03' })).toBe(
      'waits for checkout 3.4.0: prod was planned 03-01-2027',
    );
    expect(say({ state: 'ready', stageName: 'prod' })).toBe('checkout 3.4.0 is ready for prod');
    expect(say({ state: 'atRisk', stageName: 'prod' })).toBe(
      'checkout 3.4.0 is not ready for prod',
    );
    expect(say({})).toBe('');
  });
});

/** REQ-REL-009: the banner of the graph names the risks. */
describe('riskSentence', () => {
  const link = (serviceName: string, state: 'atRisk' | 'ready') => ({
    serviceVersion: {
      kind: 'serviceVersion' as const,
      serviceVersionId: serviceName,
      serviceId: 's',
      serviceName,
      projectId: 'p',
      version: '1',
    },
    projectName: 'shop',
    sources: ['manual' as const],
    state,
    stageName: 'prod',
    plannedDate: '2027-01-11',
  });

  it('names each release at risk with its stage and date', () => {
    expect(riskSentence([link('a', 'atRisk'), link('b', 'ready')], TODAY)).toBe(
      'a 1 puts this release at risk: prod planned 11-01-2027, too late.',
    );
    expect(riskSentence([link('a', 'atRisk'), link('c', 'atRisk')], TODAY)).toBe(
      'These put this release at risk: a 1 (prod planned 11-01-2027, too late); c 1 (prod planned 11-01-2027, too late).',
    );
    expect(riskSentence([link('b', 'ready')], TODAY)).toBe('');
  });
});
