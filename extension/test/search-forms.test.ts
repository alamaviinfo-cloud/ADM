import { describe, expect, it } from 'vitest';
import { type FormInfo, searchAddresses } from '../src/shared/search-forms';

const form = (f: Partial<FormInfo>): FormInfo => ({ method: '', action: 'https://kitab.example/', says: '', fields: [{ type: 'text', name: 's', value: '' }], ...f });

describe("a page's search forms", () => {
  it('become addresses with a gap for the words', () => {
    expect(searchAddresses([form({})])).toEqual(['https://kitab.example/?s={query}']);
    expect(searchAddresses([form({ method: 'GET', action: 'https://kitab.example/find?old=1' })])).toEqual(['https://kitab.example/find?s={query}']);
    expect(searchAddresses([form({ fields: [{ type: 'search', name: 'سۆز', value: '' }] })])).toEqual(['https://kitab.example/?%D8%B3%DB%86%D8%B2={query}']);
  });

  it('come with the likeliest first', () => {
    const plain = form({ action: 'https://kitab.example/a' });
    const search = form({ action: 'https://kitab.example/b', says: 'search form' });
    expect(searchAddresses([plain, search])[0]).toBe('https://kitab.example/b?s={query}');
  });

  it('keep the fixed fields, but nothing made for this visitor', () => {
    const fields = [
      { type: 'hidden', name: 'type', value: 'book' },
      { type: 'hidden', name: 'csrf_token', value: 'abc' },
      { type: 'hidden', name: 'x', value: 'a'.repeat(40) },
      { type: 'text', name: 'q', value: '' },
    ];
    expect(searchAddresses([form({ fields })])).toEqual(['https://kitab.example/?type=book&q={query}']);
  });

  it('are only those that ask by address and look like a search', () => {
    expect(searchAddresses([form({ method: 'post' })])).toEqual([]);
    expect(searchAddresses([form({ fields: [{ type: 'text', name: 'address', value: '' }] })])).toEqual([]);
    expect(searchAddresses([form({ fields: [{ type: 'text', name: 'q', value: '' }, { type: 'password', name: 'p', value: '' }] })])).toEqual([]);
    expect(searchAddresses([form({ action: 'javascript:void(0)' }), form({ fields: [] })])).toEqual([]);
  });
});
