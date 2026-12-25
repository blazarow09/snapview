//! Short everyday texts, each in an image of its own as when a label or a message is cropped out of a
//! screenshot. There is little context to settle the script by, so this is where mistakes show.
//!
//! These texts are held out: look at the rates, never at single errors, or they stop measuring anything.

mod common;

use common::{Style, char_error_rate, render};

const ENGLISH: [&str; 56] = [
    "Settings",
    "Sign out",
    "Save as...",
    "Recent files",
    "Password",
    "Done",
    "ON",
    "Yes",
    "Back to top",
    "Empty Recycle Bin",
    "Chapter 4",
    "2. Getting started",
    "Table of Contents",
    "Appendix A",
    "FAQ",
    "TERMS AND CONDITIONS",
    "NEW ARRIVALS",
    "8:45 AM",
    "Opens at 7am",
    "Closed until 6pm",
    "Tue 14 May",
    "The 5th of November",
    "21st century",
    "12 cm",
    "75 kg",
    "3.5 mm jack",
    "100 ft",
    "60 Hz",
    "-4 °C",
    "500 ml",
    "16 GB RAM",
    "HDMI",
    "USB-C",
    "The PDF is ready",
    "NASA and ESA",
    "Send the CV to HR",
    "ATM",
    "PCB",
    "iPhone 15 Pro",
    "RTX 4070",
    "WH-1000XM5",
    "SKU: BX-204",
    "Galaxy S24",
    "$19.99",
    "€1,250.00",
    "Subtotal $42.50",
    "50% OFF",
    "221B Baker Street",
    "P.O. Box 318",
    "New York, NY 10001",
    "github.com/rust-lang/rust",
    "https://news.example.com/2024/05",
    "support@example.com",
    "Can you call me at 5?",
    "Prof. Brown is here. He can help.",
    "ok, see you there!",
];

const BULGARIAN: [&str; 50] = [
    "Настройки",
    "Изход",
    "Запази като...",
    "Последни файлове",
    "Парола",
    "Готово",
    "Да",
    "Не",
    "Назад",
    "Кошче",
    "Глава 4",
    "2. Първи стъпки",
    "Съдържание",
    "Приложение А",
    "ОБЩИ УСЛОВИЯ",
    "НОВО",
    "СТОП",
    "Вход",
    "Отворено от 8 ч.",
    "вторник, 14 май",
    "XXI век",
    "12 см",
    "75 кг",
    "100 м",
    "500 мл",
    "120 км/ч",
    "НАП",
    "БНТ",
    "МВР",
    "ДДС 20%",
    "19,99 лв.",
    "Общо 42,50 лв.",
    "ул. „Раковски“ 108",
    "София 1000",
    "ж.к. Младост 3",
    "вх. Б, ет. 4, ап. 12",
    "д-р Петров",
    "Може ли да ми звъннеш в 5?",
    "Добре, до скоро!",
    "Море",
    "Време",
    "Котка",
    "Рекорд",
    "Мама и татко",
    "Аз съм тук",
    "Къде си?",
    "Само в събота",
    "стр. 12",
    "Тема 7",
    "Касов бон",
];

const MIXED: [&str; 34] = [
    "Отвори Settings",
    "Натиснете OK",
    "Влезте с Google",
    "Файлът е PDF",
    "Свържи се с Wi-Fi",
    "Нов iPhone 15",
    "Кабел USB-C 2 м",
    "Памет 16 GB",
    "Пиши ми на support@example.com",
    "Виж www.example.com",
    "Гледай в YouTube",
    "Имам нов Samsung Galaxy",
    "Кликни Save и затвори",
    "Office 365 за дома",
    "Windows 11 на български",
    "Плати с Visa",
    "Карта Mastercard",
    "Телевизор LG 55 инча",
    "BMW на старо",
    "Meeting с Иван",
    "Status: Готово",
    "Name: Мария Петрова",
    "Sofia (София)",
    "Hello, Георги!",
    "Reply to Елена",
    "Total: 25 лв.",
    "Група във Facebook",
    "Чети в Telegram",
    "TV програма",
    "Формат A4",
    "Витамин C",
    "HDMI кабел",
    "Обади се по Skype",
    "Zoom в 10:30",
];

/// Error rate in percent, the mean over texts and styles, and the share of texts read without any error.
fn measure(texts: &[&str], px: f32) -> (f64, f64) {
    let base = Style { px, ..Default::default() };
    let styles = [Style { clear_type: true, ..base }, Style { font: "Arial", ..base }];
    let rates: Vec<f64> = texts
        .iter()
        .flat_map(|text| {
            styles.map(|style| char_error_rate(text, &ocr::plain_text(&ocr::recognize(&render(text, style)).unwrap())))
        })
        .collect();
    let share = |n: f64| n * 100.0 / rates.len() as f64;
    (share(rates.iter().map(|r| r.min(1.0)).sum()), share(rates.iter().filter(|r| **r == 0.0).count() as f64))
}

#[test]
fn reads_short_texts() {
    println!("| px | English | Bulgarian | mixed |");
    let mut failures = Vec::new();
    // Single words like "Море" may go either way, depending on the first language of whoever runs this.
    let limits = [13.0, 18.0, 6.0];
    for px in [12.0, 16.0, 24.0] {
        let results = [&ENGLISH[..], &BULGARIAN, &MIXED].map(|texts| measure(texts, px));
        let [en, bg, mixed] = results.map(|(rate, right)| format!("{rate:.2} ({right:.0} % right)"));
        println!("| {px} | {en} | {bg} | {mixed} |");
        if results.iter().zip(limits).any(|((rate, _), limit)| *rate > limit) {
            failures.push(format!("{px} px: {results:.2?}, allowed {limits:?}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
