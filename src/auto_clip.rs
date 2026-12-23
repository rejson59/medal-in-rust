//! Automatyczne klipy z logów gier — lokalnie, bez wysyłania nigdzie.
//!
//! Idea jest prosta i przewidywalna: obserwujemy wskazany plik (albo najnowszy
//! plik `.log` w katalogu) od jego końca. Gdy pojawi się nowa linia pasująca
//! do reguły z konfiguracji, zapisujemy klip z bufora dokładnie tak, jak przy
//! naciśnięciu `F8` — bez dodatkowego kodowania i bez wtyczek w grze.
//!
//! Reguły to zwykłe fragmenty tekstu (bez rozróżniania wielkości liter):
//! `Zabicie=killed|zabito; Głowa=headshot; Wygrana=victory`.
//! Dzięki temu działa z dowolną grą, która pisze logi (CS2 z `-condebug`,
//! Valorant, Minecraft, Dota 2, gry z własnymi pluginami), a użytkownik sam
//! decyduje, co ma wyzwalać zapis.

use crate::config::Config;
use crate::session::Shared;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub title: String,
    pub needles: Vec<String>,
}

/// Parsuje reguły w formacie `Tytuł=fragment|fragment;Inny=fragment`.
pub fn parse_rules(spec: &str) -> Vec<Rule> {
    spec.split(';')
        .filter_map(|entry| {
            let (title, needles) = entry.split_once('=')?;
            let title = title.trim();
            if title.is_empty() {
                return None;
            }
            let needles: Vec<String> = needles
                .split('|')
                .map(|n| n.trim().to_ascii_lowercase())
                .filter(|n| !n.is_empty())
                .collect();
            if needles.is_empty() {
                return None;
            }
            Some(Rule {
                title: title.to_string(),
                needles,
            })
        })
        .collect()
}

/// Zwraca tytuł pierwszej pasującej reguły lub `None`.
pub fn match_rule<'a>(line: &str, rules: &'a [Rule]) -> Option<&'a str> {
    let lower = line.to_ascii_lowercase();
    for rule in rules {
        if rule.needles.iter().any(|needle| lower.contains(needle)) {
            return Some(&rule.title);
        }
    }
    None
}

pub struct Watcher {
    target: PathBuf,
    rules: Vec<Rule>,
    cooldown: Duration,
    offset: u64,
    active: Option<PathBuf>,
    last_modified: Option<SystemTime>,
    last_trigger: Option<Instant>,
}

impl Watcher {
    pub fn new(cfg: &Config) -> Watcher {
        Watcher {
            target: PathBuf::from(cfg.auto_clip_log.trim()),
            rules: parse_rules(&cfg.auto_clip_rules),
            cooldown: Duration::from_secs_f64(cfg.auto_clip_cooldown.max(0.0)),
            offset: 0,
            active: None,
            last_modified: None,
            last_trigger: None,
        }
    }

    /// Plik do obserwacji: bezpośrednia ścieżka albo najnowszy `.log` w katalogu.
    fn active_file(&self) -> Option<PathBuf> {
        if self.target.is_file() {
            return Some(self.target.clone());
        }
        if !self.target.is_dir() {
            return None;
        }
        std::fs::read_dir(&self.target)
            .ok()?
            .flatten()
            .filter(|entry| {
                entry
                    .path()
                    .extension()
                    .map(|ext| ext.eq_ignore_ascii_case("log"))
                    .unwrap_or(false)
            })
            .filter_map(|entry| {
                let meta = entry.metadata().ok()?;
                if !meta.is_file() {
                    return None;
                }
                Some((meta.modified().ok()?, entry.path()))
            })
            .max_by_key(|(modified, _)| *modified)
            .map(|(_, path)| path)
    }

    /// Sprawdza nowe linie logu; zwraca tytuł wyzwolonego klipu.
    /// Przy pierwszym odkryciu pliku ustawia się na jego końcu, żeby nie
    /// odtwarzać historii sprzed uruchomienia programu.
    pub fn poll(&mut self, now: Instant) -> Option<String> {
        if self.rules.is_empty() {
            return None;
        }
        if let Some(last) = self.last_trigger {
            if now.duration_since(last) < self.cooldown {
                return None;
            }
        }
        let path = self.active_file()?;
        if self.active.as_deref() != Some(path.as_path()) {
            self.active = Some(path.clone());
            self.last_modified = None;
            self.offset = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        }
        use std::io::{BufRead, BufReader, Seek, SeekFrom};
        let Ok(mut file) = std::fs::File::open(&path) else {
            return None;
        };
        let Ok(meta) = file.metadata() else {
            return None;
        };
        let len = meta.len();
        let modified = meta.modified().ok();
        if len < self.offset
            || matches!((self.last_modified, modified), (Some(old), Some(new)) if new < old)
        {
            // Log został obrócony / nadpisany od początku.
            self.offset = 0;
        }
        self.last_modified = modified;
        if len == self.offset {
            return None;
        }
        if file.seek(SeekFrom::Start(self.offset)).is_err() {
            return None;
        }
        let mut hit: Option<String> = None;
        let mut reader = BufReader::new(file);
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => {
                    if hit.is_none() {
                        hit = match_rule(&line, &self.rules).map(str::to_string);
                    }
                }
                Err(_) => break,
            }
        }
        self.offset = len;
        if hit.is_some() {
            self.last_trigger = Some(now);
        }
        hit
    }
}

/// Wątek obserwujący logi i zapisujący klipy przez ten sam kod co `F8`.
pub fn spawn(cfg: Arc<Config>, shared: Arc<Shared>) {
    let mut watcher = Watcher::new(&cfg);
    let seconds = cfg.auto_clip_seconds;
    let spawned = std::thread::Builder::new()
        .name(String::from("medal-autoclip"))
        .spawn(move || loop {
            if crate::signals::interrupted() {
                break;
            }
            if let Some(title) = watcher.poll(Instant::now()) {
                println!("[medal] auto-klip: {}", title);
                if let Err(error) = crate::session::perform_save(&shared, seconds, &title) {
                    eprintln!("[medal] auto-klip nie udal sie: {}", error);
                }
            }
            std::thread::sleep(Duration::from_millis(250));
        });
    if spawned.is_err() {
        eprintln!("[medal] nie udalo sie uruchomic obserwatora logow");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn parses_and_matches_rules() {
        let rules = parse_rules("Zabicie=killed|zabito; Głowa=headshot; =puste; Bez= ");
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].title, "Zabicie");
        assert_eq!(match_rule("Player KILLED enemy", &rules), Some("Zabicie"));
        assert_eq!(match_rule("zabito wroga", &rules), Some("Zabicie"));
        assert_eq!(match_rule("HEADSHOT!", &rules), Some("Głowa"));
        assert_eq!(match_rule("nic ciekawego", &rules), None);
    }

    #[test]
    fn watches_only_new_lines_and_respects_cooldown() {
        let path = std::env::temp_dir().join(format!("medal-autoclip-{}.log", std::process::id()));
        let mut file = std::fs::File::create(&path).unwrap();
        writeln!(file, "stary wpis: killed").unwrap();
        file.flush().unwrap();

        let cfg = Config {
            auto_clip_log: path.to_string_lossy().to_string(),
            auto_clip_rules: String::from("Zabicie=killed"),
            auto_clip_cooldown: 10.0,
            ..Config::default()
        };
        let mut watcher = Watcher::new(&cfg);
        let t0 = Instant::now();
        assert_eq!(watcher.poll(t0), None, "historia pliku nie wyzwala klipu");

        writeln!(file, "nowy wpis: killed").unwrap();
        file.flush().unwrap();
        assert_eq!(watcher.poll(t0 + Duration::from_millis(100)), Some("Zabicie".to_string()));
        assert_eq!(watcher.poll(t0 + Duration::from_millis(200)), None, "cooldown");

        writeln!(file, "kolejny: killed").unwrap();
        file.flush().unwrap();
        assert_eq!(
            watcher.poll(t0 + Duration::from_secs(11)),
            Some("Zabicie".to_string()),
            "po cooldownie znowu działa"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn handles_log_rotation() {
        let path = std::env::temp_dir().join(format!("medal-rotate-{}.log", std::process::id()));
        let cfg = Config {
            auto_clip_log: path.to_string_lossy().to_string(),
            auto_clip_rules: String::from("Zabicie=killed"),
            auto_clip_cooldown: 0.0,
            ..Config::default()
        };
        let mut watcher = Watcher::new(&cfg);
        let now = Instant::now();
        std::fs::write(&path, b"killed first long line\n").unwrap();
        assert_eq!(watcher.poll(now), None, "pierwsze odkrycie: czytamy od końca");
        // Rotacja: plik skrócił się i ma nową zawartość.
        std::fs::write(&path, b"killed again\n").unwrap();
        assert_eq!(watcher.poll(now), Some("Zabicie".to_string()));
        assert_eq!(watcher.poll(now), None);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn picks_newest_log_in_directory() {
        let dir = std::env::temp_dir().join(format!("medal-logs-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let old = dir.join("old.log");
        let new = dir.join("new.log");
        std::fs::write(&old, b"killed\n").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&new, b"killed\n").unwrap();
        let cfg = Config {
            auto_clip_log: dir.to_string_lossy().to_string(),
            auto_clip_rules: String::from("Zabicie=killed"),
            ..Config::default()
        };
        let watcher = Watcher::new(&cfg);
        assert_eq!(watcher.active_file().as_deref(), Some(new.as_path()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
