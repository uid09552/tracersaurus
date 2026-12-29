import { TestBed } from '@angular/core/testing';
import { TagList } from './tag-list';

describe('TagList (REQ-REL-007)', () => {
  function render(tags: Record<string, string>): HTMLElement {
    const fixture = TestBed.createComponent(TagList);
    fixture.componentRef.setInput('tags', tags);
    fixture.detectChanges();
    return fixture.nativeElement;
  }

  it('shows an address as a link that opens in a new tab, anything else as text', () => {
    const el = render({ docs: 'https://wiki.example/r', evil: 'javascript:alert(1)' });
    const links = el.querySelectorAll('a');
    expect(links.length).toBe(1);
    expect(links[0].textContent?.trim()).toBe('docs · wiki.example');
    expect(links[0].getAttribute('href')).toBe('https://wiki.example/r');
    expect(links[0].getAttribute('target')).toBe('_blank');
    expect(links[0].getAttribute('rel')).toBe('noopener noreferrer');
    expect(el.textContent).toContain('evil: javascript:alert(1)');
  });

  it('never reads a value as markup', () => {
    const el = render({ note: '<img src=x onerror=alert(1)>' });
    expect(el.querySelector('img')).toBeNull();
    expect(el.textContent).toContain('<img src=x onerror=alert(1)>');
  });
});
