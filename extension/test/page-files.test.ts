import { describe, expect, it } from 'vitest';
import { deeper, fileOf, offers, sameSite, savedName, subject, works, worksBehind } from '../src/shared/page-files';
import type { PageLink, PageLinks } from '../src/shared/read-links';

const O = 'https://site.example';
const link = (url: string, text = '', over: Partial<PageLink> = {}): PageLink => ({ url: new URL(url, O).href, text, ...over });
const page = (links: PageLink[], over: Partial<PageLinks> = {}): PageLinks => ({ url: `${O}/here`, title: 'The page', links, data: [], ...over });
const names = (l: PageLink) => fileOf(l)?.name;

describe('a link to a file', () => {
  it('is known by its ending, in any script', () => {
    expect(fileOf(link('/a/100-Keselge.pdf'))).toMatchObject({ name: '100-Keselge.pdf', ext: 'PDF', group: 'book' });
    expect(names(link('/%D9%83%D9%89%D8%AA%D8%A7%D8%A8.epub'))).toBe('كىتاب.epub');
    expect(fileOf(link('/tables/v1.2.xlsx?dl=1'))).toMatchObject({ ext: 'XLSX', group: 'file' });
    expect(names(link('/books/jane.kepub.epub'))).toBe('jane.epub');
  });
  it('is known on sites that name files their own way', () => {
    expect(fileOf(link('/ebooks/1342.epub3.images', 'EPUB3'))).toMatchObject({ name: '1342.epub', ext: 'EPUB' });
    expect(names(link('/ebooks/1342.kf8.images'))).toBe('1342.azw3');
    expect(names(link('/pdf/1706.03762', 'View PDF'))).toBe('1706.03762.pdf');
    expect(names(link('/get.php?id=3&file=Atlas.djvu'))).toBe('Atlas.djvu');
    expect(names(link('/d/77', 'Book', { type: 'application/epub+zip' }))).toBe('77.epub');
  });
  it('is not a page about the file, a viewer or a way to share it', () => {
    expect(names(link('https://en.wikipedia.org/wiki/File:Map.pdf'))).toBeUndefined();
    expect(names(link('/ebooks/send/dropbox/1342.epub.images'))).toBeUndefined();
    expect(names(link('/viewer.html?file=a.pdf'))).toBeUndefined();
    expect(names(link('/about.html'))).toBeUndefined();
    expect(names(link('/pdf/tools', 'Tools'))).toBeUndefined();
  });
  it("is GitHub's file, not its page", () => {
    expect(fileOf(link('https://github.com/o/r/blob/main/doc/a.pdf'))?.url).toBe('https://github.com/o/r/raw/main/doc/a.pdf');
  });
});

describe("the page's books", () => {
  it('puts the formats of one book together', () => {
    const w = works(page([link('/1342.epub3.images', 'EPUB3'), link('/1342.kf8.images', 'Kindle'), link('/1342.epub3.images', 'again')], { title: 'Pride and Prejudice' }));
    expect(w).toHaveLength(1);
    expect(w[0]).toMatchObject({ title: 'Pride and Prejudice', group: 'book' });
    expect(w[0]!.files.map((f) => f.ext)).toEqual(['EPUB', 'AZW3']);
  });
  it('names each by its own link, not by a word all links share', () => {
    const w = works(page([link('/a_b.pdf', 'Download'), link('/c.pdf', 'Download'), link('/c.pdf', 'Grammar of Uyghur'), link('/d.pdf', 'كىتابنى ساقلاش'), link('/e.pdf', 'كىتابنى ساقلاش')]));
    expect(w.map((x) => x.title)).toEqual(['a b', 'Grammar of Uyghur', 'd', 'e']);
  });
  it('names a link that only says "pdf" by the entry it stands in', () => {
    expect(works(page([link('/pdf/2612.1', 'pdf', { near: 'StrideKV' }), link('/pdf/2612.2', 'pdf', { near: 'Another' })])).map((x) => x.title)).toEqual(['StrideKV', 'Another']);
  });
  it('lists the book the page is about once, with every format', () => {
    const w = offers(page([link('/a_bw.pdf', 'pdf'), link('/a.epub', 'epub'), link('/a.pdf', 'pdf'), link('/notes.docx', 'Notes')], { title: 'Origin', image: `${O}/c.jpg` }));
    expect(w.map((x) => [x.title, x.files.length])).toEqual([['Origin', 3], ['Notes', 1]]);
    expect(w[0]!.files.map((f) => f.name)).toEqual(['a.epub', 'a.pdf', 'a_bw.pdf']);
    expect(w[0]!.thumb).toBe(`${O}/c.jpg`);
  });
  it('saves a file called by a number under its title', () => {
    expect(savedName(fileOf(link('/1342.epub'))!, 'Pride: and / Prejudice')).toBe('Pride and Prejudice.epub');
    expect(savedName(fileOf(link('/100-Keselge.pdf'))!, 'x')).toBe('100-Keselge.pdf');
    expect(savedName(fileOf(link('/12.pdf'))!, '')).toBe('12.pdf');
  });
  it('lists other files one by one', () => {
    const w = works(page([link('/w1.docx', 'Week 1'), link('/w1.zip', 'Week 1 code')]));
    expect(w.map((x) => [x.title, x.group])).toEqual([['Week 1', 'file'], ['Week 1 code', 'file']]);
  });
});

describe('the book a page is about', () => {
  it('is the one it declares', () => {
    const data = [JSON.stringify({ '@graph': [{ '@type': 'Book', name: 'x', workExample: { '@type': 'Book', encoding: { '@type': 'MediaObject', contentUrl: `${O}/k/100.pdf`, encodingFormat: 'application/pdf' } } }] })];
    expect(subject(page([link('/k/100.pdf'), link('/other.pdf')], { data }))?.files.map((f) => f.name)).toEqual(['100.pdf']);
    expect(subject(page([], { pdf: `${O}/pdf/1706.03762`, title: 'Attention' }))).toMatchObject({ title: 'Attention', paper: true, files: [{ name: '1706.03762.pdf' }] });
    expect(subject(page([link('/a.epub'), link('/a_advanced.epub'), link('/a.azw3')], { book: true }))?.files).toHaveLength(3);
  });
  it('is the only one it offers', () => {
    expect(subject(page([link('/b.pdf', '', { thumb: `${O}/button.png` })]))?.files).toHaveLength(1);
    expect(subject(page([link('/b.pdf', 'pdf'), link('/b_bw.pdf', 'pdf'), link('/b.epub', 'epub')]))?.files).toHaveLength(3);
  });
  it('is none when files are only mentioned, or there are several', () => {
    expect(subject(page([link('/report.pdf', 'the report')]))).toBeUndefined();
    expect(subject(page([link('/privacy.pdf', '', { side: true, thumb: `${O}/i.png` })]))).toBeUndefined();
    expect(subject(page([link('/a.epub'), link('/b.epub')]))).toBeUndefined();
    expect(subject(page([]))).toBeUndefined();
  });
  it('is none on a page whose data is broken', () => {
    expect(subject(page([], { data: ['{nope'] }))).toBeUndefined();
  });
});

describe('the pages behind the links', () => {
  it('are of the same site, once each, without its menus and accounts', () => {
    const d = deeper(
      page([
        link('/book-1/', '', { thumb: `${O}/1.jpg` }),
        link('/book-1/', 'Book one'),
        link('/category/x/', 'X'),
        link('/book-2/', 'Two', { side: true }),
        link('/logout?x=1', 'Bye'),
        link('/a.pdf', 'A file'),
        link('https://elsewhere.example/b/', 'Other'),
        link('/here?page=2', 'Next'),
        link('https://kitap.site.example/book-3', 'Three'),
      ]),
    );
    expect(d).toEqual([
      { url: `${O}/book-1/`, title: 'Book one', thumb: `${O}/1.jpg` },
      { url: 'https://kitap.site.example/book-3', title: 'Three' },
    ]);
  });
  it('stop at a number', () => {
    expect(deeper(page(Array.from({ length: 200 }, (_, i) => link(`/b${i}/`, `B${i}`))))).toHaveLength(60);
  });
  it('know a site from a country ending', () => {
    expect(sameSite('https://a.co.uk/', 'https://b.co.uk/')).toBe(false);
    expect(sameSite('https://books.example.org/', 'https://library.example.org/')).toBe(true);
  });
  it('give their book the title and cover of the link', () => {
    const [w] = worksBehind({ url: `${O}/book-1/`, title: 'Book one', thumb: `${O}/1.jpg` }, page([link('/f/1.pdf', '', { thumb: `${O}/dl.png` })], { url: `${O}/book-1/` }));
    expect(w).toMatchObject({ title: 'Book one', thumb: `${O}/1.jpg`, from: `${O}/book-1/` });
  });
});
