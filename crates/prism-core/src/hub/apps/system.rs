//! Which computer a program's file is for, read from its name, and which file fits this one.

use crate::hub::FoundFile;

pub const SYSTEMS: [&str; 4] = ["mac", "windows", "linux", "android"];

/// The system this app runs on.
pub fn this() -> &'static str {
    match std::env::consts::OS {
        "macos" => "mac",
        "windows" => "windows",
        _ => "linux",
    }
}

/// The processor to look for: this computer's own, or the usual one of another system.
fn processor(system: &str) -> &'static str {
    match (system == this(), std::env::consts::ARCH) {
        (true, "aarch64") => "arm64",
        (true, "x86") => "x86",
        (true, _) => "x64",
        _ if system == "android" => "arm64",
        _ => "x64",
    }
}

/// What a file's name says. Empty: it doesn't say.
#[derive(Debug, Default, PartialEq)]
struct Build {
    system: &'static str,
    arch: &'static str,
    /// Its place among the files of one system: the system's own installer comes first.
    order: u8,
    /// Not what most people look for: a command line tool, a test version.
    aside: bool,
}

/// Signatures, sums, source code, debugging files and what only another program reads.
const NEVER: &[&str] = &[
    "sig",
    "asc",
    "sha256",
    "sha512",
    "sha1",
    "md5",
    "digest",
    "zsync",
    "blockmap",
    "yml",
    "yaml",
    "json",
    "jsonl",
    "txt",
    "md",
    "pem",
    "crt",
    "cer",
    "cert",
    "sbom",
    "intoto",
    "minisig",
    "sigstore",
    "bundle",
    "ddeb",
    "pdb",
    "delta",
    "nupkg",
    "whl",
    "vsix",
    "aab",
    "apks",
    "patch",
    "html",
    "pdf",
    "png",
    "sha256sum",
    "sha512sum",
    "torrent",
    "log",
];
const NEVER_WORDS: &[&str] = &[
    "src",
    "source",
    "sources",
    "dsym",
    "dsyms",
    "pdb",
    "pdbs",
    "dbgsym",
    "dbgsyms",
    "dbsym",
    "dbg",
    "debug",
    "debuginfo",
    "debugsymbols",
    "symbols",
    "checksums",
    "checksum",
    "sha256sums",
    "sha512sums",
    "sbom",
];
const ASIDE: &[&str] = &[
    "cli",
    "server",
    "headless",
    "daemon",
    "beta",
    "alpha",
    "nightly",
    "canary",
    "rc",
    "legacy",
    "preview",
    "minimal",
    "play",
    "gplay",
    "googleplay",
    "offline",
    "wear",
];

/// The ending that says what a file is; "tar.gz" is one ending. Empty when there is none.
fn sort(name: &str) -> &str {
    let Some((stem, last)) = name.rsplit_once('.') else {
        return "";
    };
    // "tool-1.2.3_linux" has no ending, only a version.
    if last.is_empty() || !last.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return "";
    }
    if last.bytes().all(|b| b.is_ascii_digit()) {
        return "";
    }
    match stem.rsplit_once('.') {
        Some((_, "tar")) => &name[stem.len() - 3..],
        _ => last,
    }
}

/// Whether a name ends like something a person opens to get a program.
pub fn is_program(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    !own_system(sort(&name)).0.is_empty() || packed(sort(&name))
}

/// Endings only programs have (an archive may hold anything).
pub fn only_program(name: &str) -> bool {
    !own_system(sort(&name.to_ascii_lowercase())).0.is_empty()
}

fn packed(sort: &str) -> bool {
    sort.starts_with("tar.")
        || matches!(
            sort,
            "zip" | "7z" | "tgz" | "txz" | "tbz" | "tbz2" | "gz" | "xz" | "jar" | "tar" | "run"
        )
}

/// The system an ending belongs to, and the ending's place there.
fn own_system(sort: &str) -> (&'static str, u8) {
    match sort {
        "dmg" => ("mac", 0),
        "pkg" => ("mac", 1),
        "msi" => ("windows", 1),
        "exe" => ("windows", 2),
        "msixbundle" | "msix" | "appx" | "appxbundle" => ("windows", 5),
        "appimage" => ("linux", 0),
        "deb" => ("linux", 1),
        "rpm" => ("linux", 2),
        "flatpakref" | "flatpak" => ("linux", 3),
        "snap" => ("linux", 5),
        "apk" => ("android", 0),
        _ => ("", 4),
    }
}

/// Reads a file's name; nothing when it isn't something to run.
fn read(name: &str, title: &str) -> Option<Build> {
    let low = name.to_ascii_lowercase();
    let sort = sort(&low);
    if NEVER.contains(&sort.rsplit('.').next().unwrap_or(sort)) {
        return None;
    }
    let mut plain = low[..low.len() - sort.len()].to_string();
    for (from, to) in [
        ("x86_64", "x64"),
        ("x86-64", "x64"),
        ("arm-64", "arm64"),
        ("arm_64", "arm64"),
        ("64-bit", "x64"),
        ("32-bit", "x86"),
        ("apple silicon", "arm64"),
        ("apple-silicon", "arm64"),
    ] {
        plain = plain.replace(from, to);
    }
    let words: Vec<&str> = plain
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if words.iter().any(|w| NEVER_WORDS.contains(w)) {
        return None;
    }
    let any = |f: &dyn Fn(&str) -> bool| words.iter().any(|w| f(w));

    let (by_sort, mut order) = own_system(sort);
    let system = if any(&|w| {
        w.starts_with("freebsd")
            || w.starts_with("openbsd")
            || w.starts_with("netbsd")
            || matches!(
                w,
                "ios" | "ipados" | "tvos" | "wasm" | "wasm32" | "illumos" | "solaris"
            )
    }) {
        "other"
    } else if !by_sort.is_empty() {
        by_sort
    } else if any(&|w| w.starts_with("android")) {
        "android"
    } else if any(&|w| {
        w == "mac"
            || w == "macintosh"
            || ["macos", "osx", "darwin", "mac64", "macarm"]
                .iter()
                .any(|p| w.starts_with(p))
    }) {
        "mac"
    } else if any(&|w| {
        w == "win"
            || [
                "windows", "win32", "win64", "winarm", "win10", "win11", "win7", "win8",
            ]
            .iter()
            .any(|p| w.starts_with(p))
    }) {
        "windows"
    } else if low.ends_with(".pkg.tar.zst")
        || any(&|w| {
            ["linux", "ubuntu", "debian", "fedora", "manylinux"]
                .iter()
                .any(|p| w.starts_with(p))
        })
    {
        "linux"
    } else {
        ""
    };

    let arm64 = any(&|w| {
        w.contains("arm64") || w.contains("aarch64") || matches!(w, "silicon" | "m1" | "armv8")
    }) || (system == "mac" && any(&|w| w == "arm" || w == "apple"));
    let x64 = any(&|w| {
        w.contains("x64")
            || w.contains("amd64")
            || matches!(
                w,
                "win64" | "linux64" | "mac64" | "intel" | "intel64" | "64bit" | "x8664" | "64"
            )
    });
    let arch = if any(&|w| {
        [
            "riscv", "ppc", "s390", "loong", "mips", "armv5", "armv6", "powerpc", "sparc",
        ]
        .iter()
        .any(|p| w.starts_with(p))
    }) {
        "other"
    } else if any(&|w| w.starts_with("universal")) || (arm64 && x64) {
        "universal"
    } else if arm64 {
        "arm64"
    } else if x64 {
        "x64"
    } else if any(&|w| {
        w == "arm"
            || ["armv7", "armhf", "armeabi", "arm32", "armv7l"]
                .iter()
                .any(|p| w.starts_with(p))
    }) {
        "arm"
    } else if any(&|w| {
        matches!(
            w,
            "x86"
                | "i386"
                | "i686"
                | "i586"
                | "386"
                | "ia32"
                | "win32"
                | "32bit"
                | "linux32"
                | "x32"
        )
    }) {
        "x86"
    } else {
        ""
    };

    if sort == "exe" && any(&|w| w.contains("setup") || w.contains("install")) {
        order = 0;
    }
    // Arch Linux's own packages install on nothing else.
    if low.ends_with(".pkg.tar.zst") {
        order = 6;
    }
    let title = title.to_ascii_lowercase();
    Some(Build {
        system,
        arch,
        order,
        aside: any(&|w| {
            ASIDE.contains(&w.trim_end_matches(|c: char| c.is_ascii_digit())) && !title.contains(w)
        }),
    })
}

/// Whether a processor runs what was built for `arch`: 0 as its own, 1 by translating it.
fn runs(system: &str, own: &str, arch: &str) -> Option<u8> {
    match (system, own, arch) {
        (_, _, "" | "universal") => Some(0),
        (_, own, arch) if own == arch => Some(0),
        ("mac", "arm64", "x64") => Some(1),
        ("windows", "arm64", "x64" | "x86") | ("windows", "x64", "x86") => Some(1),
        ("android", "arm64", "arm") => Some(1),
        _ => None,
    }
}

/// Leaves out what isn't a program, ticks the one file that fits `system` best (or none) and puts
/// that one first, then the others of the system, then the rest.
pub fn arrange(files: Vec<FoundFile>, system: &str, title: &str) -> Vec<FoundFile> {
    arrange_for(files, system, processor(system), title)
}

fn arrange_for(files: Vec<FoundFile>, system: &str, own: &str, title: &str) -> Vec<FoundFile> {
    let mut all: Vec<(FoundFile, Build)> = files
        .into_iter()
        .filter_map(|mut f| {
            // A catalog that says itself what a file is for knows better than its name.
            let told = !f.system.is_empty();
            let b = match read(&f.name, title) {
                Some(b) => b,
                None if told => Build::default(),
                None => return None,
            };
            if !told {
                f.system = b.system.into();
            }
            if f.arch.is_empty() {
                f.arch = b.arch.into();
            }
            f.best = false;
            Some((f, b))
        })
        .collect();
    let place = |f: &FoundFile, b: &Build| {
        if f.system != system {
            return None;
        }
        let translated = runs(system, own, &f.arch)?;
        Some((b.aside, translated, b.order, f.arch != own, f.name.len()))
    };
    all.sort_by_key(|(f, b)| match place(f, b) {
        Some(p) => (0, Some(p)),
        None if f.system == system => (1, None),
        None => (2, None),
    });
    if let Some((f, b)) = all.first_mut()
        && place(f, b).is_some()
    {
        f.best = true;
    }
    all.into_iter().map(|(f, _)| f).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn best(system: &str, own: &str, title: &str, names: &str) -> String {
        let files = names
            .split_whitespace()
            .map(|n| FoundFile {
                name: n.into(),
                ..Default::default()
            })
            .collect();
        arrange_for(files, system, own, title)
            .into_iter()
            .find(|f| f.best)
            .map(|f| f.name)
            .unwrap_or_default()
    }

    // As their projects published them in December 2026.
    const LOCALSEND: &str = "LocalSend-1.19.1-android-arm32v7.apk LocalSend-1.19.1-android-arm64v8.apk
        LocalSend-1.19.1-android-google-play.apk LocalSend-1.19.1-android-x64.apk LocalSend-1.19.1-linux-arm-64.deb
        LocalSend-1.19.1-linux-arm-64.tar.gz LocalSend-1.19.1-linux-x86-64.AppImage
        LocalSend-1.19.1-linux-x86-64.AppImage.zsync LocalSend-1.19.1-linux-x86-64.deb
        LocalSend-1.19.1-windows-arm-64.zip LocalSend-1.19.1-windows-x86-64.exe LocalSend-1.19.1-windows-x86-64.zip
        LocalSend-1.19.1.dmg LocalSend-CLI-1.19.1-linux-arm-64-musl.tar.gz LocalSend-CLI-1.19.1-macos-arm-64.tar.gz
        LocalSend-CLI-1.19.1-windows-arm-64.exe";
    const OBS: &str = "OBS-Studio-33.0.3-macOS-Apple-dSYMs.tar.xz OBS-Studio-33.0.3-macOS-Apple.dmg
        OBS-Studio-33.0.3-macOS-Intel.dmg OBS-Studio-33.0.3-Sources.tar.gz
        OBS-Studio-33.0.3-Ubuntu-26.04-x86_64-dbsym.ddeb OBS-Studio-33.0.3-Ubuntu-26.04-x86_64.deb
        OBS-Studio-33.0.3-Windows-arm64-PDBs.zip OBS-Studio-33.0.3-Windows-arm64.zip
        OBS-Studio-33.0.3-Windows-x64-Installer.exe OBS-Studio-33.0.3-Windows-x64-PDBs.zip
        OBS-Studio-33.0.3-Windows-x64.zip";
    const KEEPASS: &str = "KeePassXC-2.8.0-aarch64.AppImage KeePassXC-2.8.0-arm64.dmg KeePassXC-2.8.0-arm64.dmg.DIGEST
        KeePassXC-2.8.0-arm64.dmg.sig KeePassXC-2.8.0-ARM64.msi KeePassXC-2.8.0-ARM64.zip keepassxc-2.8.0-src.tar.xz
        KeePassXC-2.8.0-x64.msi KeePassXC-2.8.0-x64.zip KeePassXC-2.8.0-x86_64.AppImage KeePassXC-2.8.0-x86_64.dmg";

    #[test]
    fn each_computer_gets_its_own_file() {
        for (names, system, own, want) in [
            (LOCALSEND, "mac", "arm64", "LocalSend-1.19.1.dmg"),
            (
                LOCALSEND,
                "windows",
                "x64",
                "LocalSend-1.19.1-windows-x86-64.exe",
            ),
            (
                LOCALSEND,
                "linux",
                "x64",
                "LocalSend-1.19.1-linux-x86-64.AppImage",
            ),
            (
                LOCALSEND,
                "linux",
                "arm64",
                "LocalSend-1.19.1-linux-arm-64.deb",
            ),
            (
                LOCALSEND,
                "android",
                "arm64",
                "LocalSend-1.19.1-android-arm64v8.apk",
            ),
            (OBS, "mac", "arm64", "OBS-Studio-33.0.3-macOS-Apple.dmg"),
            (OBS, "mac", "x64", "OBS-Studio-33.0.3-macOS-Intel.dmg"),
            (
                OBS,
                "windows",
                "x64",
                "OBS-Studio-33.0.3-Windows-x64-Installer.exe",
            ),
            (
                OBS,
                "windows",
                "arm64",
                "OBS-Studio-33.0.3-Windows-arm64.zip",
            ),
            (KEEPASS, "mac", "arm64", "KeePassXC-2.8.0-arm64.dmg"),
            (KEEPASS, "windows", "x64", "KeePassXC-2.8.0-x64.msi"),
            (
                KEEPASS,
                "linux",
                "arm64",
                "KeePassXC-2.8.0-aarch64.AppImage",
            ),
        ] {
            assert_eq!(best(system, own, "", names), want, "{system} {own}");
        }
    }

    #[test]
    fn no_file_is_better_than_a_wrong_one() {
        assert_eq!(
            best(
                "mac",
                "arm64",
                "",
                "tool-linux-x64.tar.gz tool.exe source.zip notes.txt"
            ),
            ""
        );
        assert_eq!(best("mac", "x64", "", "tool-macos-arm64.dmg"), "");
        assert_eq!(
            best(
                "linux",
                "x64",
                "",
                "tool-linux-riscv64.tar.gz tool-freebsd-x64.tar.gz tool.zip"
            ),
            ""
        );
        assert_eq!(best("windows", "x64", "", "tool-darwin-x64.zip"), "");
        // Another processor's file runs translated, when there is no better one.
        assert_eq!(
            best("mac", "arm64", "", "tool-macos-x64.zip"),
            "tool-macos-x64.zip"
        );
        assert_eq!(
            best("windows", "x64", "", "tool-win32-ia32.exe"),
            "tool-win32-ia32.exe"
        );
    }

    #[test]
    fn names_without_an_ending_and_tools_are_read_too() {
        let ytdlp = "yt-dlp yt-dlp.exe yt-dlp_linux yt-dlp_linux_aarch64 yt-dlp_macos yt-dlp_x86.exe SHA2-256SUMS.sig";
        assert_eq!(best("mac", "arm64", "yt-dlp", ytdlp), "yt-dlp_macos");
        assert_eq!(best("windows", "x64", "yt-dlp", ytdlp), "yt-dlp.exe");
        assert_eq!(
            best("linux", "arm64", "yt-dlp", ytdlp),
            "yt-dlp_linux_aarch64"
        );
        // Asked for by name, the command line tool is the thing itself.
        assert_eq!(
            best("linux", "x64", "Bitwarden CLI", "bw-cli-linux-x64.zip"),
            "bw-cli-linux-x64.zip"
        );
        assert_eq!(sort("tool-1.2.3_linux"), "");
        assert_eq!(sort("a.tar.gz"), "tar.gz");
        assert_eq!(sort("tool-1.2"), "");
        assert!(is_program("a.7z") && !only_program("a.7z") && only_program("A.DMG"));
    }

    #[test]
    fn what_is_not_a_program_is_not_listed() {
        let files = OBS
            .split_whitespace()
            .map(|n| FoundFile {
                name: n.into(),
                ..Default::default()
            })
            .collect();
        let left = arrange_for(files, "mac", "arm64", "OBS Studio");
        assert_eq!(left.len(), 6, "{left:#?}");
        assert_eq!(
            (left[1].system.as_str(), left[1].arch.as_str()),
            ("mac", "x64")
        );
    }
}
