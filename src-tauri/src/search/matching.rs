use super::Entry;
use pinyin::ToPinyin;
use std::path::Path;

/// Keep punctuation literal. Only whitespace separates terms in a user's query.
pub(super) fn terms(query: &str) -> Vec<&str> {
    let mut terms = Vec::new();
    for word in query.split_whitespace() {
        if !terms.contains(&word) {
            terms.push(word);
        }
    }
    terms
}

/// Microsoft Pinyin supplies preedit text such as "lan'ya" to WebView2.
pub(super) fn ime_spelling(query: &str) -> Option<String> {
    if !query.contains(['\'', '’'])
        || !query
            .chars()
            .all(|ch| ch.is_ascii_alphabetic() || matches!(ch, '\'' | '’' | 'ü'))
    {
        return None;
    }
    let spelling = query.replace(['\'', '’'], "");
    (!spelling.is_empty()).then_some(spelling)
}

pub(super) fn name_rank(name: &str, query: &str, terms: &[&str]) -> Option<u8> {
    let name = name.to_lowercase();
    if name == query {
        Some(0)
    } else if name.starts_with(query) {
        Some(1)
    } else if name.contains(query) {
        Some(2)
    } else if !terms.is_empty() && terms.iter().all(|term| name.contains(term)) {
        Some(3)
    } else {
        None
    }
}

/// Derive spellings once when the Shell catalog or the fixed settings catalog is built.
pub(super) fn spellings(name: &str) -> Vec<String> {
    let mut aliases = Vec::new();
    let mut compact = String::new();
    let mut initials = String::new();
    let mut parts = 0;
    for part in name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|p| !p.is_empty())
    {
        let mut spelling = String::new();
        let mut short = String::new();
        let mut has_han = false;
        let mut in_latin = false;
        for ch in part.chars() {
            if let Some(sound) = ch.to_pinyin() {
                spelling.push_str(sound.plain());
                short.push_str(sound.first_letter());
                has_han = true;
                in_latin = false;
            } else {
                spelling.extend(ch.to_lowercase());
                if !in_latin {
                    short.extend(ch.to_lowercase());
                }
                in_latin = true;
            }
        }
        parts += 1;
        compact.push_str(&spelling);
        initials.push_str(&short);
        if has_han {
            aliases.push(spelling);
            if short.len() > 1 {
                aliases.push(short);
            }
        }
    }
    if parts > 1 {
        aliases.push(compact);
        aliases.push(initials);
    }
    aliases
}

pub(super) fn app_aliases(entry: &Entry, target: Option<&str>) -> Vec<String> {
    let mut aliases = spellings(&entry.title);
    // Packaged apps often have a localized name and no executable path in AppsFolder.
    let identity = entry
        .locator
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(&entry.locator);
    let package = identity
        .split('_')
        .next()
        .unwrap_or(identity)
        .to_ascii_lowercase();
    let known: &[&str] = match package.as_str() {
        "microsoft.windowscalculator" => &["calc", "calc.exe", "calculator"],
        "microsoft.windowsnotepad" => &["notepad", "notepad.exe"],
        "microsoft.paint" => &["paint", "mspaint", "mspaint.exe"],
        "microsoft.screensketch" => &["snippingtool", "snippingtool.exe"],
        "microsoft.windowsterminal" => &["wt", "wt.exe", "terminal"],
        _ if entry.title.eq_ignore_ascii_case("Visual Studio Code") => &["vscode", "vs code"],
        _ => &[],
    };
    aliases.extend(known.iter().map(|name| name.to_string()));
    // A stored Windows launcher can also be read on a Unix test host.
    let executable = target.unwrap_or(&entry.locator).rsplit('\\').next().unwrap_or_default();
    let path = Path::new(executable);
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        if let Some(stem) = path.file_stem() {
            aliases.push(stem.to_string_lossy().to_lowercase());
        }
        if let Some(file) = path.file_name() {
            aliases.push(file.to_string_lossy().to_lowercase());
        }
    }
    aliases.sort_unstable();
    aliases.dedup();
    aliases
}
