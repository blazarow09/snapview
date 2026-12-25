//! Character error rates on rendered text. The plain texts were never used while tuning the crate; the
//! ones full of paths, codes and symbols were.

mod common;

use common::{Style, char_error_rate, render};

const ENGLISH: &str = "Your parcel left our warehouse this morning and should arrive on Thursday, 23 October.\n\
We could not verify your payment card. Update your billing details to keep your subscription active.\n\
Water boils at 100 degrees, although at high altitude it takes far less heat.\n\
Meeting notes: Sarah will prepare the budget; Tom checks the contract (section 7).";

const BULGARIAN: &str = "Вашата пратка е изпратена и ще пристигне в четвъртък, 23 октомври.\n\
Не успяхме да потвърдим плащането. Обновете данните си, за да запазите абонамента.\n\
Водата кипи при 100 градуса, но високо в планината е нужна по-малко топлина.\n\
Бележки от срещата: Елена ще подготви бюджета; Георги проверява договора (раздел 7).";

const MIXED: &str = "Свалете новата версия на Firefox от официалния сайт на Mozilla.\n\
Изберете File, после Export и запазете документа като PDF.\n\
Your order was shipped to Николай Димитров, Варна.\n\
Поканиха ни на Black Friday разпродажба в центъра.\n\
Грешка: Connection timed out. Проверете дали рутерът работи.";

const ENGLISH_SYMBOLS: &str = "File Edit View Help\nC:\\Users\\Public\\Documents\\report_final.docx 1,284 KB\n\
Order #58213 - 3 items - Total: $149.99 (incl. VAT)\nhttps://www.example.org/search?q=rust+ocr\n\
fn main() { let count = items.len() + 1; }\nWARNING: Disk space is low on drive D: (4.2 GB free)";

const BULGARIAN_SYMBOLS: &str = "Файл Редакция Изглед Помощ\nПоръчка №58213 - 3 артикула - Общо: 149,99 лв. с ДДС\n\
ВНИМАНИЕ: Недостатъчно място на диска\nЦветелина Стоянова, гр. Пловдив, ул. „Шипка“ 15\n\
Юлия Ангелова ЕГН чл. 5, ал. 2 от Закона";

const MIXED_SYMBOLS: &str = "Здравей, изпратих ти файла report.pdf в Teams.\nStatus: OK\n\
Плащане с Apple Pay или Google Pay\nPlease contact Мария Иванова or call +359 88 123 4567\n\
Той каза no comment и затвори телефона.\nСъс Spotify Premium слушаш музика без реклами";

const GREY: [f32; 4] = [0.85, 0.85, 0.85, 1.0];
const DARK: [f32; 4] = [0.11, 0.11, 0.13, 1.0];

/// Error rates in percent for English, Bulgarian and mixed text, averaged over fonts, light and dark.
fn error_rates(texts: [&str; 3], px: f32) -> [f64; 3] {
    let base = Style { px, ..Default::default() };
    let styles = [
        base,
        Style { clear_type: true, ..base },
        Style { fg: GREY, bg: DARK, ..base },
        Style { font: "Calibri", ..base },
        Style { font: "Verdana", ..base },
        Style { font: "Georgia", ..base },
        Style { font: "Tahoma", bold: true, ..base },
    ];
    texts.map(|text| {
        let rate = |style| char_error_rate(text, &ocr::plain_text(&ocr::recognize(&render(text, style)).unwrap()));
        styles.map(rate).iter().sum::<f64>() * 100.0 / styles.len() as f64
    })
}

#[test]
fn reads_english_bulgarian_and_mixed_text() {
    check(
        [ENGLISH, BULGARIAN, MIXED],
        &[
            (9.0, [6.0, 15.0, 12.0]),
            (10.0, [4.0, 6.0, 6.0]),
            (11.0, [1.5, 3.0, 3.0]),
            (12.0, [1.0, 1.5, 1.5]),
            (14.0, [0.5, 1.0, 1.0]),
            (16.0, [0.5, 0.5, 0.5]),
            (20.0, [0.5, 0.5, 0.5]),
            (32.0, [0.5, 0.5, 0.5]),
            (64.0, [0.5, 0.5, 0.5]),
        ],
    );
}

#[test]
fn reads_paths_codes_and_symbols() {
    check(
        [ENGLISH_SYMBOLS, BULGARIAN_SYMBOLS, MIXED_SYMBOLS],
        &[(12.0, [10.0, 5.0, 5.0]), (16.0, [4.0, 3.0, 3.0]), (28.0, [2.0, 2.0, 2.0])],
    );
}

/// `limits` holds pixel sizes with the highest acceptable error rates in percent.
fn check(texts: [&str; 3], limits: &[(f32, [f64; 3])]) {
    let mut table = "| px | English | Bulgarian | mixed |\n".to_owned();
    let mut failures = Vec::new();
    for (px, limits) in limits {
        let rates = error_rates(texts, *px);
        table += &format!("| {px} | {:.2} | {:.2} | {:.2} |\n", rates[0], rates[1], rates[2]);
        if rates.iter().zip(limits).any(|(rate, limit)| rate > limit) {
            failures.push(format!("{px} px: {rates:.2?} %, allowed {limits:?}"));
        }
    }
    println!("{table}");
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn never_swaps_scripts_in_clear_text() {
    let read = |text| ocr::plain_text(&ocr::recognize(&render(text, Style { px: 18.0, ..Default::default() })).unwrap());
    let cyrillic = |c: char| ('\u{400}'..='\u{4FF}').contains(&c);
    assert!(!read(ENGLISH).contains(cyrillic));
    assert!(!read(BULGARIAN).contains(|c: char| c.is_ascii_alphabetic()));
}
