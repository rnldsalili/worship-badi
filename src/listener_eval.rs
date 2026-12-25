//! Evaluation of verses found by their words alone (`listener::Transcript::quotes`) over whole Bibles and sermons,
//! which are never committed. Ignored by a plain `cargo test`; run it with
//! `WORSHIP_BADI_QUOTES=<folder> QUOTES_SET=final cargo test --release --bin worship-badi -- --ignored --nocapture eval_quotations`.
//! The folder: `bibles/` with eBible.org's `eng-kjv2006_usfx.zip` and `engwebp_usfx.zip` as they come, and `tune/` and
//! `final/` with plain-text Project Gutenberg sermons, one `.txt` each (`QUOTES_SET` defaults to `tune`).
//! `QUOTES_MISHEARD=12` gets every 12th word wrong; `SURE` (default 10) is the exact words in a row that keep an entry
//! off the `CHECK` list. A `CHECK` entry is right when the preacher quotes that verse there, or one with the same words;
//! a chance likeness or another verse of the same story is wrong. `MISSED` lists quotations not found. The bar: at most
//! 2 wrong entries an hour of speech and 80% of the quotations of 8 words or more found.
use crate::bible::{ParsedBible, read_bible};
use crate::db::Db;
use crate::listener::{BookNames, Place, Queue, Transcript, tail};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Words a preacher says in an hour.
const HOUR: f64 = 8000.;

fn spoken(path: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    let text = text.split_once("*** START OF").map_or(&text[..], |(_, t)| t.split_once('\n').map_or("", |(_, t)| t));
    let text = text.split("*** END OF").next().unwrap_or_default().replace("--", " ").replace('_', "");
    let (mut out, mut depth) = (String::new(), 0);
    for c in text.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = 0.max(depth - 1),
            // A bracket never closed ends with its paragraph.
            _ if depth > 0 => {}
            _ => out.push(c),
        }
    }
    out.split_whitespace().map(str::to_string).collect()
}

fn misheard(said: &[String], every: usize) -> Vec<String> {
    let mut words = said.to_vec();
    for (n, at) in (every..words.len()).step_by(every).enumerate() {
        match n % 3 {
            0 => words[at] = "something".into(),
            1 => words[at] = String::new(),
            _ => words[at].push_str(" well"),
        }
    }
    words
}

fn plain(text: &str) -> Vec<String> {
    let text = text.to_lowercase().replace('’', "'");
    text.split(|c: char| !c.is_alphanumeric() && c != '\'').map(|w| w.trim_matches('\'').to_string()).filter(|w| !w.is_empty()).collect()
}

/// Every Bible's verses as words, and where each run of `N` words is.
const N: usize = 5;
struct Words {
    verses: Vec<(Place, Vec<String>)>,
    runs: HashMap<Vec<String>, Vec<(usize, usize)>>,
}

impl Words {
    fn new(bibles: &[ParsedBible]) -> Self {
        let verses: Vec<_> =
            bibles.iter().flat_map(|b| &b.verses).map(|v| ((v.book, v.chapter, v.verse), plain(&v.text))).collect();
        let mut runs: HashMap<_, Vec<_>> = HashMap::new();
        for (n, (_, words)) in verses.iter().enumerate() {
            for (at, run) in words.windows(N).enumerate() {
                runs.entry(run.to_vec()).or_default().push((n, at));
            }
        }
        Self { verses, runs }
    }

    /// The stretches of `said` that are word for word in a verse, each as long as it goes: (start, length, verses).
    fn exact(&self, said: &[String], least: usize) -> Vec<(usize, usize, HashSet<Place>)> {
        let mut out: Vec<(usize, usize, HashSet<Place>)> = vec![];
        for i in 0..said.len().saturating_sub(N) {
            let Some(at) = self.runs.get(&said[i..i + N]) else { continue };
            let long = |&(n, j): &(usize, usize)| said[i..].iter().zip(&self.verses[n].1[j..]).take_while(|(a, b)| a == b).count();
            let longest = at.iter().map(long).max().unwrap_or(0);
            if longest < least || out.last().is_some_and(|(s, l, _)| s + l >= i + longest) {
                continue;
            }
            out.push((i, longest, at.iter().filter(|v| long(v) == longest).map(|&(n, _)| self.verses[n].0).collect()));
        }
        out
    }
}

struct Found {
    at: usize,
    place: Place,
}

/// As the recognizer does: requests of about a minute, each growing by a few words at a time, the whole text so far
/// every time. Returns the verses queued, and every quotation heard: (word, the verses that have it).
fn listen(said: &[String], db: &Db, names: &BookNames, slowest: &mut Vec<Duration>) -> (Vec<Found>, Vec<(usize, Vec<Place>)>) {
    let (mut transcript, mut queue) = (Transcript::default(), Queue::default());
    let (mut previous, mut found, mut heard) = (String::new(), vec![], vec![]);
    let start = Instant::now();
    let last = |book, chapter| db.last_verse(1, book, chapter).unwrap();
    let mut begin = 0;
    while begin < said.len() {
        let end = (begin + 110 + begin % 23).min(said.len());
        let mut n = begin;
        while n < end {
            n = (n + 1 + n % 3).min(end);
            let current = said[begin..n].join(" ");
            let now = start + Duration::from_secs_f64(n as f64 * 3600. / HOUR);
            let hits = transcript.detect(&previous, &current, None, names, &last);
            for hit in hits {
                if queue.is_new(&hit.reference, now) {
                    queue.push(hit.reference, false, String::new(), String::new(), now);
                }
            }
            let clock = Instant::now();
            let quotes = transcript.quotes(n == end, db);
            slowest.push(clock.elapsed());
            for quote in quotes {
                // Every verse the queue shows that it did not: a new entry, or one that grew by it.
                let shown = |queue: &Queue| queue.entries.iter().map(|e| e.reference.verse_end).collect::<Vec<_>>();
                let before = shown(&queue);
                match queue.quote(&quote.places, now) {
                    Some(reference) => {
                        let place = (reference.book, reference.chapter, reference.verse_start.unwrap());
                        queue.push(reference, true, String::new(), String::new(), now);
                        found.push(Found { at: n, place });
                    }
                    None => {
                        let after = shown(&queue);
                        if let Some(grown) = (0..after.len()).find(|&i| after[i] != before[i]) {
                            let r = &queue.entries[grown].reference;
                            found.push(Found { at: n, place: (r.book, r.chapter, r.verse_end.unwrap()) });
                        }
                    }
                }
                heard.push((n, quote.places));
            }
        }
        previous = tail(&said[begin..end].join(" "), 2000);
        begin = end;
    }
    (found, heard)
}

#[test]
#[ignore]
fn eval_quotations() {
    let dir = PathBuf::from(std::env::var("WORSHIP_BADI_QUOTES").expect("WORSHIP_BADI_QUOTES: the evaluation folder"));
    let set = std::env::var("QUOTES_SET").unwrap_or("tune".into());
    let files = |dir: PathBuf| {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()).collect();
        files.sort();
        files
    };
    let bibles: Vec<ParsedBible> = files(dir.join("bibles")).iter().map(|f| read_bible(f).unwrap()).collect();
    let db = Db::open_in_memory().unwrap();
    for b in &bibles {
        println!("{}: {} verses", b.name, b.verses.len());
        db.import_bible(b).unwrap();
    }
    let words = Words::new(&bibles);
    let names = BookNames::new(&bibles[0].books);
    let (mut total, mut quotes, mut caught, mut entries, mut wrong) = (0, 0, 0, 0, 0);
    let mut times = vec![];
    for file in files(dir.join(&set)) {
        let said = spoken(&file);
        let noisy = std::env::var("QUOTES_MISHEARD").map_or(said.clone(), |n| misheard(&said, n.parse().unwrap()));
        // The same words one by one, with the printed word each came from.
        let (mut flat, mut from) = (vec![], vec![]);
        for (n, w) in said.iter().enumerate() {
            for p in plain(w) {
                flat.push(p);
                from.push(n);
            }
        }
        let (found, heard) = listen(&noisy, &db, &names, &mut times);
        let exact = words.exact(&flat, N);
        let name = file.file_stem().unwrap().to_string_lossy().into_owned();
        let around = |at: usize, back: usize, on: usize| said[at.saturating_sub(back)..(at + on).min(said.len())].join(" ");
        for f in &found {
            let best = exact
                .iter()
                .filter(|(s, l, places)| places.contains(&f.place) && from[*s] < f.at + 30 && from[s + l - 1] + 45 > f.at)
                .map(|e| e.1)
                .max()
                .unwrap_or(0);
            entries += 1;
            if best < std::env::var("SURE").map_or(10, |v| v.parse().unwrap()) {
                wrong += 1;
                let text = bibles.iter().flat_map(|b| &b.verses).find(|v| (v.book, v.chapter, v.verse) == f.place).map_or("", |v| &v.text);
                let book = bibles.iter().flat_map(|b| &b.books).find(|b| b.number == f.place.0).map_or("?", |b| &b.name);
                println!("CHECK {name}@{} {} {}:{} exact {best}\n   heard: {}\n   verse: {text}", f.at, book, f.place.1, f.place.2, around(f.at, 25, 15));
            }
        }
        let mut here = (0, 0);
        for (s, l, places) in exact.iter().filter(|e| e.1 >= 8 && e.2.len() <= 6) {
            let (a, b) = (from[*s], from[s + l - 1]);
            here.0 += 1;
            // Known for this verse by five words after its end: queued then, or in the queue already.
            let hit = heard.iter().any(|(at, p)| (a..=b + 5).contains(at) && p.iter().any(|p| places.contains(p)));
            if hit { here.1 += 1 } else { println!("MISSED {name}@{a} {l} words {:?}: {}", places.iter().min(), said[a..=b].join(" ")) }
        }
        println!("FILE {name}: {} words, {} entries, {}/{} quotations", said.len(), found.len(), here.1, here.0);
        total += said.len();
        (quotes, caught) = (quotes + here.0, caught + here.1);
    }
    let hours = total as f64 / HOUR;
    times.sort();
    println!(
        "QUOTES {set}: {hours:.1} h, {entries} entries, {wrong} to check ({:.2}/h), {caught}/{quotes} quotations ({:.1}%); \
         a partial result: median {:?}, 99% {:?}, slowest {:?}",
        wrong as f64 / hours, 100. * caught as f64 / quotes as f64, times[times.len() / 2], times[times.len() * 99 / 100], times[times.len() - 1]
    );
}
