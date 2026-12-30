import { describe, expect, it } from 'vitest';
import { shownFile } from '../src/shared/shown-file';

describe('a file the browser shows instead of saving', () => {
  it('is a PDF opened in the tab', () => {
    expect(shownFile('application/pdf', 'https://library.example/kitab/y/100-Keselge-1000-Retsip.pdf')).toEqual({
      url: 'https://library.example/kitab/y/100-Keselge-1000-Retsip.pdf',
      name: '100-Keselge-1000-Retsip.pdf',
    });
  });

  it('goes by what the server sent, not by the address', () => {
    expect(shownFile('application/pdf', 'https://example.org/get.php?id=7')?.url).toBe('https://example.org/get.php?id=7');
    expect(shownFile('text/html', 'https://example.org/viewer/book.pdf')).toBeUndefined();
  });

  it('leaves the place in the file out of the address', () => {
    expect(shownFile('application/pdf', 'https://example.org/a.pdf?v=2#page=3')?.url).toBe('https://example.org/a.pdf?v=2');
  });

  it('reads names in other scripts, and has one when the address has none', () => {
    expect(shownFile('application/pdf', 'https://example.org/%D9%83%D9%89%D8%AA%D8%A7%D8%A8.pdf')?.name).toBe('كىتاب.pdf');
    expect(shownFile('application/pdf', 'https://example.org/')?.name).toBe('example.org');
  });

  it('is nothing the app could not fetch itself', () => {
    expect(shownFile('application/pdf', 'blob:https://example.org/1b2c')).toBeUndefined();
    expect(shownFile('application/pdf', 'file:///Users/me/a.pdf')).toBeUndefined();
  });
});
