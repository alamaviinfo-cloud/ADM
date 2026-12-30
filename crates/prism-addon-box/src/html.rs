//! Web pages for add-ons: they are kept here, and the code holds numbers for their elements.

use anyhow::{Result, anyhow, ensure};
use ego_tree::NodeId;
use scraper::{ElementRef, Html, Selector};

const MAX_PAGE: usize = 4 * 1024 * 1024;
/// Of all pages in one call.
const MAX_PAGES: usize = 16 * 1024 * 1024;
/// Elements take far more room than their letters; they are counted before they are made.
const MAX_TAGS: usize = 500_000;
const MAX_DEPTH: usize = 1000;
/// Numbers given out in one call.
const MAX_FOUND: usize = 1_000_000;

/// The pages read in one call.
#[derive(Default)]
pub struct Pages {
    pages: Vec<Html>,
    found: Vec<(usize, NodeId)>,
    letters: usize,
    tags: usize,
}

impl Pages {
    /// Reads a page; the number stands for its root.
    pub fn read(&mut self, html: &str) -> Result<u32> {
        ensure!(html.len() <= MAX_PAGE, "adm.html: a page of 4 MB at most");
        ensure!(
            depth(html) <= MAX_DEPTH,
            "adm.html: the page is nested too deep"
        );
        self.letters += html.len();
        self.tags += html.bytes().filter(|b| *b == b'<').count();
        ensure!(
            self.letters <= MAX_PAGES && self.tags <= MAX_TAGS,
            "adm.html: too much for one call"
        );
        let page = Html::parse_document(html);
        let root = page.root_element().id();
        self.pages.push(page);
        self.number(self.pages.len() - 1, root)
    }

    fn number(&mut self, page: usize, node: NodeId) -> Result<u32> {
        ensure!(
            self.found.len() < MAX_FOUND,
            "too many elements for one call"
        );
        self.found.push((page, node));
        Ok(self.found.len() as u32 - 1)
    }

    fn element(&self, id: u32) -> Result<(usize, ElementRef<'_>)> {
        self.found
            .get(id as usize)
            .and_then(|(page, node)| {
                let node = self.pages[*page].tree.get(*node)?;
                Some((*page, ElementRef::wrap(node)?))
            })
            .ok_or_else(|| anyhow!("this element belongs to an earlier call"))
    }

    pub fn find(&mut self, id: u32, selector: &str, most: usize) -> Result<Vec<u32>> {
        let s = Selector::parse(selector).map_err(|_| anyhow!("not a selector: {selector}"))?;
        let (page, element) = self.element(id)?;
        let most = most.min(MAX_FOUND);
        let nodes: Vec<NodeId> = element.select(&s).take(most).map(|e| e.id()).collect();
        nodes.into_iter().map(|n| self.number(page, n)).collect()
    }

    /// The text of an element, with single spaces.
    pub fn text(&self, id: u32) -> Result<String> {
        let whole: String = self.element(id)?.1.text().collect();
        Ok(whole.split_whitespace().collect::<Vec<_>>().join(" "))
    }

    pub fn attr(&self, id: u32, name: &str) -> Result<Option<String>> {
        Ok(self.element(id)?.1.attr(name).map(str::to_string))
    }
}

/// How deep the elements of a page lie in one another, more or less: those that need no end
/// aren't counted.
fn depth(html: &str) -> usize {
    const ENDLESS: [&str; 34] = [
        "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param",
        "source", "track", "wbr", "p", "li", "dt", "dd", "tr", "td", "th", "thead", "tbody",
        "tfoot", "colgroup", "caption", "option", "optgroup", "rt", "rp", "html", "head", "body",
        "path",
    ];
    let (mut now, mut most) = (0usize, 0);
    // In a script "i<n" is no element.
    let mut code: Option<&str> = None;
    for tag in html.split('<').skip(1) {
        let is = |name: &str| {
            let start = tag.get(..name.len());
            start.is_some_and(|s| s.eq_ignore_ascii_case(name))
        };
        if let Some(end) = code {
            if is(end) {
                code = None;
            }
            continue;
        }
        code = [("script", "/script"), ("style", "/style")]
            .iter()
            .find(|(start, _)| is(start))
            .map(|(_, end)| *end);
        if code.is_some() {
            continue;
        }
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
            .take(20)
            .collect::<String>()
            .to_ascii_lowercase();
        if name.is_empty() || ENDLESS.contains(&name.as_str()) {
            continue;
        }
        if tag.starts_with('/') {
            now = now.saturating_sub(1);
        } else if !tag.split('>').next().is_some_and(|t| t.ends_with('/')) {
            now += 1;
            most = most.max(now);
        }
    }
    most
}
