use std::cell::RefCell;

use anyhow::bail;

use super::*;

/// A made-up site: a home page with a search, 30 books and a page for each.
struct Shop {
    asked: RefCell<Vec<String>>,
    closed: &'static str,
    drawn: bool,
    form: bool,
    empty: &'static [&'static str],
    busy: bool,
    /// The addresses that are too much for it.
    tired: &'static str,
    /// Where the results lead, and how they end.
    works: (&'static str, &'static str),
    /// What stands before the search on the home page.
    more: &'static str,
    field: &'static str,
}

impl Default for Shop {
    fn default() -> Shop {
        Shop {
            asked: RefCell::default(),
            closed: "-",
            drawn: false,
            form: true,
            empty: &[],
            busy: false,
            tired: "-",
            works: ("https://oqu.kitab.example/w/", ""),
            more: "",
            field: "s",
        }
    }
}

const FORM: &str =
    "<form role=search action='https://kitab.example/'><input type=search name=s></form>";
const NEW: [&str; 6] = [
    "تارىخ كىتابى",
    "قىسقىچە تارىخ",
    "گۈللەر كىتابى",
    "شەھەر تارىخى",
    "دېڭىز شەھەر",
    "گۈللەر باغچىسى",
];

impl Shop {
    fn answer(&self, url: &Url) -> Result<(Url, Vec<u8>)> {
        self.asked.borrow_mut().push(url.to_string());
        if self.busy || url.as_str().contains(self.tired) {
            bail!(BUSY);
        }
        if url.as_str().contains(self.closed) {
            bail!(CLOSED);
        }
        let word = url
            .query_pairs()
            .find(|(k, _)| k == self.field)
            .map(|(_, v)| v.to_string());
        let rows = |word: &str| -> String {
            if self.empty.contains(&word) || self.drawn {
                return String::new();
            }
            let from = word.chars().map(|c| c as usize).sum::<usize>() * 10;
            (from..from + 10)
                .map(|n| {
                    let (at, end) = self.works;
                    let at = at.replace('*', &format!("n{n}"));
                    format!("<div class='book b-{n}'><h2><a href='{at}{n}{end}'>{word} {n}</a></h2></div>")
                })
                .collect()
        };
        let body = match (url.path(), word) {
            ("/", Some(w)) => format!(
                "<main><div class=list>{}</div></main><a href='/page/2/?s={w}'>2</a>",
                rows(&w)
            ),
            (p, _) if p.starts_with("/w/") => {
                "<main><a href='https://files.example/k/book.pdf'>PDF</a></main>".into()
            }
            _ => {
                let new: String = NEW
                    .iter()
                    .enumerate()
                    .map(|(n, t)| format!("<li><a href='/w/{n}'>{t}</a>"))
                    .collect();
                let form = FORM.replace("name=s", &format!("name={}", self.field));
                format!(
                    "{}<main><ul class=new>{new}</ul></main>{}",
                    self.more,
                    if self.form { &form } else { "" }
                )
            }
        };
        Ok((url.clone(), body.into_bytes()))
    }
}

async fn look(shop: &Shop, hint: Hint) -> Result<Learned> {
    learn(|u| std::future::ready(shop.answer(&u)), &hint).await
}

fn on(address: &str) -> Hint {
    Hint {
        address: address.into(),
        ..Hint::default()
    }
}

fn found(l: Learned) -> Lesson {
    match l {
        Learned::Found(mut all) => all.remove(0),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_site_is_learned_from_its_first_page() {
    let shop = Shop::default();
    let l = found(
        look(&shop, on("https://www.kitab.example/#top"))
            .await
            .unwrap(),
    );
    let s = &l.recipe.search[0];
    assert_eq!(s.url, "https://kitab.example/?s={query}");
    assert_eq!(l.recipe.name, "kitab.example");
    // The works are on another name of the site; both are told, neither is guessed.
    assert_eq!(l.recipe.hosts, ["kitab.example"]);
    assert!(
        l.recipe
            .may_ask(&Url::parse("https://oqu.kitab.example/w/1").unwrap())
    );
    let h = s.html.as_ref().unwrap();
    assert_eq!(h.next, "https://kitab.example/page/{page}/?s={query}");
    assert!(!h.word.is_empty());
    assert_eq!(l.examples.len(), EXAMPLES);
    assert!(l.files && s.kinds.contains_key("document") && !s.local);
    assert!(shop.asked.borrow().len() <= MOST, "{:?}", shop.asked);
    Recipe::parse(&serde_json::to_string(&l.recipe).unwrap()).unwrap();
}

#[tokio::test]
async fn the_users_own_search_comes_first() {
    let shop = Shop {
        form: false,
        ..Shop::default()
    };
    let l = found(
        look(
            &shop,
            on("https://kitab.example/page/3/?s=%D8%AA%D8%A7%D8%B1%D9%89%D8%AE"),
        )
        .await
        .unwrap(),
    );
    assert_eq!(l.recipe.search[0].url, "https://kitab.example/?s={query}");
    assert_eq!(l.recipe.search[0].html.as_ref().unwrap().word, "تارىخ");
}

#[tokio::test]
async fn a_word_that_finds_nothing_is_not_the_end() {
    let shop = Shop {
        empty: &["تارىخ"],
        ..Shop::default()
    };
    let l = found(look(&shop, on("https://kitab.example/")).await.unwrap());
    assert_ne!(l.recipe.search[0].html.as_ref().unwrap().word, "تارىخ");
    assert!(shop.asked.borrow().len() <= MOST);
}

#[tokio::test]
async fn a_closed_site_is_searched_in_the_browser_and_not_asked_again() {
    let shop = Shop {
        closed: "kitab",
        ..Shop::default()
    };
    let hint = Hint {
        searches: vec![
            "https://kitab.example/?s={query}".into(),
            "https://evil.example/?q={query}".into(),
        ],
        ..on("https://kitab.example/")
    };
    let Learned::Closed(l) = look(&shop, hint).await.unwrap() else {
        panic!()
    };
    assert!(l.recipe.search[0].browser && l.recipe.search[0].html.is_none());
    assert_eq!(l.recipe.hosts, ["kitab.example"]);
    assert_eq!(shop.asked.borrow().len(), 1);
    // Without a search there is nothing to offer.
    let e = look(&shop, on("https://kitab.example/")).await.unwrap_err();
    assert_eq!(e.to_string(), CLOSED);
    // Only the search is closed.
    let shop = Shop {
        closed: "?s=",
        ..Shop::default()
    };
    assert!(matches!(
        look(&shop, on("https://kitab.example/")).await.unwrap(),
        Learned::Closed(_)
    ));
    assert_eq!(shop.asked.borrow().len(), 2);
}

#[tokio::test]
async fn a_busy_site_is_left_alone() {
    let shop = Shop {
        busy: true,
        ..Shop::default()
    };
    assert_eq!(
        look(&shop, on("https://kitab.example/"))
            .await
            .unwrap_err()
            .to_string(),
        BUSY
    );
    assert_eq!(shop.asked.borrow().len(), 1);
}

#[tokio::test]
async fn without_a_search_the_page_alone_is_only_taken_when_asked_for() {
    let shop = Shop {
        form: false,
        ..Shop::default()
    };
    assert!(matches!(
        look(&shop, on("https://kitab.example/")).await.unwrap(),
        Learned::NoSearch
    ));
    let l = found(
        look(
            &shop,
            Hint {
                page_only: true,
                ..on("https://kitab.example/")
            },
        )
        .await
        .unwrap(),
    );
    let s = &l.recipe.search[0];
    assert!(s.local && s.url == "https://kitab.example/", "{s:?}");
    assert_eq!(l.examples[0], NEW[0]);
}

#[tokio::test]
async fn a_clicked_title_teaches_the_list() {
    let shop = Shop::default();
    let word = "تارىخ";
    let n = word.chars().map(|c| c as usize).sum::<usize>() * 10 + 3;
    let hint = |link: String| Hint {
        link: Some(link),
        ..on("https://kitab.example/?s=%D8%AA%D8%A7%D8%B1%D9%89%D8%AE")
    };
    let l = found(
        look(&shop, hint(format!("https://oqu.kitab.example/w/{n}")))
            .await
            .unwrap(),
    );
    assert_eq!(l.recipe.search[0].url, "https://kitab.example/?s={query}");
    assert_eq!(l.examples[0], format!("{word} {}", n - 3));
    // The browser shows it, the page as ADM gets it doesn't.
    let shop = Shop {
        drawn: true,
        ..Shop::default()
    };
    let l = look(&shop, hint("https://kitab.example/w/9".into()))
        .await
        .unwrap();
    assert!(matches!(l, Learned::Drawn(l) if l.recipe.search[0].browser));
}

#[tokio::test]
async fn a_search_without_a_list_says_where_to_click() {
    let shop = Shop {
        drawn: true,
        ..Shop::default()
    };
    let Learned::NoList { at } = look(&shop, on("https://kitab.example/")).await.unwrap() else {
        panic!()
    };
    assert!(at.starts_with("https://kitab.example/?s="), "{at}");
    assert!(shop.asked.borrow().len() <= MOST);
}

#[tokio::test]
async fn a_search_whose_field_has_an_odd_name_can_be_taught() {
    let shop = Shop {
        field: "izde",
        ..Shop::default()
    };
    let word = "گۈل";
    let n = word.chars().map(|c| c as usize).sum::<usize>() * 10 + 3;
    let hint = Hint {
        link: Some(format!("https://oqu.kitab.example/w/{n}")),
        searches: vec!["https://kitab.example/?izde={query}".into()],
        ..on("https://www.kitab.example/?izde=%DA%AF%DB%88%D9%84")
    };
    let l = found(look(&shop, hint).await.unwrap());
    let s = &l.recipe.search[0];
    assert!(
        !s.local && s.url == "https://kitab.example/?izde={query}",
        "{s:?}"
    );
    assert_eq!(s.html.as_ref().unwrap().word, word);
}

#[tokio::test]
async fn only_results_that_can_be_opened_are_shown() {
    // Every result on a site of its own: none of them could be asked later.
    let shop = Shop {
        works: ("https://*.example/w/", ""),
        ..Shop::default()
    };
    let hint = |link: String| Hint {
        link: Some(link),
        ..on("https://kitab.example/?s=abc")
    };
    let l = look(&shop, hint("https://n2943.example/w/2943".into())).await;
    assert!(matches!(l.unwrap(), Learned::NoList { .. }));
    // All on one other site: that one is the source's as well.
    let shop = Shop {
        works: ("https://books.example/w/", ""),
        ..Shop::default()
    };
    let l = found(
        look(&shop, hint("https://books.example/w/2943".into()))
            .await
            .unwrap(),
    );
    assert_eq!(l.recipe.hosts, ["kitab.example", "books.example"]);
    assert_eq!(l.examples.len(), EXAMPLES);
}

#[tokio::test]
async fn results_that_are_files_are_not_fetched() {
    let shop = Shop {
        works: ("https://oqu.kitab.example/w/", ".mp3"),
        ..Shop::default()
    };
    let l = found(look(&shop, on("https://kitab.example/")).await.unwrap());
    assert!(l.files && l.recipe.search[0].kinds.contains_key("audio"));
    assert!(!shop.asked.borrow().iter().any(|u| u.ends_with(".mp3")));
}

#[tokio::test]
async fn the_second_search_of_a_page_gets_its_turn() {
    let shop = Shop {
        more: "<form role=search action='https://kitab.example/filter'><input type=search name=q></form>",
        ..Shop::default()
    };
    let l = found(look(&shop, on("https://kitab.example/")).await.unwrap());
    assert_eq!(l.recipe.search[0].url, "https://kitab.example/?s={query}");
    assert!(shop.asked.borrow().len() <= MOST, "{:?}", shop.asked);
}

#[tokio::test]
async fn a_site_that_has_had_enough_is_asked_no_more() {
    let shop = Shop {
        tired: "/w/",
        ..Shop::default()
    };
    // What it found so far is still worth offering.
    let l = found(look(&shop, on("https://kitab.example/")).await.unwrap());
    assert!(!l.files);
    let works = shop
        .asked
        .borrow()
        .iter()
        .filter(|u| u.contains("/w/"))
        .count();
    assert_eq!(works, 1);
}

#[tokio::test]
async fn the_home_network_is_never_asked() {
    let shop = Shop::default();
    for a in [
        "http://192.168.1.1/",
        "https://nas.local/?s=x",
        "https://localhost/",
    ] {
        assert_eq!(
            look(&shop, on(a)).await.unwrap_err().to_string(),
            HOME,
            "{a}"
        );
    }
    assert!(look(&shop, on("file:///etc/hosts")).await.is_err());
    assert!(shop.asked.borrow().is_empty());
}
