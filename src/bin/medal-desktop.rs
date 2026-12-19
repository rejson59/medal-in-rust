//! `medal-desktop` — natywne okno medal (Win32/GDI), zasobnik i aktualizacje.
//!
//! Tryby pracy (wszystkie przeznaczone dla instalatora i CI):
//!
//! * bez argumentów — normalne uruchomienie okna (albo cicha praca w zasobniku),
//! * `--start-hidden` — start bez pokazywania okna (skrót w Autostarcie),
//! * `--selftest-ui [--report plik]` — po-buildowa weryfikacja interfejsu:
//!   rysuje wszystkie strony do pamięci, sprawdza elementy i zapisuje raport,
//! * `--update-check [--source URL] [--report plik]` — sprawdzenie aktualizacji
//!   bez okna (kod 0 = sprawdzone, 2 = błąd sieci/parsowania).
//!
//! Brak konsoli: kod wyjścia i plik raportu są jedynym kanałem dla skryptów.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::path::PathBuf;

use medal::update::{self, CheckOutcome};

const USAGE: &str = "\
medal-desktop — okno medal, zasobnik, ustawienia i aktualizacje

UZYCIE:
  medal-desktop [--start-hidden]
  medal-desktop --selftest-ui [--report <plik>]
  medal-desktop --update-check [--source <url>] [--report <plik>]
  medal-desktop --version

KODY WYJSCIA:
  0  sukces         1  błąd startu        2  błąd sieci/źródła aktualizacji
  3  błąd selftestu interfejsu
";

#[derive(Default)]
struct Cli {
    start_hidden: bool,
    selftest: bool,
    update_check: bool,
    version: bool,
    help: bool,
    source: Option<String>,
    report: Option<PathBuf>,
}

fn parse_args(argv: &[String]) -> Result<Cli, String> {
    let mut cli = Cli::default();
    let mut index = 0;
    while index < argv.len() {
        let arg = argv[index].as_str();
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) => (flag, Some(value.to_string())),
            None => (arg, None),
        };
        let mut take = |inline: Option<String>| -> Result<String, String> {
            if let Some(value) = inline {
                return Ok(value);
            }
            index += 1;
            argv.get(index)
                .cloned()
                .ok_or_else(|| format!("brak wartości dla {flag}"))
        };
        match flag {
            "--start-hidden" | "--hidden" => cli.start_hidden = true,
            "--selftest-ui" | "--selftest" => cli.selftest = true,
            "--update-check" => cli.update_check = true,
            "--version" | "-V" => cli.version = true,
            "--help" | "-h" | "/?" => cli.help = true,
            "--source" | "--update-source" => cli.source = Some(take(inline)?),
            "--report" => cli.report = Some(PathBuf::from(take(inline)?)),
            other => return Err(format!("nieznany argument: {other}")),
        }
        index += 1;
    }
    Ok(cli)
}

/// Kod wyjścia zależy od trybu; każdy błąd ląduje też w logu aplikacji.
fn main() {
    std::process::exit(run());
}

fn run() -> i32 {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let cli = match parse_args(&argv) {
        Ok(cli) => cli,
        Err(error) => {
            medal::logging::log_error("start", &format!("{error}\n{USAGE}"));
            return 1;
        }
    };
    if cli.help {
        medal::logging::log_info("start", USAGE);
        return 0;
    }
    if cli.version {
        // Okno bez konsoli: zapis do stdout moze sie nie udac i wtedy
        // `println!` panikowalby — piszemy przez `write!` i ignorujemy blad.
        {
            use std::io::Write;
            let mut out = std::io::stdout();
            let _ = writeln!(out, "medal-desktop {}", update::CURRENT_VERSION);
            let _ = out.flush();
        }
        medal::logging::log_info("start", &format!("wersja {}", update::CURRENT_VERSION));
        return 0;
    }
    if cli.update_check {
        return update_check(cli.source, cli.report);
    }

    medal::logging::log_info(
        "start",
        &format!(
            "medal-desktop {} (selftest: {}, ukryty start: {})",
            update::CURRENT_VERSION,
            cli.selftest,
            cli.start_hidden
        ),
    );
    let options = medal::ui::Options {
        start_hidden: cli.start_hidden,
        selftest: cli.selftest,
        report: cli.report,
    };
    medal::ui::run(options)
}

fn update_check(source: Option<String>, report: Option<PathBuf>) -> i32 {
    let source = source
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| update::DEFAULT_SOURCE.to_string());

    medal::logging::log_info("update", &format!("sprawdzam źródło {source}"));
    let result = update::check(&source);
    let text = match &result {
        Ok(CheckOutcome::UpToDate) => format!(
            "OK up-to-date {} (źródło: {source})\n",
            update::CURRENT_VERSION
        ),
        Ok(CheckOutcome::Newer(release)) => format!(
            "OK newer {} -> {} (źródło: {source})\n{}",
            update::CURRENT_VERSION,
            release.version,
            release
                .summary(8)
                .into_iter()
                .map(|line| format!("- {line}\n"))
                .collect::<String>()
        ),
        Err(error) => format!("ERROR {} ({})\n", error.short(), error.message()),
    };
    match &result {
        Ok(_) => medal::logging::log_info("update", text.trim()),
        Err(_) => medal::logging::log_error("update", text.trim()),
    }
    if let Some(path) = report {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(error) = std::fs::write(&path, &text) {
            medal::logging::log_error("update", &format!("raport: {error}"));
        }
    }
    if result.is_ok() {
        0
    } else {
        2
    }
}
