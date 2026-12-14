import { describe, expect, it } from 'vitest';
import { checkMilestone, checkTrain, milestoneState, windowText } from './trains.logic';

describe('checkTrain', () => {
  const ok = { name: 'Spring', startDate: '2027-02-01', endDate: '2027-03-31', description: '' };

  it('accepts a complete train', () => {
    expect(checkTrain(ok)).toEqual({});
  });

  it('needs a trimmed name of 1 to 120 characters', () => {
    expect(checkTrain({ ...ok, name: '' })['name']).toBe('Enter a name.');
    expect(checkTrain({ ...ok, name: ' Spring' })['name']).toBe(
      'The name must not start or end with a space.',
    );
    expect(checkTrain({ ...ok, name: 'x'.repeat(121) })['name']).toBe(
      'The name must be at most 120 characters.',
    );
  });

  it('needs both dates, and the end not before the start', () => {
    expect(checkTrain({ ...ok, startDate: '' })['startDate']).toBe('Pick a start date.');
    expect(checkTrain({ ...ok, endDate: '' })['endDate']).toBe('Pick an end date.');
    expect(checkTrain({ ...ok, endDate: '2027-01-31' })['endDate']).toBe(
      'The end date is before the start date.',
    );
    expect(checkTrain({ ...ok, endDate: ok.startDate })).toEqual({});
  });

  it('limits the description to 2000 characters', () => {
    expect(checkTrain({ ...ok, description: 'x'.repeat(2001) })['description']).toBe(
      'The description must be at most 2000 characters.',
    );
  });
});

describe('checkMilestone', () => {
  const ok = { name: 'Code freeze', kind: 'code-freeze', plannedDate: '2027-03-01' };

  it('accepts a complete milestone', () => {
    expect(checkMilestone(ok)).toEqual({});
  });

  it('needs a name and a date, and limits the kind to 40 characters', () => {
    expect(checkMilestone({ ...ok, name: ' ' })['name']).toBe('Enter a name.');
    expect(checkMilestone({ ...ok, plannedDate: '' })['plannedDate']).toBe('Pick a date.');
    expect(checkMilestone({ ...ok, kind: 'k'.repeat(41) })['kind']).toBe(
      'The label must be at most 40 characters.',
    );
  });
});

describe('milestoneState', () => {
  it('names open, late and reached milestones', () => {
    expect(milestoneState({ state: 'open', late: false })).toBe('Open');
    expect(milestoneState({ state: 'open', late: true })).toBe('Late');
    expect(milestoneState({ state: 'reached', late: false })).toBe('Reached');
    expect(milestoneState({ state: 'reached', late: true })).toBe('Reached late');
  });
});

describe('windowText', () => {
  it('shows the dates of a train', () => {
    expect(windowText({ startDate: '2027-02-01', endDate: '2027-03-31' })).toBe(
      '2027-02-01 to 2027-03-31',
    );
  });
});
