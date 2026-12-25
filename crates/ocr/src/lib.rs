//! Offline text recognition with the recognisers built into Windows.

mod align;
mod dictionary;
mod engine;
mod evidence;
mod gray;
mod languages;
mod layout;
mod merge;
mod missed;
mod page;
mod reading;
mod script;
mod shape;
mod spacing;
mod strips;
mod text;

use dictionary::{Dictionaries, Dictionary};
use gray::Gray;
use merge::Pass;
use page::{Placement, Row, Token};
use pixels::Pixels;
use script::Script;
use std::sync::Mutex;

pub use text::plain_text;

/// Image pixels: x, y, width, height, relative to the image passed to `recognize`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Debug)]
pub struct Word {
    pub text: String,
    pub rect: Rect,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub words: Vec<Word>,
}

/// Enlargements to read at, best first. Measured: 2.5 has the fewest errors from 9 to 100 px text, a second
/// size settles many of the words the first gets wrong, and a third helps with 9 and 10 px text.
const SCALES: [f32; 3] = [2.5, 2.0, 3.0];
/// Images with more pixels are read at two sizes only, to stay quick.
const SMALL: f32 = 1e6;
/// Largest bitmap worth recognising; beyond it the text is big enough without enlarging.
const MAX_PIXELS: f32 = 56e6;
const MARGIN: usize = 12;
/// Width that small print may fill with one line and still be read.
const LONG_LINE: u32 = 1800;

/// Blocking; the app calls it on a worker thread. Lines come back in reading order.
pub fn recognize(image: &Pixels) -> Result<Vec<Line>, String> {
    if image.width == 0 || image.height == 0 {
        return Ok(Vec::new());
    }
    engine::init();
    // A thread of our own is always in the MTA, whatever apartment the caller is in.
    std::thread::scope(|scope| scope.spawn(|| read(image)).join())
        .map_err(|_| "Text recognition failed".to_owned())?
        .map_err(|e| e.message())
}

struct Reader {
    script: Script,
    tag: String,
    scale: f32,
}

fn read(image: &Pixels) -> windows::core::Result<Vec<Line>> {
    let gray = Gray::from_pixels(image);
    let limit = engine::max_dimension()? as f32;
    let (width, height) = (image.width as f32, image.height as f32);
    let fit = (MAX_PIXELS / (width * height)).sqrt().max(1.0);
    let mut scales: Vec<f32> = SCALES[..if width * height < SMALL { 3 } else { 2 }].iter().map(|s| s.min(fit)).collect();
    scales.dedup();

    let preferred = engine::preferred_languages().unwrap_or_default();
    let languages = languages::pick(&engine::installed_languages()?, &preferred);
    let readers: Vec<Reader> = scales
        .iter()
        .flat_map(|&scale| languages.iter().map(move |(script, tag)| Reader { script: *script, tag: tag.clone(), scale }))
        .collect();
    if readers.is_empty() {
        return Err(windows::core::Error::new(
            windows::core::HRESULT(0x80070490u32 as i32),
            "No text recognition language is installed in Windows",
        ));
    }
    let largest = scales.iter().copied().fold(1.0, f32::max);
    let max_side = (limit / largest) as usize - 2 * MARGIN;
    let mut passes = run(&gray, &readers, max_side, max_side)?;
    // In lines longer than about 230 times their height, Windows stops separating words.
    let glued = |t: &Token| t.w > 30.0 * t.h;
    if image.width > LONG_LINE && all_words(&passes).iter().any(glued) {
        passes = run(&gray, &readers, LONG_LINE as usize, max_side)?;
    }

    let angle = text_angle(&passes);
    if angle.abs() < 1.0 {
        read_missed(&gray, &readers[..languages.len()], &mut passes, limit as usize)?;
    }
    passes.iter_mut().for_each(|p| page::level(&mut p.pass.rows, angle));
    let dictionary = |script| Dictionary::open(languages.iter().find(|l| l.0 == script).map_or("", |l| &l.1));
    let dictionaries = Dictionaries { latin: dictionary(Script::Latin), cyrillic: dictionary(Script::Cyrillic) };
    let rows = merge::merge(passes.into_iter().map(|p| p.pass).collect(), languages::usual_script(&preferred), &dictionaries);
    Ok(layout::reading_order(rows).into_iter().map(|row| page::into_line(row, angle, width, height)).collect())
}

struct ReadPass {
    pass: Pass,
    /// Text angle of each strip and how many words it was found from.
    angles: Vec<(f32, usize)>,
}

fn run(image: &Gray, readers: &[Reader], max_width: usize, max_height: usize) -> windows::core::Result<Vec<ReadPass>> {
    let columns = strips::columns(image.width as usize, max_width);
    let strips: Vec<_> =
        strips::split(image, max_height).into_iter().flat_map(|rows| columns.iter().map(move |c| (rows.clone(), c))).collect();
    let jobs = Mutex::new((0..readers.len()).flat_map(|r| (0..strips.len()).map(move |s| (r, s))).rev().collect::<Vec<_>>());
    let results = Mutex::new(Vec::new());
    let work = || {
        while let Some((r, s)) = { jobs.lock().ok().and_then(|mut jobs| jobs.pop()) } {
            let (reader, (rows, column)) = (&readers[r], &strips[s]);
            let bitmap = image.part(column.seen.clone(), rows.clone(), MARGIN).scaled(reader.scale);
            let at = Placement {
                scale: reader.scale,
                left: column.seen.start as f32 - MARGIN as f32,
                top: rows.start as f32 - MARGIN as f32,
                width: bitmap.width as f32,
                height: bitmap.height as f32,
            };
            let page = engine::create(&reader.tag).and_then(|e| engine::recognize(&e, &bitmap)).map(|page| {
                let angle = (page.angle, page.lines.iter().map(Vec::len).sum());
                let own = |t: &Token| (column.own.start as f32..column.own.end as f32).contains(&t.cx.max(0.0));
                let rows = page::place(page, at).into_iter().map(|row| row.into_iter().filter(own).collect());
                (angle, rows.collect::<Vec<Row>>())
            });
            if let Ok(mut results) = results.lock() {
                results.push((r, s, page));
            }
        }
    };
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(readers.len() * strips.len());
    std::thread::scope(|scope| (0..threads).for_each(|_| drop(scope.spawn(work))));

    let mut results = results.into_inner().unwrap_or_default();
    results.sort_by_key(|&(r, s, _)| (r, s));
    let mut passes: Vec<ReadPass> = readers
        .iter()
        .map(|r| ReadPass { pass: Pass { script: r.script, rows: Vec::<Row>::new() }, angles: Vec::new() })
        .collect();
    for (r, _, page) in results {
        let (angle, rows) = page?;
        passes[r].angles.push(angle);
        passes[r].pass.rows.extend(rows);
    }
    Ok(passes)
}

fn all_words(passes: &[ReadPass]) -> Vec<Token> {
    passes.iter().flat_map(|p| p.pass.rows.iter().flatten().cloned()).collect()
}

fn read_missed(image: &Gray, readers: &[Reader], passes: &mut [ReadPass], limit: usize) -> windows::core::Result<()> {
    let Some(sheet) = missed::sheet(image, &all_words(passes), limit) else { return Ok(()) };
    let at = Placement { scale: 1.0, left: 0.0, top: 0.0, width: sheet.bitmap.width as f32, height: sheet.bitmap.height as f32 };
    let sheet = &sheet;
    let pages: Vec<_> = std::thread::scope(|scope| {
        let jobs: Vec<_> = readers
            .iter()
            .map(|r| scope.spawn(move || engine::create(&r.tag).and_then(|e| engine::recognize(&e, &sheet.bitmap))))
            .collect();
        jobs.into_iter().filter_map(|job| job.join().ok()).collect()
    });
    for (pass, page) in passes.iter_mut().zip(pages) {
        pass.pass.rows.extend(sheet.restore(page::place(page?, at)));
    }
    Ok(())
}

/// The angle that half of all words lie below.
fn text_angle(passes: &[ReadPass]) -> f32 {
    let mut angles: Vec<(f32, usize)> = passes.iter().flat_map(|p| p.angles.iter().copied()).filter(|a| a.1 > 0).collect();
    angles.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half = angles.iter().map(|a| a.1).sum::<usize>() / 2;
    let mut below = 0;
    angles
        .iter()
        .find(|a| {
            below += a.1;
            below > half
        })
        .map_or(0.0, |a| a.0)
}
