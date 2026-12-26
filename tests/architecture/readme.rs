//! The README and the guide. Each Japanese page follows the English one: the
//! same headings, code blocks and images per section, which a test holds.
//! Each section also names the English text it translates by a digest; a
//! section the English has moved past is a warning from `cargo xtask doctor`,
//! which runs the ignored marker test, so a one-line English fix is not
//! blocked on its translation (#85). A link between the pages, or from the
//! site to them, leads to a file and a heading that exist.

use std::path::Path;

use sha2::{Digest, Sha256};

use crate::support::*;

/// What a section of a Japanese page records about the English it translates.
const MARKER_PREFIX: &str = "<!-- en: ";

/// The English pages that have a Japanese one: the README and the guide.
pub(crate) fn pages() -> Vec<String> {
    let mut pages: Vec<String> = std::fs::read_dir(root().join("docs/guide"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".md") && !name.ends_with(".ja.md"))
        .map(|name| format!("docs/guide/{name}"))
        .collect();
    pages.push("README.md".to_string());
    pages.sort();
    pages
}

fn japanese(page: &str) -> String {
    page.replace(".md", ".ja.md")
}

fn read(page: &str) -> String {
    std::fs::read_to_string(root().join(page)).unwrap_or_else(|error| panic!("{page}: {error}"))
}

/// One heading and what follows it up to the next heading; the text before
/// the first heading is a section with an empty heading.
struct Section {
    heading: String,
    text: String,
    code: Vec<String>,
    images: Vec<String>,
    marker: Option<String>,
}

fn sections(markdown: &str) -> Vec<Section> {
    let mut sections = vec![Section {
        heading: String::new(),
        text: String::new(),
        code: Vec::new(),
        images: Vec::new(),
        marker: None,
    }];
    let mut fence: Option<String> = None;
    for line in markdown.lines() {
        let section = sections.last_mut().unwrap();
        if let Some(block) = fence.as_mut() {
            block.push_str(line);
            block.push('\n');
            if line.starts_with("```") {
                section.code.push(fence.take().unwrap());
            }
            section.text.push_str(line);
            section.text.push('\n');
            continue;
        }
        if line.starts_with("```") {
            fence = Some(format!("{line}\n"));
        } else if line.starts_with('#') && line.trim_start_matches('#').starts_with(' ') {
            sections.push(Section {
                heading: line.to_string(),
                text: format!("{line}\n"),
                code: Vec::new(),
                images: Vec::new(),
                marker: None,
            });
            continue;
        } else if let Some(digest) = line
            .strip_prefix(MARKER_PREFIX)
            .and_then(|rest| rest.strip_suffix(" -->"))
        {
            section.marker = Some(digest.to_string());
            continue;
        }
        section.images.extend(
            line.split("src=\"")
                .skip(1)
                .filter_map(|rest| rest.split('"').next())
                .map(|source| source.replace(".ja.", ".")),
        );
        section.text.push_str(line);
        section.text.push('\n');
    }
    sections
}

fn digest(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn level(heading: &str) -> usize {
    heading.chars().take_while(|c| *c == '#').count()
}

/// Every way `ja` differs from `en` in structure, one line each, naming the
/// section and what to do.
fn structure_problems(en: &str, ja: &str) -> Vec<String> {
    let (en, ja) = (sections(en), sections(ja));
    if en.len() != ja.len() {
        return vec![format!(
            "{} sections in English and {} in Japanese: add or remove the translated headings",
            en.len(),
            ja.len()
        )];
    }
    let mut problems = Vec::new();
    for (en, ja) in en.iter().zip(&ja) {
        let name = if en.heading.is_empty() {
            "the text before the first heading".to_string()
        } else {
            format!("`{}`", en.heading)
        };
        if level(&en.heading) != level(&ja.heading) {
            problems.push(format!(
                "{name} is translated by `{}`, a heading of another level",
                ja.heading
            ));
        }
        if en.code != ja.code {
            problems.push(format!(
                "{name}: the code blocks differ; the Japanese page keeps them byte for byte"
            ));
        }
        if en.images != ja.images {
            problems.push(format!(
                "{name}: the images differ ({:?} in English, {:?} in Japanese)",
                en.images, ja.images
            ));
        }
    }
    problems
}

/// The sections of `ja` whose marker names other English than `en` holds now.
fn stale_sections(page: &str, en: &str, ja: &str) -> Vec<String> {
    let translation = japanese(page);
    sections(en)
        .iter()
        .zip(&sections(ja))
        .filter(|(en, _)| !en.text.is_empty())
        .filter_map(|(en, ja)| {
            let current = digest(&en.text);
            (ja.marker.as_deref() != Some(current.as_str())).then(|| {
                let name = if en.heading.is_empty() {
                    "the text before the first heading".to_string()
                } else {
                    format!("`{}`", en.heading)
                };
                format!(
                    "{name} changed since {translation} translated it: update the translation, then set its marker to `{MARKER_PREFIX}{current} -->`"
                )
            })
        })
        .collect()
}

#[test]
fn the_japanese_pages_keep_the_structure_of_the_english_ones() {
    let problems: Vec<String> = pages()
        .iter()
        .flat_map(|page| {
            let translation = japanese(page);
            structure_problems(&read(page), &read(&translation))
                .into_iter()
                .map(move |problem| format!("{translation}: {problem}"))
        })
        .collect();
    assert!(
        problems.is_empty(),
        "ARCH-045: a Japanese page differs from its English one:\n{}",
        problems.join("\n")
    );
}

/// A warning, not a gate: `cargo xtask doctor` runs it and prints what it
/// finds.
#[test]
#[ignore = "a stale translation warns from cargo xtask doctor"]
fn the_japanese_markers_name_the_current_english() {
    let stale: Vec<String> = pages()
        .iter()
        .flat_map(|page| stale_sections(page, &read(page), &read(&japanese(page))))
        .collect();
    assert!(stale.is_empty(), "{}", stale.join("\n"));
}

/// The anchors GitHub gives the headings of a page.
fn anchors(markdown: &str) -> Vec<String> {
    sections(markdown)
        .iter()
        .map(|section| {
            section
                .heading
                .trim_start_matches('#')
                .trim()
                .to_lowercase()
                .chars()
                .filter(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ' '))
                .map(|c| if c == ' ' { '-' } else { c })
                .collect()
        })
        .collect()
}

/// Every link target of a page: `](target)`, `href="…"`, `src="…"`, `srcset="…"`.
fn targets(text: &str) -> Vec<&str> {
    [
        ("](", ')'),
        ("href=\"", '"'),
        ("src=\"", '"'),
        ("srcset=\"", '"'),
    ]
    .into_iter()
    .flat_map(|(open, close)| {
        text.split(open)
            .skip(1)
            .filter_map(move |rest| rest.split(close).next())
    })
    .collect()
}

/// The links of `text`, a file in `dir`, that lead to no file or no heading.
/// A link to a file of `main` on GitHub counts as one to the file here.
fn broken_links(dir: &Path, text: &str) -> Vec<String> {
    const ON_GITHUB: [&str; 2] = [
        "https://github.com/ynishimura/kurama/blob/main/",
        "https://github.com/ynishimura/kurama/tree/main/",
    ];
    targets(text)
        .into_iter()
        .filter(|target| {
            let here = ON_GITHUB.iter().find_map(|url| target.strip_prefix(url));
            if here.is_none() && (target.contains(':') || target.starts_with('?')) {
                return false;
            }
            let (path, anchor) = here
                .unwrap_or(target)
                .split_once('#')
                .unwrap_or((here.unwrap_or(target), ""));
            let file = match (here, path) {
                (Some(_), path) => root().join(path),
                (None, "") => return !anchors(text).iter().any(|found| found == anchor),
                (None, path) => dir.join(path),
            };
            !file.exists()
                || (!anchor.is_empty()
                    && !std::fs::read_to_string(&file)
                        .is_ok_and(|page| anchors(&page).iter().any(|found| found == anchor)))
        })
        .map(str::to_string)
        .collect()
}

#[test]
fn every_link_of_the_readme_and_the_guide_leads_somewhere() {
    let broken: Vec<String> = pages()
        .iter()
        .flat_map(|page| [page.clone(), japanese(page)])
        .flat_map(|page| {
            let file = root().join(&page);
            broken_links(file.parent().unwrap(), &read(&page))
                .into_iter()
                .map(move |link| format!("{page}: {link}"))
        })
        .collect();
    assert!(broken.is_empty(), "ARCH-051:\n{}", broken.join("\n"));
}

/// The Japanese page of the site turns each link to `<page>.md` of the guide
/// into one to `<page>.ja.md`.
#[test]
fn every_link_of_the_site_to_the_guide_leads_somewhere() {
    let site = read("site/index.html");
    let guide: Vec<&str> = targets(&site)
        .into_iter()
        .filter(|target| target.contains("/docs/guide/"))
        .collect();
    assert!(!guide.is_empty(), "the site links no page of the guide");
    let links: String = guide
        .iter()
        .flat_map(|link| [link.to_string(), japanese(link)])
        .map(|link| format!("[x]({link})"))
        .collect();
    let broken = broken_links(&root(), &links);
    assert!(broken.is_empty(), "ARCH-051: site/index.html: {broken:?}");
}

#[test]
fn a_link_to_no_file_or_no_heading_is_found() {
    let text = "# A `b` (c)\n[ok](#a-b-c) [no](#b) [no](docs/none.md) [no](README.md#none) \
                <img src=\"none.png\"> [no](https://github.com/ynishimura/kurama/blob/main/none.md)\n";
    assert_eq!(
        broken_links(&root(), text),
        [
            "#b",
            "docs/none.md",
            "README.md#none",
            "https://github.com/ynishimura/kurama/blob/main/none.md",
            "none.png",
        ]
    );
}

#[test]
fn a_link_to_a_file_a_heading_or_another_site_passes() {
    let text = "# \u{76e3}\u{67fb}\u{30ed}\u{30b0}\u{ff08}`x y`\u{ff09}\n[a](#\u{76e3}\u{67fb}\u{30ed}\u{30b0}x-y) [b](README.md) [c](AGENTS.md#invariants) \
                <a href=\"https://example.com/none#x\"> [d](https://github.com/ynishimura/kurama/tree/main/docs/guide)\n";
    assert_allowed(
        "ARCH-051",
        broken_links(&root(), text).is_empty(),
        "links to a heading, a file, a heading of a file and another site",
    );
}

const EN: &str =
    "intro\n\n## Usage\n\nRun it.\n\n```sh\nkurama env dev\n```\n\n<img src=\"a.png\">\n";

fn ja_for(en: &str, body: &str) -> String {
    let [intro, usage] = sections(en).try_into().ok().unwrap();
    format!(
        "{MARKER_PREFIX}{} -->\nはじめに\n\n## 使い方\n{MARKER_PREFIX}{} -->\n\n{body}",
        digest(&intro.text),
        digest(&usage.text)
    )
}

#[test]
fn an_english_edit_left_untranslated_is_found() {
    let ja = ja_for(
        EN,
        "実行する。\n\n```sh\nkurama env dev\n```\n\n<img src=\"a.png\">\n",
    );
    let edited = EN.replace("Run it.", "Run it once.");
    assert_detected(
        "ARCH-045",
        stale_sections("README.md", &edited, &ja)
            .iter()
            .any(|problem| problem.contains("`## Usage` changed")),
        "an English sentence edited after the translation",
    );
}

#[test]
fn a_code_block_or_image_that_differs_is_found() {
    let ja = ja_for(
        EN,
        "実行する。\n\n```sh\nkurama env stg\n```\n\n<img src=\"b.png\">\n",
    );
    let problems = structure_problems(EN, &ja);
    assert_detected(
        "ARCH-045",
        problems
            .iter()
            .any(|problem| problem.contains("code blocks differ")),
        "a code block changed in the translation",
    );
    assert_detected(
        "ARCH-045",
        problems
            .iter()
            .any(|problem| problem.contains("images differ")),
        "an image changed in the translation",
    );
}

#[test]
fn a_heading_missing_from_the_translation_is_found() {
    let ja = format!("{MARKER_PREFIX}{} -->\nはじめに\n", digest("intro\n\n"));
    assert_detected(
        "ARCH-045",
        structure_problems(EN, &ja)
            .iter()
            .any(|problem| problem.contains("2 sections")),
        "a section with no translated heading",
    );
}

/// An English edit leaves the Japanese section behind, which `doctor` warns
/// about; it does not block the English change.
#[test]
fn a_stale_marker_alone_keeps_the_structure_whole() {
    let ja = ja_for(
        EN,
        "実行する。\n\n```sh\nkurama env dev\n```\n\n<img src=\"a.png\">\n",
    );
    let edited = EN.replace("Run it.", "Run it once.");
    assert_allowed(
        "ARCH-045",
        structure_problems(&edited, &ja).is_empty()
            && !stale_sections("README.md", &edited, &ja).is_empty(),
        "an English sentence edited after the translation, the code and images unchanged",
    );
}

#[test]
fn a_current_translation_passes() {
    let ja = ja_for(
        EN,
        "実行する。\n\n```sh\nkurama env dev\n```\n\n<img src=\"a.png\">\n",
    );
    assert_allowed(
        "ARCH-045",
        structure_problems(EN, &ja).is_empty() && stale_sections("README.md", EN, &ja).is_empty(),
        "a translation of the current English with the same code and images",
    );
    let localized = ja_for(
        EN,
        "実行する。\n\n```sh\nkurama env dev\n```\n\n<img src=\"a.ja.png\">\n",
    );
    assert_allowed(
        "ARCH-045",
        structure_problems(EN, &localized).is_empty(),
        "the Japanese version of an image, named <name>.ja.<ext>",
    );
}
