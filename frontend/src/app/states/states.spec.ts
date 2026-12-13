import { TestBed } from '@angular/core/testing';
import { provideIx } from '../shell/ix';
import { EmptyState } from './empty-state';
import { ErrorState } from './error-state';

describe('states', () => {
  beforeEach(() => TestBed.configureTestingModule({ providers: [provideIx()] }));

  it('the empty state names what is missing', () => {
    const f = TestBed.createComponent(EmptyState);
    f.componentRef.setInput('headline', 'No projects yet');
    f.detectChanges();
    const el = f.nativeElement.querySelector('ix-empty-state');
    expect(el.headerText ?? el.header).toBe('No projects yet');
  });

  it('the error state shows the title and the traceId', () => {
    const f = TestBed.createComponent(ErrorState);
    f.componentRef.setInput('title', 'Unauthorized');
    f.componentRef.setInput('traceId', 'abc');
    f.detectChanges();
    const el = f.nativeElement as HTMLElement;
    expect(el.textContent).toContain('Unauthorized');
    expect(el.querySelector('[data-testid="error-trace-id"]')?.textContent).toContain('abc');
  });

  it('the error state works without a traceId', () => {
    const f = TestBed.createComponent(ErrorState);
    f.componentRef.setInput('title', 'Request failed');
    f.detectChanges();
    expect(
      (f.nativeElement as HTMLElement).querySelector('[data-testid="error-trace-id"]'),
    ).toBeNull();
  });
});
