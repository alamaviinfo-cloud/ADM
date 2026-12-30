//! Real pages and a real gallery-dl install: `cargo test -p prism-video --test pictures_live --
//! --ignored --nocapture`, with `ADM_TOOLS_DIR` naming a tools folder that has yt-dlp.
use prism_video::{RequestContext, VideoOptions, VideoService};

#[tokio::test]
#[ignore]
async fn pictures_of_real_posts() {
    let dir = std::env::var("ADM_TOOLS_DIR").expect("ADM_TOOLS_DIR");
    let v = VideoService::new(dir.into(), VideoOptions::default());
    let ctx = RequestContext::default();
    let g = v
        .instagram_pictures("https://www.instagram.com/p/CUbHfhpswxt/", &ctx)
        .await
        .unwrap()
        .unwrap();
    println!(
        "instagram {:#?}",
        g.entries.iter().map(|e| &e.file_name).collect::<Vec<_>>()
    );
    assert_eq!(g.entries.len(), 5);
    for url in [
        "https://twitter.com/perrypumas/status/894001459754180609",
        "https://www.pinterest.com/pin/858146903966145189/",
        "https://www.artstation.com/artwork/LQVJr",
    ] {
        let t = std::time::Instant::now();
        let g = v.pictures(url, &ctx, |p| println!("{p:?}")).await.unwrap();
        println!(
            "{url} {:?} {:?} {:?}",
            t.elapsed(),
            g.title,
            g.entries.iter().map(|e| &e.file_name).collect::<Vec<_>>()
        );
        assert!(!g.entries.is_empty());
    }
}

#[tokio::test]
#[ignore]
async fn what_is_said_in_a_recording() {
    let dir = std::env::var("ADM_TOOLS_DIR").expect("ADM_TOOLS_DIR");
    let file = std::env::var("ADM_SPEECH_FILE").expect("ADM_SPEECH_FILE");
    let v = VideoService::new(dir.into(), VideoOptions::default());
    let last = std::sync::Mutex::new(String::new());
    v.ensure_speech(|p| {
        let now = format!("{:?} {:?}", p.tool, p.phase);
        let mut l = last.lock().unwrap();
        if *l != now {
            println!("{now}");
            *l = now;
        }
    })
    .await
    .unwrap();
    let t = std::time::Instant::now();
    let r = v
        .transcribe(
            file.as_ref(),
            |p| println!("{:.0}%", p * 100.0),
            &Default::default(),
        )
        .await
        .unwrap();
    println!(
        "{:?} {} {:.1}s\n{}",
        t.elapsed(),
        r.language,
        r.duration,
        prism_video::speech::srt(&r.lines)
    );
    assert!(!r.lines.is_empty());
}

#[tokio::test]
#[ignore]
async fn newest_videos_of_a_channel() {
    let dir = std::env::var("ADM_TOOLS_DIR").expect("ADM_TOOLS_DIR");
    let v = VideoService::new(dir.into(), VideoOptions::default());
    let p = v
        .latest("https://www.youtube.com/@BlenderOfficial", 5)
        .await
        .unwrap();
    println!("{:?} {:?} {:#?}", p.title, p.uploader, p.entries.first());
    assert_eq!(p.entries.len(), 5);
}
