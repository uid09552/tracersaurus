import { TestBed } from '@angular/core/testing';
import { describe, expect, it } from 'vitest';
import { TrainTimeline } from './train-timeline';

describe('dashboard sprint labels (REQ-SPR-005)', () => {
  it('renders both sprint intervals in a week that crosses a boundary', async () => {
    await TestBed.configureTestingModule({ imports: [TrainTimeline] }).compileComponents();
    const fixture = TestBed.createComponent(TrainTimeline);
    fixture.componentRef.setInput('today', new Date('2027-01-25T12:00:00Z'));
    fixture.componentRef.setInput('trains', [
      {
        id: 't',
        projectId: 'p',
        name: 'Train',
        startDate: '2027-01-01',
        endDate: '2027-03-01',
        archived: false,
        audit: {
          createdAt: '2027-01-01T00:00:00Z',
          createdBy: { kind: 'user', id: 'u', name: 'User' },
        },
      },
    ]);
    fixture.componentRef.setInput('schedule', {
      endExclusive: '2027-02-06',
      segments: [{ startDate: '2027-01-06', startNumber: 4, cycleWeeks: 3 }],
    });

    fixture.detectChanges();
    const labels = Array.from(
      fixture.nativeElement.querySelectorAll(
        '[data-testid="train-week-sprint"]',
      ) as NodeListOf<HTMLElement>,
    ).map((node) => node.textContent?.trim());
    expect(labels).toContain('Sprint 4 (25-01-2027 – 26-01-2027)');
    expect(labels).toContain('Sprint 5 (27-01-2027 – 31-01-2027)');
    fixture.destroy();
  });
});

describe('milestone stage bars (REQ-DSH-043 to 045)', () => {
  it('renders overlapping milestone bars with complete accessible dates and a text alternative', async () => {
    await TestBed.configureTestingModule({ imports: [TrainTimeline] }).compileComponents();
    const fixture = TestBed.createComponent(TrainTimeline);
    fixture.componentRef.setInput('today', new Date('2027-01-11T12:00:00Z'));
    fixture.componentRef.setInput('trains', [
      {
        id: 't',
        projectId: 'p',
        name: 'Train',
        startDate: '2027-01-01',
        endDate: '2027-02-01',
        archived: false,
        audit: {
          createdAt: '2027-01-01T00:00:00Z',
          createdBy: { kind: 'user', id: 'u', name: 'User' },
        },
      },
    ]);
    fixture.componentRef.setInput('stageNames', ['ALPHA', 'PROD']);
    fixture.componentRef.setInput('stageMilestones', {
      t: [
        { name: 'alpha/PROD start', plannedDate: '2027-01-12' },
        { name: 'PROD end', plannedDate: '2027-01-17' },
      ],
    });
    fixture.detectChanges();
    const bars = Array.from(
      fixture.nativeElement.querySelectorAll(
        '[data-testid="train-stage"]',
      ) as NodeListOf<HTMLElement>,
    );
    expect(bars).toHaveLength(2);
    expect(bars[0].getAttribute('aria-label')).toContain(
      'ALPHA: 12-01-2027 – 12-01-2027 (milestones)',
    );
    expect(bars[1].getAttribute('aria-label')).toContain(
      'PROD: 12-01-2027 – 17-01-2027 (milestones)',
    );
    expect(bars[0].style.bottom).not.toBe(bars[1].style.bottom);
    expect(
      fixture.nativeElement.querySelector('[data-testid="train-stage-table"]').textContent,
    ).toContain('PROD');
    fixture.destroy();
  });
});
