use super::*;

const TITLES: [&str; 12] = [
    "ئۇيغۇر تارىخى",
    "تارىختىن بايانلار",
    "قەدىمكى دۆلەتلەر",
    "شەھەر ۋە بازار",
    "يول خاتىرىسى",
    "باغدىكى گۈللەر",
    "كىچىك شاھزادە",
    "دېڭىز ساياھىتى",
    "تاغ ھېكايىلىرى",
    "قىش كېچىسى",
    "بۇلاق سۈيى",
    "ئاسمان ۋە زېمىن",
];
const AUTHORS: [&str; 3] = ["ئا. قادىر", "م. ساۋۇت", "ز. نىياز"];

fn at(word: &str) -> Url {
    let mut u = Url::parse("https://kitab.example/").unwrap();
    u.query_pairs_mut().append_pair("s", word);
    u
}

/// A whole page around `rows`: a menu, a side column that is the same everywhere, and pages.
fn page(word: &str, rows: &str) -> String {
    let side: String = (0..15)
        .map(|n| format!("<li><h3><a href='/new-{n}/'>يېڭى كىتابلار توپلىمى {n}</a></h3></li>"))
        .collect();
    format!(
        "<!doctype html><html lang=ug dir=rtl><head><meta charset=utf-8></head><body class='home'>
        <header><nav><ul><li><a href=/a>باش بەت</a><li><a href=/b>كىتابلار</a><li><a href=/c>ئالاقە</a></ul></nav></header>
        <main>{rows}<div class=pages><a href='/page/2/?s={word}'>2</a><a href='/page/3/?s={word}'>3</a><a href='/page/4/?s={word}'>4</a></div></main>
        <div class=column><ul class=latest>{side}</ul></div>
        <footer><a href=/f1>بىر</a><a href=/f2>ئىككى</a><a href=/f3>ئۈچ</a></footer></body></html>"
    )
}

type Shape = fn(usize, &str, &str) -> String;

fn cards(n: usize, title: &str, by: &str) -> String {
    // Every card has classes of its own, as blogs write them.
    format!(
        "<article class='card post-{n}421 category-{n}'><a href='/w{n}/'><img data-src='/c{n}.jpg' src='data:,'></a>
        <h2 class=entry-title><a href='/w{n}/'>{title}</a></h2><a class=author href='/by/{}'>{by}</a>
        <p>بۇ كىتاب ھەققىدە قىسقىچە چۈشەنچە، ئوقۇرمەنلەر ئۈچۈن يېزىلغان بىر نەچچە جۈملە {n}.</p></article>",
        n % 3
    )
}
fn plain_list(n: usize, title: &str, by: &str) -> String {
    format!("<li><a href='w{n}.html'>{title}</a> — {by}</li>")
}
fn table(n: usize, title: &str, by: &str) -> String {
    format!(
        "<tr><td>{n}</td><td><a href='/book?id={n}'>{title}</a></td><td><a href='/by?id={}'>{by}</a></td></tr>",
        n % 3
    )
}
fn author_first(n: usize, title: &str, by: &str) -> String {
    format!(
        "<div class=item><div><a href='/w/{n}'><img src='/c/{n}.png'></a></div><p><a href='/by/{}'>{by}</a></p><p><a href='/w/{n}'>{title}</a></p></div>",
        n % 3
    )
}
fn no_classes(n: usize, title: &str, by: &str) -> String {
    format!("<div><div><h3><a href='/w{n}'>{title}</a></h3><span>{by}</span></div></div>")
}

const SHAPES: [(&str, Shape, &str, &str); 5] = [
    ("cards", cards, "<div class='grid x-3'>", "</div>"),
    ("plain list", plain_list, "<ul>", "</ul>"),
    ("table", table, "<table>", "</table>"),
    ("author first", author_first, "<div id=results>", "</div>"),
    ("no classes", no_classes, "<div><div>", "</div></div>"),
];

fn results(shape: usize, word: &str, from: usize, many: usize) -> String {
    let (_, f, open, close) = SHAPES[shape];
    let rows: String = (from..from + many)
        .map(|n| f(n, &format!("{} {n}", TITLES[n % 12]), AUTHORS[n % 3]))
        .collect();
    page(word, &format!("{open}{rows}{close}"))
}

fn titles(v: &Value) -> Vec<&str> {
    let all = v["entries"].as_array().unwrap();
    all.iter().map(|e| e["title"].as_str().unwrap()).collect()
}

#[test]
fn the_results_are_found_in_every_shape() {
    for (i, (name, ..)) in SHAPES.iter().enumerate() {
        let (ua, ub) = (at("تارىخ"), at("كىتاب"));
        let (a, b) = (results(i, "تارىخ", 0, 12), results(i, "كىتاب", 20, 10));
        let found = learn(
            Searched {
                html: &a,
                url: &ua,
                word: "تارىخ",
            },
            Searched {
                html: &b,
                url: &ub,
                word: "كىتاب",
            },
        );
        let rule = found.first().unwrap_or_else(|| panic!("{name}: nothing"));
        check(rule).unwrap();
        let (x, y) = (read(&a, &ua, rule), read(&b, &ub, rule));
        assert_eq!(titles(&x).len(), 12, "{name}: {rule:?}");
        assert_eq!(titles(&y).len(), 10, "{name}: {rule:?}");
        assert_eq!(titles(&x)[1], "تارىختىن بايانلار 1", "{name}: {rule:?}");
        let link = x["entries"][1]["link"].as_str().unwrap();
        assert!(
            link.starts_with("https://kitab.example/") && link.contains('1'),
            "{name}: {link}"
        );
        assert!(!link.contains("by"), "{name}: {link}");
    }
}

#[test]
fn a_card_has_its_picture_author_and_note() {
    let (ua, ub) = (at("a"), at("b"));
    let (a, b) = (results(0, "a", 0, 12), results(0, "b", 20, 10));
    let rule = &learn(
        Searched {
            html: &a,
            url: &ua,
            word: "a",
        },
        Searched {
            html: &b,
            url: &ub,
            word: "b",
        },
    )[0];
    let e = &read(&a, &ua, rule)["entries"][2];
    assert_eq!(e["thumb"], "https://kitab.example/c2.jpg");
    assert_eq!(e["by"], AUTHORS[2]);
    assert!(e["note"].as_str().unwrap().starts_with("بۇ كىتاب"));
}

#[test]
fn letters_stay_as_the_site_wrote_them() {
    let u = at("x");
    let rule = Html {
        list: "li".into(),
        title: "a".into(),
        link: "a".into(),
        ..Html::default()
    };
    let html = "<li><a href=/1>ئۇيغۇر &amp; ئۆي</a></li>";
    assert_eq!(titles(&read(html, &u, &rule)), ["ئۇيغۇر & ئۆي"]);
}

#[test]
fn what_is_the_same_for_every_word_is_no_result() {
    // The site found nothing for either word; its side column is all there is.
    let (ua, ub) = (at("a"), at("b"));
    let (a, b) = (
        page("a", "<p>ھېچنېمە تېپىلمىدى</p>"),
        page("b", "<p>ھېچنېمە تېپىلمىدى</p>"),
    );
    assert_eq!(
        learn(
            Searched {
                html: &a,
                url: &ua,
                word: "a"
            },
            Searched {
                html: &b,
                url: &ub,
                word: "b"
            }
        ),
        []
    );
    // A login instead of results.
    let login = "<form method=post><input name=user><input type=password name=pw></form><a href=/new>New here?</a>";
    assert_eq!(
        learn(
            Searched {
                html: login,
                url: &ua,
                word: "a"
            },
            Searched {
                html: login,
                url: &ub,
                word: "b"
            }
        ),
        []
    );
}

#[test]
fn a_clicked_title_shows_the_list() {
    for (i, (name, ..)) in SHAPES.iter().enumerate() {
        let u = at("تارىخ");
        let html = results(i, "تارىخ", 0, 12);
        let s = Searched {
            html: &html,
            url: &u,
            word: "تارىخ",
        };
        let all = biggest(s);
        let link = read(&html, &u, &all[0])["entries"][4]["link"]
            .as_str()
            .unwrap()
            .to_string();
        let rule = taught(s, &Url::parse(&link).unwrap()).unwrap_or_else(|| panic!("{name}"));
        assert_eq!(
            titles(&read(&html, &u, &rule)).len(),
            12,
            "{name}: {rule:?}"
        );
        assert!(taught(s, &Url::parse("https://kitab.example/nowhere").unwrap()).is_none());
    }
    // The author was clicked, against what ADM would take: the click counts.
    let u = at("x");
    let html = results(3, "x", 0, 12);
    let rule = taught(
        Searched {
            html: &html,
            url: &u,
            word: "x",
        },
        &Url::parse("https://kitab.example/by/1").unwrap(),
    );
    assert!(rule.is_none_or(|r| titles(&read(&html, &u, &r)).contains(&AUTHORS[1])));
}

#[test]
fn the_next_pages_have_a_template() {
    let u = at("تارىخ");
    let html = results(0, "تارىخ", 0, 12);
    let s = Searched {
        html: &html,
        url: &u,
        word: "تارىخ",
    };
    assert_eq!(next(s), "https://kitab.example/page/{page}/?s={query}");
    let two = |href: &str| {
        let html = format!("<a href='{href}'>2</a>");
        next(Searched {
            html: &html,
            url: &at("ay ışığı"),
            word: "ay ışığı",
        })
    };
    assert_eq!(
        two("?s=ay+%C4%B1%C5%9F%C4%B1%C4%9F%C4%B1&amp;sayfa=2"),
        "https://kitab.example/?s={query}&sayfa={page}"
    );
    assert_eq!(two("/book/2"), "");
    assert_eq!(
        two("https://other.example/page/2/?s=ay+%C4%B1%C5%9F%C4%B1%C4%9F%C4%B1"),
        ""
    );
}

#[test]
fn a_pages_files_are_its_books_and_not_its_cover() {
    let u = Url::parse("https://kitab.example/w1/").unwrap();
    let html = "<header><a href='/all.pdf'>catalog</a></header><main>
        <a href='/c1.jpg'><img src='/c1.jpg'></a>
        <a href='https://files.kitab.example/k/%D8%AA%D8%A7.pdf'>PDF</a><a href='//files.kitab.example/k/%D8%AA%D8%A7.pdf#p'>again</a>
        <a href='/read.html?file=/k/two.epub'>oqush</a><a href='https://t.example/share/x.pdf'>share</a>
        <a href='/wiki/File:Map.pdf'>map</a><a href='/get.php?f=three.mobi'>get</a><a href='http://192.168.1.2/x.pdf'>home</a>
        <audio src='/a.mp3'></audio></main>";
    let v = files(html, &u);
    let all: Vec<_> = v["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["name"].as_str().unwrap(), f["url"].as_str().unwrap()))
        .collect();
    assert_eq!(
        all,
        [
            ("تا.pdf", "https://files.kitab.example/k/%D8%AA%D8%A7.pdf"),
            ("two.epub", "https://kitab.example/k/two.epub"),
            ("three.mobi", "https://kitab.example/get.php?f=three.mobi"),
            ("a.mp3", "https://kitab.example/a.mp3"),
        ]
    );
    // Pictures are what the page has.
    let v = files("<main><a href=/1.jpg>1</a><a href=/2.png>2</a></main>", &u);
    assert_eq!(v["files"].as_array().unwrap().len(), 2);
}

#[test]
fn a_pages_search_is_its_form() {
    let u = Url::parse("https://kitab.example/x/y").unwrap();
    let html = "<form action=/login method=post><input name=q type=search></form>
        <form action=/mail><input type=email name=mail></form>
        <form action='/find'><input type=text name=q></form>
        <form role=search action='https://kitab.example/'><input type=hidden name=lang value=ug>
          <input type=hidden name=token value=0123456789abcdef0123456789abcdef><input type=search name=s></form>";
    assert_eq!(
        searches(html, &u),
        [
            "https://kitab.example/?lang=ug&s={query}",
            "https://kitab.example/find?q={query}"
        ]
    );
    assert!(searches("<form><input name=mail></form>", &u).is_empty());
    assert!(
        searches(
            "<form role=search action='http://localhost/'><input name=s></form>",
            &u
        )
        .is_empty()
    );
}

#[test]
fn the_sites_own_words_are_looked_for() {
    let html = page(
        "x",
        "<ul><li><a href=/1>تارىخ كىتابى</a><li><a href=/2>قىسقىچە تارىخ</a><li><a href=/3>تارىخ دەرسلىكى</a><li><a href=/4>گۈللەر</a><li><a href=/5>شەھەر</a><li><a href=/6>دېڭىز</a></ul>",
    );
    let w = words(&html);
    assert!(w.contains(&"تارىخ".to_string()), "{w:?}");
    assert!(w.len() >= 2 && !w.contains(&"ئالاقە".to_string()), "{w:?}");
}

#[test]
fn old_encodings_are_read() {
    let (bytes, ..) =
        encoding_rs::WINDOWS_1254.encode("<meta charset='windows-1254'><p>ışığın gölgesi");
    assert!(decode(&bytes).unwrap().contains("ışığın gölgesi"));
    assert!(
        decode("<meta charset=latin1>ئۇيغۇر".as_bytes())
            .unwrap()
            .contains("ئۇيغۇر")
    );
}

#[test]
fn a_selector_that_searches_the_whole_page_is_refused() {
    for bad in ["", "li:has(a)", "li, a", "li >", &"a ".repeat(200)] {
        assert!(selector(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_page_that_would_take_minutes_is_not_read() {
    let deep = "<div>".repeat(DEEPEST + 1);
    assert_eq!(decode(deep.as_bytes()).unwrap_err().to_string(), SILENT);
    assert!(decode(&vec![b' '; MAX_PAGE + 1]).is_err());
    // Long, but nothing is in anything else; and what a script compares is no element.
    let flat = format!(
        "<ul>{}</ul><script>{}</script>{}<b>x</b>",
        "<li><p>a<br><img src=x>".repeat(5000),
        "i<n;".repeat(5000),
        "<div><svg><path d=''/></svg></div>".repeat(5000)
    );
    assert_eq!(depth(&flat), 2);
    assert!(decode(flat.as_bytes()).is_ok());
}

#[test]
fn a_result_that_is_a_file_is_its_own_page() {
    let of = |u: &str| direct(&Url::parse(u).unwrap());
    assert_eq!(
        of("https://a.org/k/%D8%AA.pdf").unwrap(),
        json!({"files": [{"name": "ت.pdf", "url": "https://a.org/k/%D8%AA.pdf"}]})
    );
    for page in [
        "https://a.org/book",
        "https://a.org/wiki/File:Moon.jpg",
        "https://a.org/find?q=x.pdf",
        "https://a.org/",
    ] {
        assert_eq!(of(page), None, "{page}");
    }
}

#[test]
fn who_made_it_is_no_title() {
    let html = |from: usize| {
        let rows: String = (from..from + 9)
            .map(|n| {
                let title = match n % 3 {
                    0 => "Poetry".to_string(),
                    _ => format!("Tales {n}"),
                };
                format!(
                    "<li><a href=/b/{n}><img src=/i/{n}.jpg></a><p><a href=/b/{n}><span>{title}</span></a></p>
                     <p class=author><a href=/people/{n}><span>Somebody Longname {n}</span></a></p></li>"
                )
            })
            .collect();
        format!("<main><ol class=books>{rows}</ol></main>")
    };
    let at = |w: &str| Url::parse(&format!("https://a.example/?q={w}")).unwrap();
    let (a, b) = (html(0), html(50));
    let s = |html, url, word| Searched { html, url, word };
    let rules = learn(s(&a, &at("x"), "x"), s(&b, &at("y"), "y"));
    let found = read(&a, &at("x"), &rules[0]);
    assert_eq!(found["entries"][0]["title"], "Poetry");
    assert_eq!(found["entries"][0]["link"], "https://a.example/b/0");
    assert_eq!(found["entries"][0]["by"], "Somebody Longname 0");
}
