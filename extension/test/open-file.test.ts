import { beforeEach, describe, expect, it } from 'vitest';
import { clicked, forget, heard, openFile } from '../src/background/open-file';

const PDF = 'https://library.example/book.pdf';

describe('the PDF a tab reads with its own viewer', () => {
  beforeEach(() => {
    for (const t of [1, 2, 3]) forget(t);
    clicked(PDF, 99, -60_000);
  });

  it('is the one its scripts or frames load', () => {
    expect(heard(1, { url: PDF, contentType: 'application/pdf', type: 'xmlhttprequest', size: 88_925_767 })).toBe(true);
    expect(openFile(1, undefined, 0)).toEqual({ url: PDF, name: 'book.pdf', size: 88_925_767 });
    expect(openFile(2, undefined, 0)).toBeUndefined();
  });

  it('stays the first one, whatever else the page loads', () => {
    heard(1, { url: PDF, contentType: 'application/pdf', type: 'sub_frame' });
    expect(heard(1, { url: PDF, contentType: 'application/pdf', type: 'xmlhttprequest' })).toBe(false);
    expect(heard(1, { url: 'https://library.example/other.pdf', contentType: 'application/pdf', type: 'xmlhttprequest' })).toBe(false);
    expect(openFile(1, undefined, 0)?.url).toBe(PDF);
  });

  it('is nothing else, and not the tab itself', () => {
    expect(heard(1, { url: 'https://library.example/a.json', contentType: 'application/json', type: 'xmlhttprequest' })).toBe(false);
    expect(heard(1, { url: PDF, contentType: 'application/pdf', type: 'main_frame' })).toBe(false);
  });

  it('goes with the page', () => {
    heard(1, { url: PDF, contentType: 'application/pdf', type: 'xmlhttprequest' });
    forget(1);
    expect(openFile(1, undefined, 0)).toBeUndefined();
  });

  it('is the link just clicked when the viewer has the file already and loads nothing', () => {
    clicked(PDF, 1, 1000);
    expect(openFile(3, undefined, 2000)).toBeUndefined(); // not opened from that page
    expect(openFile(2, 1, 2000)?.url).toBe(PDF);
    expect(openFile(2, 1, 2500)?.url).toBe(PDF); // the same tab may ask again
    expect(openFile(3, 1, 2600)).toBeUndefined(); // the click was for one tab
  });

  it('forgets an old click', () => {
    clicked(PDF, 1, 1000);
    expect(openFile(2, 1, 60_000)).toBeUndefined();
  });
});
