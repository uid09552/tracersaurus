import { TestBed } from '@angular/core/testing';
import { describe, expect, it } from 'vitest';
import type { SprintLoad } from '../../api/sprint-schedules';
import { TrainStrip } from './train-strip';

describe('train strip sprint labels (REQ-SPR-006)', () => {
  it('uses each train’s project and leaves out-of-horizon dates unlabeled', async () => {
    await TestBed.configureTestingModule({ imports: [TrainStrip] }).compileComponents();
    const fixture = TestBed.createComponent(TrainStrip);
    fixture.componentRef.setInput('today', '2027-01-01');
    fixture.componentRef.setInput('trains', [
      {
        id: 'a',
        projectId: 'p1',
        name: 'First',
        startDate: '2027-01-06',
        endDate: '2027-02-06',
        milestones: [],
      },
      {
        id: 'b',
        projectId: 'p2',
        name: 'Second',
        startDate: '2027-01-06',
        endDate: '2027-01-20',
        milestones: [],
      },
    ]);
    const states = new Map<string, SprintLoad>([
      [
        'p1',
        {
          status: 'ready',
          schedule: {
            endExclusive: '2027-02-06',
            segments: [{ startDate: '2027-01-06', startNumber: 4, cycleWeeks: 3 }],
          },
        },
      ],
      [
        'p2',
        {
          status: 'ready',
          schedule: {
            endExclusive: '2027-02-06',
            segments: [{ startDate: '2027-01-06', startNumber: 10, cycleWeeks: 1 }],
          },
        },
      ],
    ]);
    fixture.componentRef.setInput('schedules', states);
    fixture.detectChanges();
    const cards = fixture.nativeElement.querySelectorAll(
      '[data-testid="train-card"]',
    ) as NodeListOf<HTMLElement>;
    expect(cards[0].textContent).toContain('Sprint 4');
    expect(cards[0].querySelectorAll('.sprint')).toHaveLength(1);
    expect(cards[1].textContent).toContain('Sprint 10');
    expect(cards[1].textContent).toContain('Sprint 12');
    fixture.destroy();
  });
});
